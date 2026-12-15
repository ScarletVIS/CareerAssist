use super::catalog::NOT_IMPORTED;
use super::{
    Result,
    intake::{self, Draft, Imported, Review},
    scheduled_sources::Provider,
    vacancy_cards::{self, Card},
};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

const NO_POST: &str =
    "Вакансия уже разобрана или недоступна. / The vacancy was already reviewed or is unavailable.";
const INVALID_TARGET: &str = "Выберите одну вакансию. / Select one vacancy.";

#[derive(Clone, Copy, Default, Deserialize, Serialize, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Status {
    #[default]
    New,
    Favorite,
    Hidden,
}

impl Status {
    fn key(self) -> &'static str {
        match self {
            Self::New => "new",
            Self::Favorite => "favorite",
            Self::Hidden => "hidden",
        }
    }
}

impl rusqlite::types::FromSql for Status {
    fn column_result(value: rusqlite::types::ValueRef<'_>) -> rusqlite::types::FromSqlResult<Self> {
        match value.as_str()? {
            "new" => Ok(Self::New),
            "favorite" => Ok(Self::Favorite),
            "hidden" => Ok(Self::Hidden),
            _ => Err(rusqlite::types::FromSqlError::InvalidType),
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SavedVacancy {
    card: Card,
    provider: Provider,
    status: Status,
    confirmed_skills: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    linkedin_url: Option<String>,
}

#[derive(Serialize)]
struct LinkedInVacancy {
    #[serde(flatten)]
    draft: Draft,
    status: Status,
}

#[derive(Serialize)]
pub(crate) struct Inbox {
    counts: Counts,
    offset: usize,
    vacancies: Vec<SavedVacancy>,
    linkedin: Vec<LinkedInVacancy>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Entry {
    vacancy_id: i64,
    provider: Provider,
    status: Status,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(transparent)]
pub(super) struct Snapshot(Vec<Entry>);

impl Snapshot {
    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

pub(super) fn snapshot(conn: &Connection) -> Result<Snapshot> {
    Ok(Snapshot(
        conn.prepare("SELECT vacancy_id,provider,status FROM vacancy_inbox ORDER BY vacancy_id")?
            .query_map([], |row| {
                Ok(Entry {
                    vacancy_id: row.get(0)?,
                    provider: row.get(1)?,
                    status: row.get(2)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?,
    ))
}

pub(super) fn validate(data: &Snapshot, vacancy_ids: &HashSet<i64>) -> Result<()> {
    let mut seen = HashSet::new();
    if data
        .0
        .iter()
        .any(|item| !vacancy_ids.contains(&item.vacancy_id) || !seen.insert(item.vacancy_id))
    {
        return Err("Некорректная очередь вакансий. / Invalid vacancy inbox.".into());
    }
    Ok(())
}

pub(super) fn restore(tx: &Transaction<'_>, data: &Snapshot) -> Result<()> {
    let mut insert =
        tx.prepare("INSERT INTO vacancy_inbox(vacancy_id,provider,status) VALUES(?1,?2,?3)")?;
    for item in &data.0 {
        insert.execute(params![
            item.vacancy_id,
            item.provider.key(),
            item.status.key()
        ])?;
    }
    Ok(())
}

pub(crate) fn favorite_ids(conn: &Connection) -> Result<Vec<i64>> {
    Ok(conn
        .prepare(
            "SELECT vacancy_id FROM vacancy_inbox WHERE status='favorite' ORDER BY vacancy_id DESC",
        )?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

pub(super) fn mark_scheduled(
    tx: &Transaction<'_>,
    id: i64,
    provider: Provider,
    url: &str,
) -> Result<()> {
    let state = if provider == Provider::Linkedin {
        tx.query_row(
            "DELETE FROM linkedin_inbox_state WHERE url=?1 RETURNING status",
            [url],
            |row| row.get::<_, Status>(0),
        )
        .optional()?
    } else {
        None
    };
    tx.execute(
        "INSERT INTO vacancy_inbox(vacancy_id,provider,status) VALUES(?1,?2,?3)
         ON CONFLICT(vacancy_id) DO UPDATE SET status=excluded.status
         WHERE vacancy_inbox.status='new' AND excluded.status<>'new'",
        params![id, provider.key(), state.unwrap_or_default().key()],
    )?;
    Ok(())
}

const PAGE_SIZE: usize = 20;

#[derive(Default, Serialize)]
struct Counts {
    new: usize,
    favorite: usize,
    hidden: usize,
}

impl Counts {
    fn get(&self, status: Status) -> usize {
        match status {
            Status::New => self.new,
            Status::Favorite => self.favorite,
            Status::Hidden => self.hidden,
        }
    }
}

fn counts(conn: &Connection, selected: Status) -> Result<(Counts, usize)> {
    // Group pending URLs before checking imports. Avoid reading or sorting draft
    // JSON for the thousands of postings outside the requested page.
    let mut stmt = conn.prepare(&format!(
        "WITH pending AS (SELECT DISTINCT url FROM linkedin_search_post WHERE dismissed=0)
         SELECT COALESCE(s.status,'new'),COUNT(*),1 FROM pending p
         LEFT JOIN linkedin_inbox_state s USING(url)
         WHERE {NOT_IMPORTED} GROUP BY COALESCE(s.status,'new')
         UNION ALL
         SELECT status,COUNT(*),0 FROM vacancy_inbox
         WHERE status<>'new' OR vacancy_id NOT IN (SELECT vacancy_id FROM archived_vacancy)
         GROUP BY status"
    ))?;
    let mut rows = stmt.query([])?;
    let mut counts = Counts::default();
    let mut pending = 0;
    while let Some(row) = rows.next()? {
        let status: Status = row.get(0)?;
        let count: usize = row.get(1)?;
        if status == selected && row.get::<_, bool>(2)? {
            pending = count;
        }
        match status {
            Status::New => counts.new += count,
            Status::Favorite => counts.favorite += count,
            Status::Hidden => counts.hidden += count,
        }
    }
    Ok((counts, pending))
}

pub(crate) fn list(conn: &mut Connection, status: Status, offset: usize) -> Result<Inbox> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let (counts, pending) = counts(&tx, status)?;
    let last = counts.get(status).saturating_sub(1) / PAGE_SIZE;
    let offset = (offset / PAGE_SIZE).min(last) * PAGE_SIZE;
    let linkedin = if offset < pending {
        let mut stmt = tx.prepare(&format!(
            "SELECT p.draft FROM linkedin_search_post p
             LEFT JOIN linkedin_inbox_state s USING(url)
             WHERE p.dismissed=0 AND COALESCE(s.status,'new')=?1 AND {NOT_IMPORTED}
             AND p.id=(SELECT id FROM linkedin_search_post WHERE dismissed=0 AND url=p.url
                       ORDER BY has_description DESC,id DESC LIMIT 1)
             ORDER BY p.id DESC LIMIT ?2 OFFSET ?3"
        ))?;
        stmt.query_map(params![status.key(), PAGE_SIZE, offset], |row| {
            row.get::<_, String>(0)
        })?
        .map(|draft| {
            Ok(LinkedInVacancy {
                draft: serde_json::from_str(&draft?)?,
                status,
            })
        })
        .collect::<Result<Vec<_>>>()?
    } else {
        Vec::new()
    };

    let mut vacancies = Vec::new();
    if linkedin.len() < PAGE_SIZE && counts.get(status) > offset + linkedin.len() {
        let ids = tx
            .prepare(
                "SELECT vacancy_id FROM vacancy_inbox WHERE status=?1
             AND (?1<>'new' OR vacancy_id NOT IN (SELECT vacancy_id FROM archived_vacancy))
             ORDER BY vacancy_id DESC LIMIT ?2 OFFSET ?3",
            )?
            .query_map(
                params![
                    status.key(),
                    PAGE_SIZE - linkedin.len(),
                    offset.saturating_sub(pending)
                ],
                |row| row.get(0),
            )?
            .collect::<rusqlite::Result<Vec<i64>>>()?;
        let cards = vacancy_cards::page_cards(&tx, &ids)?;
        let mut skills = tx.prepare(
            "SELECT s.name FROM vacancy_skill vs JOIN skill s ON s.id=vs.skill_id
             WHERE vs.vacancy_id=?1 AND (EXISTS (SELECT 1 FROM story_skill ss WHERE ss.skill_id=s.id)
                OR EXISTS (SELECT 1 FROM experience_skill es JOIN experience_entry e ON e.id=es.entry_id
                           WHERE es.skill_id=s.id AND e.kind IN ('workplace','project')))
             ORDER BY s.normalized",
        )?;
        let mut source = tx.prepare(
            "SELECT v.provider,CASE WHEN v.provider='linkedin' AND i.description=''
              AND COALESCE(i.reviewed_description,'')='' THEN i.url END
             FROM vacancy_inbox v LEFT JOIN vacancy_intake i USING(vacancy_id)
             WHERE v.vacancy_id=?1",
        )?;
        for card in cards {
            let confirmed_skills = skills
                .query_map([card.id], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            let (provider, url) = source.query_row([card.id], |r| {
                Ok((r.get(0)?, r.get::<_, Option<String>>(1)?))
            })?;
            vacancies.push(SavedVacancy {
                linkedin_url: url.filter(|url| {
                    !card.has_description() && crate::linkedin::is_canonical_posting(url)
                }),
                card,
                provider,
                status,
                confirmed_skills,
            });
        }
    }
    tx.commit()?;
    Ok(Inbox {
        counts,
        offset,
        vacancies,
        linkedin,
    })
}

fn set_saved_status(conn: &Connection, id: i64, status: Status) -> Result<()> {
    if conn.execute(
        "UPDATE vacancy_inbox SET status=?2 WHERE vacancy_id=?1",
        params![id, status.key()],
    )? == 0
    {
        return Err(NO_POST.into());
    }
    if status == Status::New {
        // An explicit "Show again" should also bring an old entry out of the archive.
        conn.execute(
            "UPDATE vacancy_age SET added_at=unixepoch() WHERE vacancy_id=?1",
            [id],
        )?;
    }
    Ok(())
}

fn linked_vacancy(conn: &Connection, url: &str) -> Result<Option<i64>> {
    Ok(conn
        .query_row(
            "SELECT vacancy_id FROM (
                SELECT vacancy_id, CASE WHEN url=?1 THEN 0 ELSE 1 END AS priority
                FROM vacancy_intake WHERE url=?1 OR reviewed_url=?1
                UNION ALL SELECT vacancy_id,2 FROM vacancy_exchange_key
                WHERE kind='url' AND value=?1
             ) ORDER BY priority,vacancy_id LIMIT 1",
            [url],
            |row| row.get(0),
        )
        .optional()?)
}

pub(crate) fn set_status(
    conn: &mut Connection,
    id: Option<i64>,
    url: Option<&str>,
    status: Status,
) -> Result<()> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    match (id, url) {
        (Some(id), None) => set_saved_status(&tx, id, status)?,
        (None, Some(url)) if crate::linkedin::is_canonical_posting(url) => {
            if let Some(id) = linked_vacancy(&tx, url)? {
                set_saved_status(&tx, id, status)?;
            } else {
                let pending: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM linkedin_search_post WHERE url=?1 AND dismissed=0)",
                    [url],
                    |row| row.get(0),
                )?;
                if !pending {
                    return Err(NO_POST.into());
                }
                if status == Status::New {
                    tx.execute("DELETE FROM linkedin_inbox_state WHERE url=?1", [url])?;
                } else {
                    tx.execute(
                        "INSERT INTO linkedin_inbox_state(url,status) VALUES(?1,?2)
                         ON CONFLICT(url) DO UPDATE SET status=excluded.status",
                        params![url, status.key()],
                    )?;
                }
            }
        }
        _ => return Err(INVALID_TARGET.into()),
    }
    tx.commit()?;
    Ok(())
}

pub(crate) fn paste_linkedin(
    conn: &mut Connection,
    url: &str,
    description: &str,
) -> Result<Imported> {
    let description = description.trim();
    if !crate::linkedin::is_canonical_posting(url) {
        return Err(INVALID_TARGET.into());
    }
    if description.is_empty() || description.chars().count() > 32_000 {
        return Err("Введите описание до 32 000 символов. / Enter a description of up to 32,000 characters.".into());
    }
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let stored: Option<String> = tx
        .query_row(
            "SELECT draft FROM linkedin_search_post WHERE url=?1 AND dismissed=0
             ORDER BY has_description DESC,id DESC LIMIT 1",
            [url],
            |row| row.get(0),
        )
        .optional()?;
    let existing = linked_vacancy(&tx, url)?;
    let original: Draft = if let Some(id) = existing {
        tx.query_row(
            "SELECT v.title,v.company FROM vacancy v JOIN vacancy_inbox q ON q.vacancy_id=v.id
             JOIN vacancy_intake i ON i.vacancy_id=v.id LEFT JOIN fit_vacancy f ON f.vacancy_id=v.id
             WHERE v.id=?1 AND q.provider='linkedin' AND i.url=?2 AND i.description=''
               AND COALESCE(i.reviewed_description,'')='' AND trim(COALESCE(f.description,''))=''",
            params![id, url],
            |r| {
                Ok(Draft {
                    title: r.get(0)?,
                    company: r.get(1)?,
                    skills: Vec::new(),
                    description: String::new(),
                    url: url.to_owned(),
                    application_url: None,
                    published_at: None,
                    metadata: None,
                })
            },
        )
        .optional()?
        .ok_or(NO_POST)?
    } else {
        serde_json::from_str(stored.as_deref().ok_or(NO_POST)?)?
    };
    if original.url != url {
        return Err(INVALID_TARGET.into());
    }
    let mut reviewed = original.clone();
    reviewed.description = description.to_owned();
    let imported = intake::save_review_in_transaction(
        &tx,
        &reviewed,
        Review {
            original: Some(&original),
            ..Review::default()
        },
    )?;
    mark_scheduled(&tx, imported.id, Provider::Linkedin, url)?;
    tx.execute(
        "UPDATE linkedin_search_post SET dismissed=1 WHERE url=?1",
        [url],
    )?;
    tx.commit()?;
    Ok(imported)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store;
    use std::path::Path;

    const LINK: &str = "https://www.linkedin.com/jobs/view/100";
    const DESCRIPTION: &str = "Maintain deployment pipelines, investigate release failures and improve the delivery process.";

    fn draft(url: &str, description: &str) -> Draft {
        Draft {
            title: "Platform engineer".into(),
            company: "Example workshop".into(),
            skills: vec!["Rust".into(), "CI/CD".into()],
            description: description.into(),
            url: url.into(),
            application_url: None,
            published_at: None,
            metadata: None,
        }
    }

    fn queue(conn: &Connection, id: i64, item: &Draft) {
        conn.execute(
            "INSERT INTO linkedin_search(id,input,interval_minutes,result_limit,enabled,next_at)
             VALUES(?1,'Rust',60,10,0,0)",
            [id],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO linkedin_search_post(search_id,url,has_description,draft)
             VALUES(?1,?2,?3,?4)",
            params![
                id,
                item.url,
                !item.description.is_empty(),
                serde_json::to_string(item).unwrap()
            ],
        )
        .unwrap();
    }

    #[test]
    fn mixed_pages_count_distinct_urls_skip_archived_and_clamp_after_triage() {
        let mut db = store::open(Path::new(":memory:")).unwrap();
        db.execute_batch(
            "WITH RECURSIVE seq(n) AS (SELECT 1 UNION ALL SELECT n+1 FROM seq WHERE n<22)
             INSERT INTO vacancy(id,title,company) SELECT n,'Engineer '||n,'Example' FROM seq;
             INSERT INTO vacancy_inbox(vacancy_id,provider,status)
             SELECT id,'hh',CASE id WHEN 1 THEN 'favorite' WHEN 2 THEN 'hidden' ELSE 'new' END FROM vacancy;
             UPDATE vacancy_age SET added_at=unixepoch()-31*86400 WHERE vacancy_id<=3;",
        ).unwrap();
        queue(&db, 1, &draft(LINK, ""));
        queue(&db, 2, &draft(LINK, DESCRIPTION));
        queue(&db, 3, &draft("https://www.linkedin.com/jobs/view/101", ""));
        let first = list(&mut db, Status::New, 0).unwrap();
        assert_eq!(first.counts.new, 21);
        assert_eq!(first.counts.hidden, 1);
        assert_eq!(first.counts.favorite, 1);
        assert_eq!(first.linkedin.len(), 2);
        assert_eq!(first.linkedin[1].draft.description, DESCRIPTION);
        assert_eq!(first.vacancies.len(), 18);
        assert_eq!(first.vacancies[0].card.id, 22);
        assert_eq!(first.vacancies[17].card.id, 5);

        let last = list(&mut db, Status::New, usize::MAX).unwrap();
        assert_eq!(last.offset, 20);
        assert!(last.linkedin.is_empty());
        assert_eq!(last.vacancies.len(), 1);
        assert_eq!(last.vacancies[0].card.id, 4);
        set_status(&mut db, Some(4), None, Status::Hidden).unwrap();
        assert_eq!(list(&mut db, Status::New, 20).unwrap().offset, 0);
        set_status(&mut db, Some(2), None, Status::New).unwrap();
        let restored = list(&mut db, Status::New, 20).unwrap();
        assert_eq!(restored.vacancies[0].card.id, 2);
    }

    #[test]
    fn pending_page_only_decodes_selected_drafts() {
        let mut db = store::open(Path::new(":memory:")).unwrap();
        queue(&db, 1, &draft(LINK, ""));
        for id in 2..=21 {
            let url = format!("https://www.linkedin.com/jobs/view/{}", 100 + id);
            queue(&db, id, &draft(&url, ""));
        }
        db.execute(
            "UPDATE linkedin_search_post SET draft='{}' WHERE search_id=1",
            [],
        )
        .unwrap();
        let first = list(&mut db, Status::New, 0).unwrap();
        assert_eq!(first.counts.new, 21);
        assert_eq!(first.linkedin.len(), 20);
        assert!(first.vacancies.is_empty());
        assert!(list(&mut db, Status::New, 20).is_err());
    }

    #[test]
    fn catalog_import_hides_linkedin_stub_and_rejects_stale_actions() {
        let mut db = store::open(Path::new(":memory:")).unwrap();
        queue(&db, 1, &draft(LINK, ""));
        let job = store::Job {
            id: None,
            title: "Engineer".into(),
            company: "Example".into(),
            skills: vec!["Rust".into()],
        };
        store::catalog::import(
            &mut db,
            "https://jobs.example",
            42,
            job,
            DESCRIPTION,
            Some("https://de.linkedin.com/jobs/view/engineer-100?trk=jobs"),
        )
        .unwrap();
        assert!(list(&mut db, Status::New, 0).unwrap().linkedin.is_empty());
        assert!(
            store::linkedin_searches::pending_descriptions(&db, 1, 10)
                .unwrap()
                .is_empty()
        );
        assert!(paste_linkedin(&mut db, LINK, "Stale text").is_err());
        assert!(set_status(&mut db, None, Some(LINK), Status::Favorite).is_err());
        assert_eq!(store::library(&mut db).unwrap().vacancies.len(), 1);
    }

    #[test]
    fn pending_linkedin_favorite_survives_failed_write_and_moves_to_saved_vacancy() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("inbox.sqlite3");
        let mut conn = store::open(&path).unwrap();
        queue(&conn, 1, &draft(LINK, ""));
        queue(&conn, 2, &draft(LINK, ""));
        assert_eq!(list(&mut conn, Status::New, 0).unwrap().linkedin.len(), 1);
        set_status(&mut conn, None, Some(LINK), Status::Favorite).unwrap();
        assert_eq!(
            list(&mut conn, Status::Favorite, 0).unwrap().linkedin[0].status,
            Status::Favorite
        );

        conn.execute_batch(
            "CREATE TEMP TRIGGER fail_inbox BEFORE INSERT ON vacancy_inbox
             BEGIN SELECT RAISE(ABORT,'fixture transaction failure'); END;",
        )
        .unwrap();
        assert!(paste_linkedin(&mut conn, LINK, DESCRIPTION).is_err());
        assert!(vacancy_cards::list(&mut conn, None).unwrap().is_empty());
        assert_eq!(
            list(&mut conn, Status::Favorite, 0).unwrap().linkedin[0].status,
            Status::Favorite
        );
        conn.execute_batch("DROP TRIGGER fail_inbox").unwrap();

        let imported = paste_linkedin(&mut conn, LINK, DESCRIPTION).unwrap();
        assert!(!imported.existing);
        assert_eq!(favorite_ids(&conn).unwrap(), [imported.id]);
        assert!(
            list(&mut conn, Status::Favorite, 0)
                .unwrap()
                .linkedin
                .is_empty()
        );
        assert_eq!(
            intake::source(&conn, imported.id)
                .unwrap()
                .unwrap()
                .description,
            DESCRIPTION
        );

        drop(conn);
        let mut conn = store::open(&path).unwrap();
        assert_eq!(
            list(&mut conn, Status::Favorite, 0).unwrap().vacancies[0].status,
            Status::Favorite
        );
        set_status(&mut conn, Some(imported.id), None, Status::Hidden).unwrap();
        assert_eq!(
            list(&mut conn, Status::Hidden, 0).unwrap().vacancies[0].status,
            Status::Hidden
        );
        set_status(&mut conn, Some(imported.id), None, Status::New).unwrap();
        assert_eq!(
            list(&mut conn, Status::New, 0).unwrap().vacancies[0].status,
            Status::New
        );
        assert!(paste_linkedin(&mut conn, LINK, "Different text").is_err());
    }

    #[test]
    fn scheduled_board_import_keeps_triage_and_matches_actual_case_skills() {
        let mut db = store::open(Path::new(":memory:")).unwrap();
        let item = draft(LINK, DESCRIPTION);
        queue(&db, 1, &item);
        set_status(&mut db, None, Some(LINK), Status::Favorite).unwrap();
        assert!(
            super::super::scheduled_sources::save_board_post(
                &mut db,
                Provider::Linkedin,
                1,
                &item,
                &item,
                Review::default()
            )
            .unwrap()
        );
        let inbox = list(&mut db, Status::Favorite, 0).unwrap();
        let id = inbox.vacancies[0].card.id;
        assert_eq!(inbox.vacancies[0].status, Status::Favorite);
        assert!(inbox.vacancies[0].confirmed_skills.is_empty());
        db.execute(
            "INSERT INTO profile_skill(profile_id,skill_id) SELECT 1,id FROM skill WHERE normalized='rust'",
            [],
        )
        .unwrap();
        store::save_story(
            &mut db,
            store::Story {
                id: None,
                title: "Automated deployments".into(),
                action: "Added tests before deployment".into(),
                result: "Stable releases".into(),
                skills: vec!["CI/CD".into()],
            },
        )
        .unwrap();
        let inbox = list(&mut db, Status::Favorite, 0).unwrap();
        assert_eq!(inbox.vacancies[0].confirmed_skills, ["CI/CD"]);
        assert!(inbox.linkedin.is_empty());
        store::delete_job(&mut db, id).unwrap();
        assert!(
            list(&mut db, Status::Favorite, 0)
                .unwrap()
                .vacancies
                .is_empty()
        );
    }

    #[test]
    fn removing_a_search_cleans_the_pending_status_after_its_last_copy() {
        let mut db = store::open(Path::new(":memory:")).unwrap();
        queue(&db, 1, &draft(LINK, ""));
        queue(&db, 2, &draft(LINK, DESCRIPTION));
        assert_eq!(
            list(&mut db, Status::New, 0).unwrap().linkedin[0]
                .draft
                .description,
            DESCRIPTION
        );
        set_status(&mut db, None, Some(LINK), Status::Hidden).unwrap();

        super::super::linkedin_searches::remove(&db, 2).unwrap();
        assert_eq!(
            list(&mut db, Status::Hidden, 0).unwrap().linkedin[0].status,
            Status::Hidden
        );
        super::super::linkedin_searches::remove(&db, 1).unwrap();
        assert_eq!(
            db.query_row("SELECT COUNT(*) FROM linkedin_inbox_state", [], |row| row
                .get::<_, i64>(
                0
            ))
            .unwrap(),
            0,
        );
    }

    #[test]
    fn upgraded_linkedin_card_can_fill_an_empty_description_without_replacing_it_later() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("older.sqlite3");
        let mut db = store::open(&path).unwrap();
        let original = draft(LINK, "");
        let id = intake::save(&mut db, &original).unwrap().id;
        queue(&db, 1, &original);
        store::drop_v18_tables(&db);
        db.execute_batch("PRAGMA user_version=17").unwrap();
        drop(db);

        let mut db = store::open(&path).unwrap();
        let view = list(&mut db, Status::New, 0).unwrap();
        assert_eq!(view.vacancies[0].card.id, id);
        assert_eq!(view.vacancies[0].linkedin_url.as_deref(), Some(LINK));
        assert!(view.linkedin.is_empty());
        set_status(&mut db, Some(id), None, Status::Favorite).unwrap();
        let filled = paste_linkedin(&mut db, LINK, DESCRIPTION).unwrap();
        assert!(filled.existing && filled.description_updated);
        assert_eq!(filled.id, id);
        let view = list(&mut db, Status::Favorite, 0).unwrap();
        assert_eq!(view.vacancies[0].status, Status::Favorite);
        assert!(view.vacancies[0].linkedin_url.is_none());
        assert!(paste_linkedin(&mut db, LINK, "Unexpected replacement").is_err());
        assert_eq!(
            intake::source(&db, id).unwrap().unwrap().description,
            DESCRIPTION
        );
    }
}
