use crate::catalog::{login::SITE, session};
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
    app: tauri::AppHandle,
    session_id: String,
    page: u32,
) -> Result<catalog::CatalogPage, String> {
    let mut result = session::read(&app, &session_id, |token| async move {
        catalog::list(SITE, &token, page).await
    })
    .await?;
    session::with_current(&app, &session_id, |conn| {
        let tx = conn.transaction()?;
        for entry in &mut result.items {
            mark_existing(&tx, SITE, entry)?;
        }
        tx.commit()?;
        Ok(result)
    })
}

#[tauri::command]
pub(crate) async fn catalog_detail(
    app: tauri::AppHandle,
    session_id: String,
    id: i64,
) -> Result<catalog::CatalogEntry, String> {
    let mut entry = session::read(&app, &session_id, |token| async move {
        catalog::detail(SITE, &token, id).await
    })
    .await?;
    session::with_current(&app, &session_id, |conn| {
        let tx = conn.transaction()?;
        mark_existing(&tx, SITE, &mut entry)?;
        tx.commit()?;
        Ok(entry)
    })
}

#[tauri::command]
pub(crate) async fn catalog_logout(
    app: tauri::AppHandle,
    session_id: String,
) -> Result<bool, String> {
    let token = session::Store::open(&app)?.remove(&session_id)?;
    let Some(token) = token else { return Ok(true) };
    let revoked = token.revoke().await.is_ok();
    if !revoked {
        crate::diagnostics::background(
            &app,
            "catalog",
            "catalog_logout",
            "Не удалось подтвердить выход на сайте jobAssist. / Could not confirm sign-out on jobAssist.",
        );
    }
    Ok(revoked)
}

#[tauri::command]
pub(crate) fn catalog_import(
    app: tauri::AppHandle,
    session_id: String,
    remote_id: i64,
    item: store::Job,
    description: String,
    url: Option<String>,
    published_at: Option<String>,
) -> Result<store::catalog::Imported, String> {
    session::with_current(&app, &session_id, |conn| {
        store::catalog::import_dated(
            conn,
            SITE,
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
