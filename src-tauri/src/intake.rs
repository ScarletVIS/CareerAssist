use crate::{Db, store, with_db};
use rusqlite::Connection;
use serde::Serialize;

#[tauri::command]
pub(crate) fn save_intake(
    db: Db<'_>,
    item: store::intake::Draft,
) -> Result<store::catalog::Imported, String> {
    with_db(db, |conn| store::intake::save(conn, &item))
}

#[derive(Serialize)]
pub(crate) struct Original {
    pub description: String,
    pub url: Option<String>,
    site: Option<String>,
}

pub(crate) fn sources(conn: &Connection, id: i64) -> store::Result<Vec<Original>> {
    let mut rows = Vec::new();
    if let Some(source) = store::intake::source(conn, id)? {
        rows.push(Original {
            description: source.description,
            url: Some(source.url).filter(|url| !url.is_empty()),
            site: None,
        });
    }
    for source in store::catalog::sources(conn, id)? {
        rows.push(Original {
            description: source.description,
            url: source.url,
            site: Some(source.site),
        });
    }
    Ok(rows)
}

#[tauri::command]
pub(crate) fn vacancy_sources(db: Db<'_>, id: i64) -> Result<Vec<Original>, String> {
    with_db(db, |conn| sources(conn, id))
}
