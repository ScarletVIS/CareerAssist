//! Selectors need only a short label. Fetch the editor's body and source links on demand.
use crate::store::vacancy_cards::dropdown::{Window, WindowQuery};
use crate::{Db, store, with_db};
use rusqlite::{Connection, OptionalExtension, types::Value};
use serde::Serialize;

#[derive(Serialize)]
pub(crate) struct ResumeOption {
    id: i64,
    title: String,
}

type ResumePage = Window<ResumeOption>;

fn options(
    conn: &Connection,
    before: Option<i64>,
    query: &str,
    selected_id: Option<i64>,
) -> store::Result<ResumePage> {
    WindowQuery {
        choices:
            "SELECT id AS value,resume_title(substr(ltrim(body,char(32,9,10,13)),1,90)) AS label
            FROM document_version WHERE vacancy_id IS NULL AND kind='resume'",
        search: "'#'||value||' · '||label",
        descending: true,
        lang: "",
        query,
        cursor: Value::Integer(before.unwrap_or(i64::MAX)),
        selected: selected_id.map_or(Value::Null, Value::Integer),
    }
    .read(conn, |row| {
        Ok(ResumeOption {
            id: row.get(1)?,
            title: row.get(2)?,
        })
    })
}

#[tauri::command]
pub(crate) fn resume_options(
    db: Db<'_>,
    before: Option<i64>,
    query: Option<String>,
    selected_id: Option<i64>,
) -> Result<ResumePage, String> {
    with_db(db, |conn| {
        options(
            conn,
            before,
            query.as_deref().unwrap_or_default(),
            selected_id,
        )
    })
}

fn version(conn: &mut Connection, id: i64) -> store::Result<store::documents::Document> {
    let tx = conn.transaction()?;
    let body = tx
        .query_row(
            "SELECT body FROM document_version WHERE id=?1 AND vacancy_id IS NULL AND kind='resume'",
            [id],
            |row| row.get(0),
        )
        .optional()?
        .ok_or("Общее резюме не найдено. / General résumé not found.")?;
    let sources = tx
        .prepare(
            "SELECT story_id, title FROM document_source WHERE document_id=?1 ORDER BY position",
        )?
        .query_map([id], |row| {
            Ok(store::documents::Source {
                id: row.get(0)?,
                title: row.get(1)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    tx.commit()?;
    Ok(store::documents::Document {
        id,
        body,
        sources,
        vacancy_id: None,
        kind: store::documents::Kind::Resume,
        sent_at: None,
    })
}

#[tauri::command]
pub(crate) fn resume_version(db: Db<'_>, id: i64) -> Result<store::documents::Document, String> {
    with_db(db, |conn| version(conn, id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_are_short_and_only_the_selected_general_resume_loads_its_sources() {
        let mut db = store::open(std::path::Path::new(":memory:")).unwrap();
        db.execute_batch(
            "INSERT INTO vacancy(id,title,company) VALUES(1,'Role','Company');
             INSERT INTO story(id,title,action,result) VALUES(1,'Demo','Built','Shipped');
             INSERT INTO document_version(id,vacancy_id,kind,body) VALUES
                (1,1,'resume','Custom résumé'), (2,1,'letter','Letter'),
                (3,NULL,'resume','  ' || char(10) || 'Engineer' || char(13,10) || 'Private body');
             INSERT INTO document_source(document_id,position,story_id,title) VALUES(3,0,1,'Demo');",
        ).unwrap();
        db.execute(
            "INSERT INTO document_version(id,kind,body) VALUES(4,'resume',?1)",
            ["Я".repeat(120)],
        )
        .unwrap();
        let choices = options(&db, None, "", None).unwrap().items;
        assert_eq!(choices.len(), 2);
        assert_eq!(choices[0].title.chars().count(), 90);
        assert_eq!(choices[1].title, "Engineer");
        assert!(
            !serde_json::to_string(&choices)
                .unwrap()
                .contains("Private body")
        );
        assert!(
            options(&db, None, "Private body", None)
                .unwrap()
                .items
                .is_empty()
        );
        let chosen = version(&mut db, choices[1].id).unwrap();
        assert!(chosen.body.ends_with("Private body"));
        assert_eq!(chosen.sources[0].id, 1);
        for id in [1, 2, 999] {
            assert!(version(&mut db, id).is_err());
        }
    }

    #[test]
    fn cursor_handles_new_versions_and_searches_by_number_or_cyrillic_label() {
        let db = store::open(std::path::Path::new(":memory:")).unwrap();
        db.execute_batch(
            "WITH RECURSIVE nums(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM nums WHERE i<80)
            INSERT INTO document_version(id,kind,body) SELECT i,'resume','Инженер '||i FROM nums",
        )
        .unwrap();
        let page = options(&db, None, "", Some(2)).unwrap();
        assert!(page.more);
        assert_eq!(page.selected.unwrap().id, 2);
        assert_eq!(page.items.len(), 19);
        let cursor = page.items.last().unwrap().id;
        assert_eq!(cursor, 62);
        db.execute(
            "INSERT INTO document_version(kind,body) VALUES ('resume','Новая версия')",
            [],
        )
        .unwrap();
        let mut cursor = cursor;
        for expected in [61, 41, 21, 1] {
            let page = options(&db, Some(cursor), "", Some(expected)).unwrap();
            assert!(page.selected.is_none());
            assert_eq!(page.items.len(), if expected == 1 { 1 } else { 20 });
            assert_eq!(page.items[0].id, expected);
            assert_eq!(page.more, expected != 1);
            cursor = page.items.last().unwrap().id;
        }
        for query in ["инЖЕНЕР   12", "#12"] {
            let result = options(&db, None, query, Some(888)).unwrap();
            assert_eq!(result.items.len(), 1);
            assert_eq!(result.items[0].id, 12);
            assert!(result.selected.is_none());
        }
        let last = options(&db, Some(21), "", Some(1)).unwrap();
        assert_eq!(last.items.len(), 20);
        assert!(!last.more && last.selected.is_none());
        for (before, more) in [(21, true), (20, false)] {
            let page = options(&db, Some(before), "", Some(80)).unwrap();
            assert_eq!(page.items.len(), 19);
            assert_eq!(page.selected.unwrap().id, 80);
            assert_eq!(page.more, more);
        }
    }
}
