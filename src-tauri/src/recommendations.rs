use crate::{Db, store, with_db};
use rusqlite::{Connection, Transaction, params};
use serde::{Deserialize, Serialize};

const PAGE_SIZE: usize = 20;
const ALL: &str = "SELECT id FROM vacancy";
const FAVORITES: &str = "SELECT vacancy_id AS id FROM vacancy_inbox WHERE status='favorite'";
const MANUAL: &str = "SELECT id FROM temp.recommendation_selection JOIN vacancy USING(id)";

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "camelCase")]
pub(crate) enum Change {
    Toggle { id: i64, checked: bool },
    SelectResults,
    Clear,
}

#[derive(Serialize)]
struct Item {
    id: i64,
    title: String,
    company: String,
    checked: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Page {
    items: Vec<Item>,
    total: usize,
    filtered: usize,
    selected_count: usize,
    selected_filtered: usize,
    start: usize,
}

// Until the first edit, follow the favorites (or the entire collection).
// An empty temporary table is a deliberate empty selection. Neither a list of
// IDs nor a snapshot of every title has to cross the SQLite boundary.
pub(crate) fn selected(conn: &Connection) -> store::Result<&'static str> {
    Ok(scope(conn)?.1)
}

fn scope(conn: &Connection) -> rusqlite::Result<(bool, &'static str)> {
    let favorites = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM vacancy_inbox WHERE status='favorite')",
        [],
        |r| r.get(0),
    )?;
    let selection = if manual(conn)? {
        MANUAL
    } else if favorites {
        FAVORITES
    } else {
        ALL
    };
    Ok((favorites, selection))
}

fn manual(conn: &Connection) -> rusqlite::Result<bool> {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_temp_master WHERE type='table' AND name='recommendation_selection')",
        [],
        |r| r.get(0),
    )
}

pub(crate) fn reset(tx: &Transaction<'_>) -> store::Result<()> {
    tx.execute_batch("DROP TABLE IF EXISTS temp.recommendation_selection")?;
    Ok(())
}

const SEARCH: &str = "instr(replace(vacancy_key(v.title || ' ' || v.company),'ё','е'),
                             replace(vacancy_key(?1),'ё','е')) > 0";

fn change_selection(
    tx: &Transaction<'_>,
    initial: &str,
    query: &str,
    change: Change,
) -> store::Result<()> {
    if initial != MANUAL {
        tx.execute_batch("CREATE TEMP TABLE recommendation_selection(id INTEGER PRIMARY KEY)")?;
        let keep_previous = match change {
            Change::Clear => false,
            Change::SelectResults => !query.is_empty(),
            Change::Toggle { .. } => true,
        };
        if keep_previous {
            tx.execute(
                &format!("INSERT INTO temp.recommendation_selection {initial}"),
                [],
            )?;
        }
    }
    match change {
        Change::Toggle { id, checked: true } => {
            tx.execute(
                "INSERT OR IGNORE INTO temp.recommendation_selection SELECT id FROM vacancy WHERE id=?1",
                [id],
            )?;
        }
        Change::Toggle { id, checked: false } => {
            tx.execute(
                "DELETE FROM temp.recommendation_selection WHERE id=?1",
                [id],
            )?;
        }
        Change::SelectResults => {
            tx.execute(
                &format!(
                    "INSERT OR IGNORE INTO temp.recommendation_selection SELECT id FROM vacancy v
                          WHERE ?1='' OR {SEARCH}"
                ),
                [query],
            )?;
        }
        Change::Clear => {
            tx.execute("DELETE FROM temp.recommendation_selection", [])?;
        }
    }
    Ok(())
}

