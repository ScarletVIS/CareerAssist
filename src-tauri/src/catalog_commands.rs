use crate::{Db, catalog, store, with_db};

fn mark_existing(
    conn: &rusqlite::Transaction,
    site: &str,
    entry: &mut catalog::CatalogEntry,
) -> store::Result<()> {
    entry.local_id = store::catalog::existing_id(
        conn,
        site,
        entry.id,
        &entry.title,
        &entry.company,
        &entry.description,
        entry.url.as_deref(),
    )?;
    if let Some(id) = entry.local_id {
        entry.linked = store::catalog::reserved(conn, site, id)?;
        if entry.linked && store::catalog::linked_id(conn, site, id)?.is_some() {
            store::publications::record(
                conn,
                id,
                entry.url.as_deref(),
                entry.published_at.as_deref(),
                Some((&catalog::normalized_site(site)?, entry.id)),
            )?;
        }
    }
    Ok(())
}

#[tauri::command]
pub(crate) async fn catalog_list(
    db: Db<'_>,
    site: String,
    token: String,
    page: u32,
) -> Result<catalog::CatalogPage, String> {
    let mut result = catalog::list(&site, &token, page).await?;
    with_db(db, |conn| {
        let tx = conn.transaction()?;
        for entry in &mut result.items {
            mark_existing(&tx, &site, entry)?;
        }
        tx.commit()?;
        Ok(result)
    })
}

#[tauri::command]
pub(crate) async fn catalog_detail(
    db: Db<'_>,
    site: String,
    token: String,
    id: i64,
) -> Result<catalog::CatalogEntry, String> {
    let mut entry = catalog::detail(&site, &token, id).await?;
    with_db(db, |conn| {
        let tx = conn.transaction()?;
        mark_existing(&tx, &site, &mut entry)?;
        tx.commit()?;
        Ok(entry)
    })
}

#[tauri::command]
pub(crate) async fn catalog_logout(site: String, token: String) -> Result<(), String> {
    catalog::logout(&site, &token).await
}

#[tauri::command]
pub(crate) async fn catalog_request_code(site: String, email: String) -> Result<(), String> {
    catalog::request_code(&site, &email).await
}

#[tauri::command]
pub(crate) async fn catalog_verify_code(
    site: String,
    email: String,
    code: String,
) -> Result<String, String> {
    catalog::verify_code(&site, &email, &code).await
}

#[tauri::command]
pub(crate) fn catalog_import(
    db: Db<'_>,
    site: String,
    remote_id: i64,
    item: store::Job,
    description: String,
    url: Option<String>,
    published_at: Option<String>,
) -> Result<store::catalog::Imported, String> {
    with_db(db, |conn| {
        store::catalog::import_dated(
            conn,
            &site,
            remote_id,
            item,
            &description,
            url.as_deref(),
            published_at.as_deref(),
        )
    })
}

#[tauri::command]
pub(crate) fn catalog_sources(db: Db<'_>, id: i64) -> Result<Vec<store::catalog::Source>, String> {
    with_db(db, |conn| store::catalog::sources(conn, id))
}
