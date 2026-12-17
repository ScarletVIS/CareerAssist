//! A scan is not a publication. Accumulate evidence only for distinct source
//! postings or new publication days provided by the same source.
use super::{Result, intake, workspace};
use crate::catalog_identity;
use rusqlite::{Connection, Transaction, params};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub(crate) fn date(input: &str) -> Option<String> {
    let value = input.trim();
    if value.len() > 10 && !matches!(value.as_bytes()[10], b'T' | b' ') {
        return None;
    }
    let day = value.get(..10)?;
    workspace::validate_date(day).ok()?;
    Some(day.to_owned())
}

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Event {
    vacancy_id: i64,
    source: String,
    day: String,
    confirmed: bool,
}

pub(crate) fn record(
    tx: &Transaction<'_>,
    id: i64,
    url: Option<&str>,
    published: Option<&str>,
    catalog: Option<(&str, i64)>,
) -> Result<()> {
    let source = url
        .and_then(catalog_identity::url_key)
        .or_else(|| catalog.map(|(site, remote)| format!("{site}/api/v2/vacancies/{remote}")));
    let Some(source) = source else { return Ok(()) };
    if let Some(day) = published.and_then(date) {
        // Replace an earlier approximation if the source has supplied its date.
        tx.execute(
            "DELETE FROM vacancy_publication WHERE vacancy_id=?1 AND source=?2 AND confirmed=0",
            params![id, source],
        )?;
        tx.execute(
            "INSERT INTO vacancy_publication VALUES(?1,?2,?3,1) ON CONFLICT DO NOTHING",
            params![id, source, day],
        )?;
    } else {
        tx.execute(
            "INSERT INTO vacancy_publication SELECT ?1,?2,date('now','localtime'),0
           WHERE NOT EXISTS (SELECT 1 FROM vacancy_publication WHERE vacancy_id=?1 AND source=?2)",
            params![id, source],
        )?;
    }
    Ok(())
}

pub(super) fn observe_known(tx: &Transaction<'_>, draft: &intake::Draft) -> Result<()> {
    // Source feeds may contain blank skill labels before the review step.
    let mut candidate = draft.clone();
    candidate.skills.retain(|name| !name.trim().is_empty());
    if let Some(id) = intake::find_duplicate(tx, &candidate)? {
        intake::fill_linked_description(tx, id, &candidate)?;
        record(
            tx,
            id,
            Some(&draft.url),
            draft.published_at.as_deref(),
            None,
        )?;
    }
    Ok(())
}