fn page(
    conn: &mut Connection,
    query: &str,
    start: usize,
    change: Option<Change>,
) -> store::Result<Page> {
    let query = query.trim();
    let tx = conn.transaction()?;
    let (favorites, mut selection) = scope(&tx)?;
    if let Some(change) = change {
        change_selection(&tx, selection, query, change)?;
        selection = MANUAL;
    }
    // Avoid a full sort and a duplicate set of IDs in the default view.
    let order = if favorites {
        "v.id IN (SELECT vacancy_id FROM vacancy_inbox WHERE status='favorite') DESC,v.id DESC"
    } else {
        "v.id DESC"
    };
    let checked = match selection {
        ALL => "1",
        FAVORITES => "v.id IN (SELECT vacancy_id FROM vacancy_inbox WHERE status='favorite')",
        _ => "v.id IN temp.recommendation_selection",
    };
    let total: usize = tx.query_row("SELECT count(*) FROM vacancy", [], |r| r.get(0))?;
    let selected_count = if selection == ALL {
        total
    } else {
        tx.query_row(&format!("SELECT count(*) FROM ({selection})"), [], |r| {
            r.get(0)
        })?
    };
    let (filtered, selected_filtered): (usize, usize) = if query.is_empty() {
        (total, selected_count)
    } else {
        tx.query_row(
            &format!(
                "SELECT count(*),count(*) FILTER (WHERE {checked})
                      FROM vacancy v WHERE {SEARCH}"
            ),
            [query],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?
    };
    let start = start.min(filtered.saturating_sub(1)) / PAGE_SIZE * PAGE_SIZE;
    let items = tx
        .prepare_cached(&format!(
            "SELECT v.id,v.title,v.company,{checked}
         FROM vacancy v
         WHERE ?1='' OR {SEARCH}
         ORDER BY {order} LIMIT ?2 OFFSET ?3"
        ))?
        .query_map(params![query, PAGE_SIZE, start], |row| {
            Ok(Item {
                id: row.get(0)?,
                title: row.get(1)?,
                company: row.get(2)?,
                checked: row.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    tx.commit()?;
    Ok(Page {
        items,
        total,
        filtered,
        selected_count,
        selected_filtered,
        start,
    })
}

#[tauri::command]
pub(crate) async fn recommendation_vacancies(
    db: Db<'_>,
    query: String,
    start: usize,
    change: Option<Change>,
) -> Result<Page, String> {
    with_db(db, |conn| page(conn, &query, start, change))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn collection() -> Connection {
        let db = store::open(Path::new(":memory:")).unwrap();
        db.execute_batch(
            "WITH RECURSIVE seq(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM seq WHERE n<87)
             INSERT INTO vacancy SELECT n, 'Developer '||n,
               CASE WHEN n%2=0 THEN 'Ёлка' ELSE 'Studio' END FROM seq;",
        )
        .unwrap();
        db
    }

    #[test]
    fn selection_follows_favorites_until_edited_and_has_independent_sql_pages() {
        let mut db = collection();
        let first = page(&mut db, "", 0, None).unwrap();
        assert_eq!(
            (first.total, first.selected_count, first.items.len()),
            (87, 87, 20)
        );
        assert_eq!(first.items[0].id, 87);
        assert!(first.items.iter().all(|row| row.checked));
        db.execute_batch("INSERT INTO vacancy_inbox VALUES(3,'hh','favorite'),(1,'hh','favorite')")
            .unwrap();
        let favorites = page(&mut db, "", 0, None).unwrap();
        assert_eq!(favorites.selected_count, 2);
        assert_eq!(
            favorites
                .items
                .iter()
                .take(3)
                .map(|item| item.id)
                .collect::<Vec<_>>(),
            [3, 1, 87]
        );
        assert!(!manual(&db).unwrap());

        let saved = page(&mut db, " еЛКА ", 20, Some(Change::SelectResults)).unwrap();
        assert_eq!(
            (
                saved.selected_count,
                saved.filtered,
                saved.selected_filtered
            ),
            (45, 43, 43)
        );
        assert_eq!((saved.items.len(), saved.items[0].id), (20, 46));
        let last = page(
            &mut db,
            "ёлка",
            100,
            Some(Change::Toggle {
                id: 4,
                checked: false,
            }),
        )
        .unwrap();
        assert_eq!(
            (
                last.start,
                last.items.len(),
                last.selected_count,
                last.selected_filtered
            ),
            (40, 3, 44, 42)
        );
        assert_eq!(
            last.items
                .iter()
                .map(|i| (i.id, i.checked))
                .collect::<Vec<_>>(),
            [(6, true), (4, false), (2, true)]
        );
        assert_eq!(page(&mut db, "%", 0, None).unwrap().filtered, 0);
        assert_eq!(
            page(&mut db, "DEVELOPER  7  studio", 0, None)
                .unwrap()
                .items[0]
                .id,
            7
        );
        assert_eq!(
            page(&mut db, "", 0, Some(Change::Clear))
                .unwrap()
                .selected_count,
            0
        );
        assert_eq!(page(&mut db, "", 0, None).unwrap().selected_count, 0);
        assert_eq!(
            page(&mut db, "", 0, Some(Change::SelectResults))
                .unwrap()
                .selected_count,
            87
        );
        assert_eq!(
            db.query_row(
                "SELECT count(*) FROM vacancy_inbox WHERE status='favorite'",
                [],
                |row| row.get::<_, usize>(0)
            )
            .unwrap(),
            2
        );
    }

    #[test]
    fn selection_never_leaks_into_backups_or_a_restored_collection() {
        let mut db = collection();
        db.execute_batch(
            "INSERT INTO skill VALUES(1,'Rust','rust');
             INSERT INTO vacancy_skill SELECT id,1 FROM vacancy;",
        )
        .unwrap();
        let snapshot = store::backup::export(&mut db).unwrap();
        page(
            &mut db,
            "",
            0,
            Some(Change::Toggle {
                id: 1,
                checked: false,
            }),
        )
        .unwrap();
        assert_eq!(page(&mut db, "", 0, None).unwrap().selected_count, 86);
        assert_eq!(store::backup::export(&mut db).unwrap(), snapshot);
        db.execute_batch("CREATE TEMP TRIGGER fail_restore BEFORE DELETE ON main.vacancy BEGIN SELECT raise(ABORT,'failed'); END;").unwrap();
        assert!(store::backup::restore(&mut db, &snapshot).is_err());
        assert_eq!(page(&mut db, "", 0, None).unwrap().selected_count, 86);
        db.execute_batch("DROP TRIGGER fail_restore").unwrap();
        store::backup::restore(&mut db, &snapshot).unwrap();
        assert!(!manual(&db).unwrap());
        assert_eq!(page(&mut db, "", 0, None).unwrap().selected_count, 87);
    }

    #[test]
    fn empty_selection_and_removed_jobs_never_add_invalid_ids_to_the_report() {
        let mut db = collection();
        page(&mut db, "", 0, Some(Change::Clear)).unwrap();
        for id in [4, 405] {
            page(&mut db, "", 0, Some(Change::Toggle { id, checked: true })).unwrap();
        }
        assert_eq!(page(&mut db, "", 0, None).unwrap().selected_count, 1);
        db.execute("DELETE FROM vacancy", []).unwrap();
        let empty = page(&mut db, "", 20, None).unwrap();
        assert_eq!((empty.total, empty.selected_count, empty.start), (0, 0, 0));
        assert!(empty.items.is_empty());
    }
}
