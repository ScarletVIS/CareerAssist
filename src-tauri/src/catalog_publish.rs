//! Publish a previewed snapshot through the site's shared-vacancy API.
use crate::catalog::{login::SITE, session};
use crate::{Db, catalog, catalog_identity, store, with_db};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

static PUBLISH: Mutex<()> = Mutex::const_new(());
const BUSY: &str = "Публикация уже выполняется. / Publication already in progress.";
const DUPLICATE: &str = "Сайт обнаружил дубликат. Сверьте вакансию в каталоге. Повторная публикация не выполнена. / The site found a duplicate. Check the vacancy in the catalog. No new vacancy was posted.";
const UNCERTAIN: &str = "Сайт мог сохранить вакансию. Сверьте каталог перед повторной отправкой. / The site may have saved the vacancy. Check the catalog before retrying.";

#[derive(Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct PublicDraft {
    id: i64,
    title: String,
    company: String,
    description: String,
    url: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Preview {
    #[serde(flatten)]
    draft: PublicDraft,
    remote_id: Option<i64>,
    pending: bool,
}

// Himalayas permits local use but excludes redistribution to other job boards.
// Check the original import as well as edits, even when the caller omits the URL.
pub(crate) fn local_only(conn: &Connection, id: i64) -> store::Result<bool> {
    Ok(conn
        .prepare_cached(
            "SELECT EXISTS(
            SELECT 1 FROM vacancy_exchange_key WHERE vacancy_id=?1 AND kind='url'
                AND value GLOB 'https://himalayas.app/*'
            UNION ALL SELECT 1 FROM vacancy_publication
                WHERE vacancy_id=?1 AND source LIKE 'https://himalayas.app/%'
        )",
        )?
        .query_row([id], |r| r.get(0))?)
}

// The v3 pilot is registered as a distinct loopback origin. The v2 outbox
// already skips every catalog import. Also gate preview and direct IPC calls.
fn from_pilot(conn: &Connection, id: i64) -> store::Result<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM catalog_vacancy WHERE vacancy_id=?1
            AND (site='http://127.0.0.1' OR site GLOB 'http://127.0.0.1:*'))",
        [id],
        |row| row.get(0),
    )?)
}

fn draft(conn: &Connection, job: store::Job) -> store::Result<PublicDraft> {
    let id = job.id.ok_or("Missing vacancy ID")?;
    let source = crate::intake::publication_source(conn, id)?;
    let source = source.as_ref();
    let url = source.and_then(|s| s.url.clone());
    let description = source
        .filter(|s| !s.description.trim().is_empty())
        .map(|s| s.description.clone())
        .unwrap_or_else(|| {
            format!(
                "Вакансия: {}.\nОбязательные навыки, указанные для этой вакансии: {}.",
                job.title,
                job.skills.join(", ")
            )
        });
    Ok(PublicDraft {
        id,
        title: job.title,
        company: job.company,
        description,
        url,
    })
}

impl PublicDraft {
    fn shared_id(&self, conn: &Connection, site: &str) -> store::Result<Option<i64>> {
        if let Some(id) = store::catalog::linked_id(conn, site, self.id)? {
            return Ok(Some(id));
        }
        store::catalog::shared_id(
            conn,
            site,
            &self.title,
            &self.company,
            &self.description,
            self.url.as_deref(),
        )
    }

    fn matches(&self, other: &catalog::CatalogEntry) -> bool {
        catalog_identity::matches(
            (
                &self.title,
                &self.company,
                &self.description,
                self.url.as_deref(),
            ),
            (
                &other.title,
                &other.company,
                &other.description,
                other.url.as_deref(),
            ),
        )
    }
}

#[tauri::command]
pub(crate) fn publication_preview(db: Db<'_>, site: String) -> Result<Vec<Preview>, String> {
    let site = catalog::normalized_site(&site)?;
    with_db(db, |conn| {
        let jobs = store::library(conn)?.vacancies;
        let mut previews = Vec::with_capacity(jobs.len());
        for job in jobs {
            if let Some(id) = job.id
                && (local_only(conn, id)? || from_pilot(conn, id)?)
            {
                continue;
            }
            let mut draft = draft(conn, job)?;
            let pending_text: Option<String> = conn
                .query_row(
                    "SELECT description FROM publication_pending WHERE site=? AND vacancy_id=?",
                    params![site, draft.id],
                    |r| r.get(0),
                )
                .optional()?;
            let pending = pending_text.is_some();
            if let Some(text) = pending_text.filter(|value| !value.is_empty()) {
                draft.description = text;
            }
            let remote_id = draft.shared_id(conn, &site)?;
            previews.push(Preview {
                draft,
                remote_id,
                pending,
            });
        }
        Ok(previews)
    })
}

