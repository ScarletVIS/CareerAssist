//! Selectors need only a short label. Fetch the editor's body and source links on demand.
use crate::{Db, store, with_db};
use rusqlite::{Connection, OptionalExtension};
use serde::Serialize;

#[derive(Serialize)]
pub(crate) struct ResumeOption {
    id: i64,
    title: String,
}

const PAGE_SIZE: usize = 40;
const LABELS: &str = "SELECT id, substr(ltrim(body, char(32, 9, 10, 13)), 1, 90)
    FROM document_version WHERE vacancy_id IS NULL AND kind='resume'";

#[derive(Serialize)]
pub(crate) struct ResumePage {
    items: Vec<ResumeOption>,
    more: bool,
    selected: Option<ResumeOption>,
}

fn label(row: &rusqlite::Row<'_>) -> rusqlite::Result<ResumeOption> {
    let preview: String = row.get(1)?;
    Ok(ResumeOption {
        id: row.get(0)?,
        title: preview.trim().lines().next().unwrap_or_default().to_owned(),
    })
}

fn options(
    conn: &Connection,
    before: Option<i64>,
    query: &str,
    selected_id: Option<i64>,
) -> store::Result<ResumePage> {
    let selected = if let Some(id) = selected_id {
        conn.query_row(&format!("{LABELS} AND id=?1"), [id], label)
            .optional()?
    } else {
        None
    };
    let mut statement = conn.prepare_cached(&format!("{LABELS} AND id<?1 ORDER BY id DESC"))?;
    let mut rows = statement.query_map([before.unwrap_or(i64::MAX)], label)?;
    let query = query
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    let mut items = Vec::new();
    // Stream until the first extra match. SQLite lower() only folds ASCII.
    for row in &mut rows {
        let item = row?;
        if !query.is_empty() {
            let title = item.title.split_whitespace().collect::<Vec<_>>().join(" ");
            if !format!("#{} · {}", item.id, title)
                .to_lowercase()
                .contains(&query)
            {
                continue;
            }
        }
        if items.len() == PAGE_SIZE {
            return Ok(ResumePage {
                items,
                more: true,
                selected,
            });
        }
        items.push(item);
    }
    Ok(ResumePage {
        items,
        more: false,
        selected,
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
        assert_eq!(page.items.len(), 40);
        let cursor = page.items.last().unwrap().id;
        assert_eq!(cursor, 41);
        db.execute(
            "INSERT INTO document_version(kind,body) VALUES ('resume','Новая версия')",
            [],
        )
        .unwrap();
        let last = options(&db, Some(cursor), "", None).unwrap();
        assert_eq!(last.items.len(), 40);
        assert_eq!(last.items[0].id, 40);
        assert!(!last.more);
        for query in ["инЖЕНЕР   12", "#12"] {
            let result = options(&db, None, query, Some(888)).unwrap();
            assert_eq!(result.items.len(), 1);
            assert_eq!(result.items[0].id, 12);
            assert!(result.selected.is_none());
        }
    }
}
