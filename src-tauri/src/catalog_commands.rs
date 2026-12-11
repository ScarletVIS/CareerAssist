use crate::{Db, catalog, store, with_db};

#[tauri::command]
pub(crate) async fn catalog_list(
    site: String,
    token: String,
    page: u32,
) -> Result<catalog::CatalogPage, String> {
    catalog::list(&site, &token, page).await
}

#[tauri::command]
pub(crate) async fn catalog_detail(
    site: String,
    token: String,
    id: i64,
) -> Result<catalog::CatalogEntry, String> {
    catalog::detail(&site, &token, id).await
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
) -> Result<store::catalog::Imported, String> {
    with_db(db, |conn| {
        store::catalog::import(conn, &site, remote_id, item, &description, url.as_deref())
    })
}

#[tauri::command]
pub(crate) fn catalog_sources(db: Db<'_>, id: i64) -> Result<Vec<store::catalog::Source>, String> {
    with_db(db, |conn| store::catalog::sources(conn, id))
}