#[derive(Serialize)]
pub(crate) struct Outbox {
    cursor: i64,
    items: Vec<PublicDraft>,
}

// Consent starts with the current collection. Never relay another catalog's
// records, the background inbox or an unresolved manual publication.
fn outbox(conn: &mut Connection, after: Option<i64>) -> store::Result<Outbox> {
    let last: i64 = conn.query_row("SELECT coalesce(max(id),0) FROM vacancy", [], |r| r.get(0))?;
    let Some(after) = after else {
        return Ok(Outbox {
            cursor: last,
            items: vec![],
        });
    };
    let ids = conn
        .prepare_cached(
            "SELECT v.id FROM vacancy v WHERE v.id > ?1
         AND NOT EXISTS (SELECT 1 FROM catalog_vacancy c WHERE c.vacancy_id=v.id)
         AND NOT EXISTS (SELECT 1 FROM publication_pending p WHERE p.vacancy_id=v.id)
         AND NOT EXISTS (SELECT 1 FROM vacancy_inbox i WHERE i.vacancy_id=v.id)
         AND NOT EXISTS (SELECT 1 FROM archived_vacancy a WHERE a.vacancy_id=v.id)
         ORDER BY v.id LIMIT 20",
        )?
        .query_map([after], |r| r.get::<_, i64>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    let mut items = Vec::with_capacity(ids.len());
    let cursor = ids.last().copied().unwrap_or(last.max(after));
    for id in ids {
        if local_only(conn, id)? {
            continue;
        }
        let job = store::job(conn, id)?;
        items.push(draft(conn, job)?);
    }
    Ok(Outbox { cursor, items })
}

#[tauri::command]
pub(crate) fn catalog_outbox(db: Db<'_>, after: Option<i64>) -> Result<Outbox, String> {
    with_db(db, |conn| outbox(conn, after))
}

enum Claim {
    Linked(i64),
    Send(String),
}

fn claim(
    conn: &mut Connection,
    site: &str,
    item: &PublicDraft,
    retry: bool,
) -> store::Result<Claim> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if from_pilot(&tx, item.id)? {
        return Err("Вакансия из каталога v3. / Imported from the v3 catalog.".into());
    }
    if local_only(&tx, item.id)?
        || item.url.as_deref().is_some_and(|value| {
            reqwest::Url::parse(value).is_ok_and(|url| url.host_str() == Some("himalayas.app"))
        })
    {
        return Err("Вакансии Himalayas нельзя публиковать в общем каталоге. / Himalayas jobs cannot be shared with the catalog.".into());
    }
    if let Some(id) = item.shared_id(&tx, site)? {
        return Ok(Claim::Linked(id));
    }
    if item.title.trim().is_empty()
        || item.title.chars().count() > 200
        || item.company.chars().count() > 200
        || item.description.trim().chars().count() < 50
        || item.description.chars().count() > 20_000
    {
        return Err("Проверьте название (1–200), компанию (до 200) и описание (50–20 000 символов). / Check title, company and description lengths.".into());
    }
    if let Some(url) = &item.url {
        let valid = reqwest::Url::parse(url).is_ok_and(|parsed| {
            matches!(parsed.scheme(), "http" | "https")
                && parsed.host().is_some()
                && parsed.username().is_empty()
                && parsed.password().is_none()
        });
        if !valid || url.chars().count() > 500 || url.chars().any(char::is_control) {
            return Err("Проверьте ссылку на вакансию (до 500 символов). / Check the vacancy URL (up to 500 characters).".into());
        }
    }
    // A second local copy must not bypass an unresolved POST from this collection.
    if store::catalog::pending_id(
        &tx,
        site,
        (
            &item.title,
            &item.company,
            &item.description,
            item.url.as_deref(),
        ),
        Some(item.id),
    )?
    .is_some()
    {
        return Err("Такая вакансия уже ожидает сверки с каталогом. / A matching vacancy is already awaiting verification.".into());
    }
    let inserted = tx.execute(
        "INSERT INTO publication_pending(site,vacancy_id,description) VALUES(?,?,?)
         ON CONFLICT(site,vacancy_id) DO NOTHING",
        params![site, item.id, item.description],
    )?;
    if inserted == 0 && !retry {
        return Err(UNCERTAIN.into());
    }
    if inserted == 0 {
        tx.execute("UPDATE publication_pending SET claim=lower(hex(randomblob(16))),description=?3 WHERE site=?1 AND vacancy_id=?2", params![site,item.id,item.description])?;
    }
    let nonce = tx.query_row(
        "SELECT claim FROM publication_pending WHERE site=? AND vacancy_id=?",
        params![site, item.id],
        |r| r.get(0),
    )?;
    tx.commit()?;
    Ok(Claim::Send(nonce))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Publication {
    remote_id: i64,
    existing: bool,
}

fn conflict_ids(body: &[u8]) -> Vec<i64> {
    let Ok(root) = serde_json::from_slice::<serde_json::Value>(body) else {
        return Vec::new();
    };
    let details = &root["details"];
    let valid = |id: &serde_json::Value| {
        id.as_i64()
            .filter(|id| (1..=9_007_199_254_740_991).contains(id))
    };
    if let Some(id) = valid(&details["id"]) {
        return vec![id];
    }
    details["similar"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|row| row["isPrivate"] == false)
        .filter_map(|row| valid(&row["id"]))
        .take(5)
        .collect()
}

// A similarity score by itself is never proof. Do not override the server's duplicate check.
async fn verified_duplicate(
    site: &str,
    token: &str,
    item: &PublicDraft,
    body: &[u8],
) -> Result<Option<catalog::CatalogEntry>, String> {
    for id in conflict_ids(body) {
        let entry = match catalog::detail(site, token, id).await {
            Ok(entry) => entry,
            Err(error) if error == catalog::AUTH => return Err(error),
            Err(_) => continue,
        };
        if item.matches(&entry) {
            return Ok(Some(entry));
        }
    }
    Ok(None)
}

#[tauri::command]
pub(crate) async fn publish_vacancy(
    app: tauri::AppHandle,
    session_id: String,
    item: PublicDraft,
    retry: bool,
) -> Result<Publication, String> {
    let _guard = PUBLISH.try_lock().map_err(|_| BUSY)?;
    let site = catalog::normalized_site(SITE)?;
    let token = session::token(&app, &session_id, None).await?;
    let req = catalog::vacancy_post(&site, &token)?.json(&serde_json::json!({
        "title":item.title, "company":item.company, "description":item.description,"url":item.url,
        "isPrivate":false,"source":"manual"
    }));
    let nonce =
        match session::with_current(&app, &session_id, |conn| claim(conn, &site, &item, retry))? {
            Claim::Linked(remote_id) => {
                return Ok(Publication {
                    remote_id,
                    existing: true,
                });
            }
            Claim::Send(nonce) => nonce,
        };
    let response = req.send().await.map_err(|_| UNCERTAIN)?;
    let status = response.status();
    if status.is_client_error() && status.as_u16() != 408 {
        let duplicate = if status == reqwest::StatusCode::CONFLICT
            && let Ok(bytes) = catalog::response_bytes(response).await
        {
            verified_duplicate(&site, &token, &item, &bytes).await
        } else {
            Ok(None)
        };
        if let Ok(Some(entry)) = duplicate {
            return session::with_current(&app, &session_id, |conn| {
                store::catalog::link_claim(
                    conn,
                    &site,
                    item.id,
                    entry.id,
                    &nonce,
                    store::catalog::Snapshot {
                        description: &entry.description,
                        url: entry.url.as_deref(),
                        published: entry.published_at.as_deref(),
                    },
                )?;
                Ok(Publication {
                    remote_id: entry.id,
                    existing: true,
                })
            })
            .map_err(|_| UNCERTAIN.to_owned());
        }
        session::with_current(&app, &session_id, |conn| {
            conn.execute(
                "DELETE FROM publication_pending WHERE site=? AND vacancy_id=? AND claim=?",
                params![site, item.id, nonce],
            )?;
            Ok(())
        })?;
        if duplicate.is_err() || matches!(status.as_u16(), 401 | 403) {
            // Renew the account but never replay a publication automatically.
            session::token(&app, &session_id, Some(&token)).await?;
            return Err("Доступ обновлён. Сверьте каталог перед повторной отправкой. / Access renewed. Check the catalog before resubmitting.".into());
        }
        return Err(match status.as_u16() {
            409 => DUPLICATE.into(),
            422 => "Сайт отклонил поля вакансии. / The site rejected the vacancy fields.".into(),
            429 => "Достигнут лимит запросов сайта. / The site rate limit was reached.".into(),
            n => format!("Отклонено сайтом / Site rejected the request (HTTP {n})."),
        });
    }
    if !status.is_success() {
        return Err(UNCERTAIN.into());
    }
    let body = catalog::response_bytes(response)
        .await
        .map_err(|_| UNCERTAIN)?;
    let entry = catalog::publication_receipt(&body).map_err(|_| UNCERTAIN)?;
    if !same_preview(&item, &entry) {
        return Err(UNCERTAIN.into());
    }
    session::with_current(&app, &session_id, |conn| {
        store::catalog::link_claim(
            conn,
            &site,
            item.id,
            entry.id,
            &nonce,
            store::catalog::Snapshot {
                description: &entry.description,
                url: entry.url.as_deref(),
                published: entry.published_at.as_deref(),
            },
        )?;
        Ok(Publication {
            remote_id: entry.id,
            existing: false,
        })
    })
    .map_err(|_| UNCERTAIN.to_owned())
}

fn same_preview(item: &PublicDraft, entry: &catalog::CatalogEntry) -> bool {
    entry.title.trim() == item.title.trim()
        && entry.company.trim() == item.company.trim()
        && entry.description.trim() == item.description.trim()
        && entry.url == item.url
}

/// Recover an existing publication by verifying the public record before linking it.
#[tauri::command]
pub(crate) async fn resolve_publication(
    app: tauri::AppHandle,
    session_id: String,
    item: PublicDraft,
    remote_id: i64,
) -> Result<i64, String> {
    let _guard = PUBLISH.try_lock().map_err(|_| BUSY)?;
    let site = catalog::normalized_site(SITE)?;
    let existing = session::read(&app, &session_id, |token| async move {
        catalog::detail(SITE, &token, remote_id).await
    })
    .await?;
    if !same_preview(&item, &existing) {
        return Err("Содержимое общей вакансии отличается от предпросмотра. / The public vacancy differs from the preview.".into());
    }
    session::with_current(&app, &session_id, |conn| {
        store::catalog::link_verified(
            conn,
            &site,
            item.id,
            remote_id,
            store::catalog::Snapshot {
                description: &existing.description,
                url: existing.url.as_deref(),
                published: existing.published_at.as_deref(),
            },
        )?;
        Ok(remote_id)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exchange_starts_at_consent_and_skips_imports_inbox_and_unresolved_posts() {
        let mut db = store::open(std::path::Path::new(":memory:")).unwrap();
        let job = |name: &str| store::Job {
            id: None,
            title: name.into(),
            company: "Example".into(),
            skills: vec!["Rust".into()],
        };
        let old = store::save_job(&mut db, job("Old")).unwrap();
        let start = outbox(&mut db, None).unwrap();
        assert_eq!(start.cursor, old);
        assert!(start.items.is_empty());
        store::catalog::import(
            &mut db,
            "https://example.test",
            5,
            job("Remote"),
            "Remote",
            None,
        )
        .unwrap();
        let inbox = store::save_job(&mut db, job("Scheduled")).unwrap();
        db.execute(
            "INSERT INTO vacancy_inbox(vacancy_id,provider) VALUES(?1,'hh')",
            [inbox],
        )
        .unwrap();
        let new = store::save_job(&mut db, job("New")).unwrap();
        let batch = outbox(&mut db, Some(start.cursor)).unwrap();
        assert_eq!(batch.items.len(), 1);
        assert_eq!(batch.items[0].id, new);
        assert!(
            outbox(&mut db, Some(batch.cursor))
                .unwrap()
                .items
                .is_empty()
        );
        claim(&mut db, "https://example.test", &batch.items[0], false).unwrap();
        assert!(
            outbox(&mut db, Some(start.cursor))
                .unwrap()
                .items
                .is_empty()
        );
    }

    #[test]
    fn pilot_import_on_default_port_cannot_be_relayed_to_v2() {
        let mut conn = store::open(std::path::Path::new(":memory:")).unwrap();
        let rev = crate::browser_profiles::revision(&conn).unwrap();
        let card = crate::catalog_v3::card::Card {
            title: "Data Engineer".into(),
            source: "hh".into(),
            url: "https://hh.ru/vacancy/543".into(),
            description: "Build data pipelines and test operational software.".into(),
            ..Default::default()
        };
        let id = store::catalog::v3::import(&mut conn, "http://127.0.0.1:80", 1, card, &rev)
            .unwrap()
            .id;
        assert!(from_pilot(&conn, id).unwrap());
        assert!(outbox(&mut conn, Some(0)).unwrap().items.is_empty());
        let job = store::job(&mut conn, id).unwrap();
        let item = draft(&conn, job).unwrap();
        assert!(claim(&mut conn, "https://example.test", &item, false).is_err());
    }

    #[test]
    fn v3_import_does_not_hide_an_unresolved_v2_post() {
        let mut db = store::open(std::path::Path::new(":memory:")).unwrap();
        let draft = store::intake::Draft {
            title: "Data Engineer".into(),
            company: "Example".into(),
            skills: vec!["Rust".into()],
            description: "Build data pipelines and test operational software.".into(),
            url: "https://hh.ru/vacancy/1234".into(),
            application_url: None,
            published_at: None,
            metadata: None,
        };
        let id = store::intake::save(&mut db, &draft).unwrap().id;
        let job = store::job(&mut db, id).unwrap();
        let item = super::draft(&db, job).unwrap();
        let site = "https://example.test";
        let Claim::Send(initial) = claim(&mut db, site, &item, false).unwrap() else {
            panic!()
        };
        let rev = crate::browser_profiles::revision(&db).unwrap();
        let card = store::catalog::v3::snapshot(&db.transaction().unwrap(), id).unwrap();
        let result =
            store::catalog::v3::import(&mut db, "http://127.0.0.1:12345", 5, card, &rev).unwrap();
        assert!(result.existing);
        assert_eq!(result.id, id);
        assert!(!from_pilot(&db, id).unwrap());
        let Claim::Send(retry) = claim(&mut db, site, &item, true).unwrap() else {
            panic!()
        };
        assert_ne!(initial, retry);
    }

    #[test]
    fn himalayas_stays_out_of_manual_and_automatic_sharing_after_edits() {
        let mut db = store::open(std::path::Path::new(":memory:")).unwrap();
        let original = store::intake::Draft {
            title: "Engineer".into(),
            company: "Example".into(),
            skills: vec![],
            description: "Build and maintain a remote engineering platform in Rust.".into(),
            url: "https://himalayas.app/companies/example/jobs/engineer?utm_source=rss".into(),
            application_url: None,
            published_at: None,
            metadata: None,
        };
        let mut edited = original.clone();
        edited.url.clear();
        let id = store::intake::save_review(
            &mut db,
            &edited,
            store::intake::Review {
                original: Some(&original),
                analysis: None,
                requirements: None,
            },
        )
        .unwrap()
        .id;
        let batch = outbox(&mut db, Some(0)).unwrap();
        assert!(batch.items.is_empty());
        assert_eq!(batch.cursor, id);
        let job = store::job(&mut db, id).unwrap();
        let item = draft(&db, job).unwrap();
        assert!(item.url.is_none());
        assert!(
            claim(&mut db, "https://example.test", &item, false)
                .err()
                .unwrap()
                .to_string()
                .contains("Himalayas")
        );
    }

    #[test]
    fn himalayas_linked_from_telegram_stays_local() {
        let mut db = store::open(std::path::Path::new(":memory:")).unwrap();
        let post = store::intake::Draft {
            title: "Rust engineer".into(),
            company: "Example".into(),
            skills: vec![],
            description: "Rust engineer\nApply: https://himalayas.app/companies/example/jobs/rust"
                .into(),
            url: "https://t.me/example_jobs/123".into(),
            application_url: None,
            published_at: None,
            metadata: None,
        };
        let id = store::intake::save(&mut db, &post).unwrap().id;
        assert!(local_only(&db, id).unwrap());
        assert!(outbox(&mut db, Some(0)).unwrap().items.is_empty());
    }

    #[test]
    fn conflict_ids_skip_private_malformed_and_out_of_range_candidates() {
        assert_eq!(conflict_ids(br#"{"details":{"id":8}}"#), [8]);
        assert_eq!(
            conflict_ids(
                br#"{"details":{"similar":[
            {"id":1,"isPrivate":true},{"id":2},{"id":-3,"isPrivate":false},
            {"id":4,"isPrivate":false},{"id":9007199254740992,"isPrivate":false}
        ]}}"#
            ),
            [4]
        );
        assert!(conflict_ids(b"not json").is_empty());
    }

    #[test]
    fn duplicate_local_cards_cannot_bypass_a_pending_or_confirmed_publication() {
        let mut db = store::open(std::path::Path::new(":memory:")).unwrap();
        let mut add = || {
            store::save_job(
                &mut db,
                store::Job {
                    id: None,
                    title: "Platform".into(),
                    company: "Demo".into(),
                    skills: vec!["SQL".into()],
                },
            )
            .unwrap()
        };
        let (first, second) = (add(), add());
        let site = "https://jobs.example";
        let mut item = PublicDraft {
            id: first,
            title: "Platform".into(),
            company: "Demo".into(),
            description: "Develop and operate the production database platform with PostgreSQL."
                .into(),
            url: None,
        };
        let Claim::Send(nonce) = claim(&mut db, site, &item, false).unwrap() else {
            panic!()
        };
        item.id = second;
        assert!(claim(&mut db, site, &item, true).is_err());
        store::catalog::link_claim(
            &mut db,
            site,
            first,
            42,
            &nonce,
            store::catalog::Snapshot {
                description: &item.description,
                url: None,
                published: None,
            },
        )
        .unwrap();
        assert!(matches!(
            claim(&mut db, site, &item, false).unwrap(),
            Claim::Linked(42)
        ));
        assert!(matches!(
            claim(&mut db, "https://other.example", &item, false).unwrap(),
            Claim::Send(_)
        ));
    }

    #[test]
    fn uncertain_publication_retries_with_a_new_claim_and_keeps_the_confirmed_preview() {
        let site = "https://jobs.example";
        let mut db = store::open(std::path::Path::new(":memory:")).unwrap();
        let job = store::Job {
            id: None,
            title: "Developer".into(),
            company: "Demo".into(),
            skills: vec!["Rust".into()],
        };
        let id = store::save_job(&mut db, job).unwrap();
        let mut item = PublicDraft {
            id,
            title: "Developer".into(),
            company: "Demo".into(),
            description: "Build a local desktop application using Rust and SQLite.".into(),
            url: None,
        };
        let valid = item.description.clone();
        item.description.push_str(&" ".repeat(20_000));
        let rejected = claim(&mut db, site, &item, false).err().unwrap();
        assert!(
            rejected
                .to_string()
                .contains("Check title, company and description lengths")
        );
        item.description = valid;
        let Claim::Send(first) = claim(&mut db, site, &item, false).unwrap() else {
            panic!("Expected to send the first request");
        };
        item.description.push_str(" Support macOS.");
        assert_eq!(
            claim(&mut db, site, &item, false)
                .err()
                .unwrap()
                .to_string(),
            UNCERTAIN
        );
        let Claim::Send(retry) = claim(&mut db, site, &item, true).unwrap() else {
            panic!("Expected to send the confirmed retry");
        };
        assert_ne!(first, retry);
        let pending: String = db
            .query_row(
                "SELECT description FROM publication_pending WHERE site=? AND vacancy_id=?",
                params![site, id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(pending, item.description);
        assert!(
            store::catalog::link_claim(
                &mut db,
                site,
                id,
                10,
                &first,
                store::catalog::Snapshot {
                    description: &pending,
                    url: None,
                    published: None
                }
            )
            .is_err()
        );
        store::catalog::link_claim(
            &mut db,
            site,
            id,
            11,
            &retry,
            store::catalog::Snapshot {
                description: &pending,
                url: None,
                published: None,
            },
        )
        .unwrap();
        assert!(matches!(
            claim(&mut db, site, &item, false).unwrap(),
            Claim::Linked(11)
        ));
        assert_eq!(
            store::catalog::sources(&db, id).unwrap()[0].description,
            item.description
        );
    }
}
