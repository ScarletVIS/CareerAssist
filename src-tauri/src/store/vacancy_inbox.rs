use super::{Result, scheduled_sources::Provider};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Clone, Copy, Default, Deserialize, Serialize, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
enum Status {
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

#[cfg(test)]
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{
        self,
        intake::{self, Draft, Review},
    };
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
    fn catalog_import_hides_linkedin_stub() {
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
        assert!(
            store::linkedin_searches::pending_descriptions(&db, 1, 10)
                .unwrap()
                .is_empty()
        );
        assert_eq!(store::library(&mut db).unwrap().vacancies.len(), 1);
    }

    fn pending_status(db: &Connection) -> Option<Status> {
        db.query_row(
            "SELECT status FROM linkedin_inbox_state WHERE url=?",
            [LINK],
            |row| row.get(0),
        )
        .optional()
        .unwrap()
    }

    #[test]
    fn pending_linkedin_favorite_survives_failed_import_archive_and_backup() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("inbox.sqlite3");
        let mut db = store::open(&path).unwrap();
        let item = draft(LINK, DESCRIPTION);
        queue(&db, 1, &item);
        db.execute(
            "INSERT INTO linkedin_inbox_state(url,status) VALUES(?,'favorite')",
            [LINK],
        )
        .unwrap();
        let save = |db: &mut Connection| {
            store::scheduled_sources::save_board_post(
                db,
                Provider::Linkedin,
                1,
                &item,
                &item,
                Review::default(),
            )
        };
        db.execute_batch(
            "CREATE TEMP TRIGGER fail_inbox BEFORE INSERT ON vacancy_inbox
             BEGIN SELECT RAISE(ABORT,'fixture transaction failure'); END;",
        )
        .unwrap();
        assert!(save(&mut db).is_err());
        assert!(store::library(&mut db).unwrap().vacancies.is_empty());
        assert_eq!(pending_status(&db), Some(Status::Favorite));
        db.execute_batch("DROP TRIGGER fail_inbox").unwrap();
        assert!(save(&mut db).unwrap());
        assert_eq!(pending_status(&db), None);
        assert_eq!(favorite_ids(&db).unwrap(), [1]);
        db.execute(
            "UPDATE vacancy_age SET added_at=unixepoch()-31*86400 WHERE vacancy_id=1",
            [],
        )
        .unwrap();
        drop(db);

        let mut db = store::open(&path).unwrap();
        assert_eq!(favorite_ids(&db).unwrap(), [1]);
        let copy = store::backup::export(&mut db).unwrap();
        store::backup::restore(&mut db, &copy).unwrap();
        assert_eq!(favorite_ids(&db).unwrap(), [1]);
        store::delete_job(&mut db, 1).unwrap();
        assert!(favorite_ids(&db).unwrap().is_empty());
    }

    #[test]
    fn removing_a_search_cleans_the_pending_status_after_its_last_copy() {
        let db = store::open(Path::new(":memory:")).unwrap();
        queue(&db, 1, &draft(LINK, ""));
        queue(&db, 2, &draft(LINK, DESCRIPTION));
        db.execute(
            "INSERT INTO linkedin_inbox_state(url,status) VALUES(?,'hidden')",
            [LINK],
        )
        .unwrap();
        store::linkedin_searches::remove(&db, 2).unwrap();
        assert_eq!(pending_status(&db), Some(Status::Hidden));
        store::linkedin_searches::remove(&db, 1).unwrap();
        assert_eq!(pending_status(&db), None);
    }

    #[test]
    fn upgrade_preserves_the_linkedin_source_for_an_existing_vacancy() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("older.sqlite3");
        let mut db = store::open(&path).unwrap();
        let original = draft(LINK, "");
        let id = intake::save(&mut db, &original).unwrap().id;
        queue(&db, 1, &original);
        store::drop_v18_tables(&db);
        db.execute_batch("PRAGMA user_version=17").unwrap();
        drop(db);

        let db = store::open(&path).unwrap();
        let saved = snapshot(&db).unwrap();
        assert_eq!(saved.0.len(), 1);
        assert_eq!(saved.0[0].vacancy_id, id);
        assert_eq!(saved.0[0].provider, Provider::Linkedin);
        assert_eq!(saved.0[0].status, Status::New);
    }
}