pub(crate) fn history(conn: &Connection, id: Option<i64>) -> Result<Vec<Event>> {
    let mut stmt = conn.prepare(
        "SELECT vacancy_id,source,day,confirmed FROM vacancy_publication
        WHERE vacancy_id BETWEEN ?1 AND ?2 ORDER BY vacancy_id,day DESC,source",
    )?;
    let rows = stmt.query_map([id.unwrap_or(1), id.unwrap_or(i64::MAX)], |row| {
        Ok(Event {
            vacancy_id: row.get(0)?,
            source: row.get(1)?,
            day: row.get(2)?,
            confirmed: row.get(3)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub(super) fn validate(events: &[Event], ids: &HashSet<i64>) -> Result<()> {
    let mut seen = HashSet::new();
    let mut sources = std::collections::HashMap::new();
    for event in events {
        if !ids.contains(&event.vacancy_id)
            || workspace::validate_date(&event.day).is_err()
            || catalog_identity::source_key(&event.source).as_deref() != Some(&event.source)
            || !seen.insert((event.vacancy_id, &event.source, &event.day))
            || sources
                .insert((event.vacancy_id, &event.source), event.confirmed)
                .is_some_and(|previous| !previous || !event.confirmed)
        {
            return Err("Некорректная история публикаций. / Invalid publication history.".into());
        }
    }
    Ok(())
}

pub(super) fn restore(tx: &Transaction<'_>, events: &[Event]) -> Result<()> {
    let mut stmt = tx.prepare("INSERT INTO vacancy_publication VALUES(?1,?2,?3,?4)")?;
    for event in events {
        stmt.execute(params![
            event.vacancy_id,
            event.source,
            event.day,
            event.confirmed
        ])?;
    }
    normalize_talanto(tx)
}

// Older backups and databases can contain tracking variants of the same UUID.
// Preserve all confirmed dates, or the earliest observation if none are dated.
pub(super) fn normalize_talanto(tx: &Transaction<'_>) -> Result<()> {
    let urls = tx
        .prepare(
            "SELECT DISTINCT source FROM vacancy_publication
         WHERE source GLOB '*://talanto.work/jobs/*' OR source GLOB '*://www.talanto.work/jobs/*'",
        )?
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for url in urls {
        let Some(key) = catalog_identity::talanto_key(&url).filter(|key| key != &url) else {
            continue;
        };
        tx.execute(
            "INSERT INTO vacancy_publication
             SELECT vacancy_id,?2,day,confirmed FROM vacancy_publication WHERE source=?1
             ON CONFLICT(vacancy_id,source,day) DO UPDATE SET confirmed=MAX(confirmed,excluded.confirmed)",
            params![url,key],
        )?;
        tx.execute("DELETE FROM vacancy_publication WHERE source=?1", [&url])?;
        tx.execute(
            "DELETE FROM vacancy_publication AS h WHERE source=?1 AND confirmed=0 AND EXISTS (
                SELECT 1 FROM vacancy_publication x WHERE x.vacancy_id=h.vacancy_id AND x.source=h.source
                AND (x.confirmed=1 OR x.day < h.day))",
            [&key],
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{self, backup};
    use serde_json::{Value, json};

    fn posting(id: u32, day: Option<&str>) -> intake::Draft {
        intake::Draft {
            title: "Systems Engineer".into(),
            company: "Example".into(),
            skills: vec!["Rust".into()],
            description: "Maintain distributed systems for the engineering team and build performance tests for an internal web platform used every day by engineers around the world.".into(),
            url: format!("https://hh.ru/vacancy/{id}"),
            application_url: None,
            metadata: None,
            published_at: day.map(str::to_owned),
        }
    }

    #[test]
    fn reposts_preserve_order_and_distinct_roles_even_after_text_changes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("db");
        let mut db = store::open(&path).unwrap();
        let first = intake::save(&mut db, &posting(1, None)).unwrap().id;
        intake::save(&mut db, &posting(1, None)).unwrap();
        let seen = history(&db, Some(first)).unwrap();
        assert_eq!(seen.len(), 1);
        assert!(!seen[0].confirmed);
        let other = intake::Draft {
            title: "Business Analyst".into(),
            ..posting(3, None)
        };
        assert_ne!(intake::save(&mut db, &other).unwrap().id, first);
        let order = |db: &mut Connection| {
            store::library(db)
                .unwrap()
                .vacancies
                .into_iter()
                .map(|v| v.id)
                .collect::<Vec<_>>()
        };
        let before = order(&mut db);
        for (id, day) in [
            (1, "2026-10-01"),
            (1, "2026-10-01T18:00:00Z"),
            (1, "2026-10-02"),
            (2, "2026-10-03"),
        ] {
            let result = intake::save(&mut db, &posting(id, Some(day))).unwrap();
            assert!(result.existing && result.id == first);
        }
        let mut changed = posting(2, Some("2026-10-04"));
        changed.url = "https://nsk.hh.ru/vacancy/2?ref=search".into();
        changed.description = "The text changed after the new ID was recorded.".into();
        let tx = db.transaction().unwrap();
        observe_known(&tx, &changed).unwrap();
        tx.commit().unwrap();
        drop(db);
        let mut db = store::open(&path).unwrap();
        assert_eq!(intake::save(&mut db, &changed).unwrap().id, first);
        assert_eq!(before, order(&mut db));
        let events = history(&db, Some(first)).unwrap();
        assert_eq!(
            events.iter().map(|e| e.day.as_str()).collect::<Vec<_>>(),
            ["2026-10-04", "2026-10-03", "2026-10-02", "2026-10-01"]
        );
        assert!(events.iter().all(|e| e.confirmed));
        let data = backup::export(&mut db).unwrap();
        store::delete_job(&mut db, first).unwrap();
        assert!(history(&db, Some(first)).unwrap().is_empty());
        backup::restore(&mut db, &data).unwrap();
        assert_eq!(events, history(&db, Some(first)).unwrap());
        assert_eq!(intake::find_duplicate(&db, &changed).unwrap(), Some(first));
        let mut malformed: Value = serde_json::from_str(&data).unwrap();
        malformed["publicationHistory"][0]["day"] = json!("2026-02-30");
        assert!(backup::restore(&mut db, &malformed.to_string()).is_err());
        assert_eq!(events, history(&db, Some(first)).unwrap());
        malformed
            .as_object_mut()
            .unwrap()
            .remove("publicationHistory");
        malformed["version"] = json!(13);
        backup::restore(&mut db, &malformed.to_string()).unwrap();
        assert!(history(&db, None).unwrap().is_empty());
        assert_eq!(before, order(&mut db));
    }

    #[test]
    fn failed_event_insert_rolls_back_the_whole_import() {
        let mut db = store::open(std::path::Path::new(":memory:")).unwrap();
        db.execute_batch(
            "CREATE TRIGGER block_event BEFORE INSERT ON vacancy_publication
            BEGIN SELECT RAISE(ABORT,'full'); END;",
        )
        .unwrap();
        assert!(intake::save(&mut db, &posting(1, None)).is_err());
        assert!(store::library(&mut db).unwrap().vacancies.is_empty());
        assert_eq!(date("2026-02-29"), None);
        assert_eq!(
            date("2024-02-29T01:00:00+07:00").as_deref(),
            Some("2024-02-29")
        );
    }
}
