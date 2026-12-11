//! Publish a previewed snapshot through the site's shared-vacancy API.
use crate::{Db, catalog, store, with_db};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

static PUBLISH: Mutex<()> = Mutex::const_new(());
const BUSY: &str = "Публикация уже выполняется. / Publication already in progress.";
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

fn draft(conn: &Connection, job: store::Job) -> store::Result<PublicDraft> {
    let id = job.id.ok_or("Missing vacancy ID")?;
    let sources = crate::intake::sources(conn, id)?;
    let source = sources
        .iter()
        .find(|s| !s.description.trim().is_empty())
        .or_else(|| sources.iter().find(|s| s.url.is_some()));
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

#[tauri::command]
pub(crate) fn publication_preview(db: Db<'_>, site: String) -> Result<Vec<Preview>, String> {
    let site = catalog::normalized_site(&site)?;
    with_db(db, |conn| {
        let jobs = store::library(conn)?.vacancies;
        let mut previews = Vec::with_capacity(jobs.len());
        for job in jobs {
            let mut draft = draft(conn, job)?;
            let remote_id = store::catalog::linked_id(conn, &site, draft.id)?;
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
            previews.push(Preview {
                draft,
                remote_id,
                pending,
            });
        }
        Ok(previews)
    })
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
    if let Some(id) = store::catalog::linked_id(&tx, site, item.id)? {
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

#[tauri::command]
pub(crate) async fn publish_vacancy(
    db: Db<'_>,
    site: String,
    token: String,
    item: PublicDraft,
    retry: bool,
) -> Result<i64, String> {
    let _guard = PUBLISH.try_lock().map_err(|_| BUSY)?;
    let site = catalog::normalized_site(&site)?;
    let req = catalog::vacancy_post(&site, &token)?.json(&serde_json::json!({
        "title":item.title, "company":item.company, "description":item.description,"url":item.url,
        "isPrivate":false,"source":"manual"
    }));
    let nonce = match with_db(db.clone(), |conn| claim(conn, &site, &item, retry))? {
        Claim::Linked(id) => return Ok(id),
        Claim::Send(nonce) => nonce,
    };
    let response = req.send().await.map_err(|_| UNCERTAIN)?;
    let status = response.status();
    if status.is_client_error() && status.as_u16() != 408 {
        with_db(db, |conn| {
            conn.execute(
                "DELETE FROM publication_pending WHERE site=? AND vacancy_id=? AND claim=?",
                params![site, item.id, nonce],
            )?;
            Ok(())
        })?;
        return Err(match status.as_u16() {
            401|403=>"Нужен повторный вход на сайт. / Sign in to the site again.".into(),
            409=>"Сайт обнаружил дубликат. Проверьте существующую вакансию в каталоге. / The site found a duplicate. Check the existing vacancy.".into(),
            422=>"Сайт отклонил поля вакансии. / The site rejected the vacancy fields.".into(),
            429=>"Достигнут лимит запросов сайта. / The site rate limit was reached.".into(),
            n=>format!("Отклонено сайтом / Site rejected the request (HTTP {n})."),
        });
    }
    if !status.is_success() {
        return Err(UNCERTAIN.into());
    }
    let body = catalog::response_bytes(response)
        .await
        .map_err(|_| UNCERTAIN)?;
    let root: serde_json::Value = serde_json::from_slice(&body).map_err(|_| UNCERTAIN)?;
    let resource = root.get("data").unwrap_or(&root);
    let id = resource["id"]
        .as_i64()
        .filter(|id| (1..=9_007_199_254_740_991).contains(id))
        .ok_or(UNCERTAIN)?;
    if resource["isPrivate"] != false || resource["title"].as_str() != Some(item.title.trim()) {
        return Err(UNCERTAIN.into());
    }
    with_db(db, |conn| {
        store::catalog::link_claim(
            conn,
            &site,
            item.id,
            id,
            &nonce,
            &item.description,
            item.url.as_deref(),
        )?;
        Ok(id)
    })
    .map_err(|_| UNCERTAIN.to_string())
}

/// Recover an existing publication by verifying the public record before linking it.
#[tauri::command]
pub(crate) async fn resolve_publication(
    db: Db<'_>,
    site: String,
    token: String,
    item: PublicDraft,
    remote_id: i64,
) -> Result<i64, String> {
    let _guard = PUBLISH.try_lock().map_err(|_| BUSY)?;
    let site = catalog::normalized_site(&site)?;
    let existing = catalog::detail(&site, &token, remote_id).await?;
    if existing.id != remote_id
        || existing.title.trim() != item.title.trim()
        || existing.company.trim() != item.company.trim()
        || existing.description.trim() != item.description.trim()
        || existing.url.as_deref() != item.url.as_deref()
    {
        return Err("Содержимое общей вакансии отличается от предпросмотра. / The public vacancy differs from the preview.".into());
    }
    with_db(db, |conn| {
        store::catalog::link_snapshot(
            conn,
            &site,
            item.id,
            remote_id,
            &item.description,
            item.url.as_deref(),
        )?;
        Ok(remote_id)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert!(store::catalog::link_claim(&mut db, site, id, 10, &first, &pending, None).is_err());
        store::catalog::link_claim(&mut db, site, id, 11, &retry, &pending, None).unwrap();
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
