use crate::{Db, store, with_db};
use rusqlite::Connection;
use serde::Serialize;

#[tauri::command]
pub(crate) fn save_intake(
    db: Db<'_>,
    item: store::intake::Draft,
    original: Option<store::intake::Draft>,
    analysis: Option<String>,
    conditions: Option<store::fit::Requirements>,
) -> Result<store::intake::Imported, String> {
    with_db(db, |conn| {
        store::intake::save_review(
            conn,
            &item,
            store::intake::Review {
                original: original.as_ref(),
                analysis: analysis.as_deref(),
                requirements: conditions.as_ref(),
            },
        )
    })
}

#[derive(Serialize)]
pub(crate) struct Original {
    pub description: String,
    pub url: Option<String>,
    site: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    analysis: Option<String>,
}

pub(crate) fn sources(conn: &Connection, id: i64) -> store::Result<Vec<Original>> {
    let mut rows = Vec::new();
    if let Some(source) = store::intake::source(conn, id)? {
        rows.push(Original {
            description: source.description,
            url: Some(source.url).filter(|url| !url.is_empty()),
            site: None,
            analysis: source.analysis,
        });
    }
    for source in store::catalog::sources(conn, id)? {
        rows.push(Original {
            description: source.description,
            url: source.url,
            site: Some(source.site),
            analysis: None,
        });
    }
    Ok(rows)
}

pub(crate) fn publication_source(conn: &Connection, id: i64) -> store::Result<Option<Original>> {
    let rows = sources(conn, id)?;
    Ok(rows
        .into_iter()
        .filter(|row| !row.description.trim().is_empty() || row.url.is_some())
        .min_by_key(|row| row.description.trim().is_empty()))
}

#[tauri::command]
pub(crate) fn vacancy_sources(db: Db<'_>, id: i64) -> Result<Vec<Original>, String> {
    with_db(db, |conn| sources(conn, id))
}

#[tauri::command]
pub(crate) fn vacancy_analysis(db: Db<'_>, id: i64) -> Result<Option<String>, String> {
    with_db(db, |conn| store::vacancy_analysis::get(conn, id))
}

#[tauri::command]
pub(crate) fn save_vacancy_analysis(
    db: Db<'_>,
    id: i64,
    analysis: String,
    suggestions: Option<store::vacancy_analysis::Suggestions>,
) -> Result<(), String> {
    with_db(db, |conn| {
        store::vacancy_analysis::save(conn, id, &analysis, suggestions)
    })
}
