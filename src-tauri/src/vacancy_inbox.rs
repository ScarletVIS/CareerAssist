use crate::{Db, store::vacancy_inbox as inbox, with_db};

#[tauri::command]
pub(crate) fn vacancy_inbox_list(
    db: Db<'_>,
    status: inbox::Status,
    offset: usize,
) -> Result<inbox::Inbox, String> {
    with_db(db, |conn| inbox::list(conn, status, offset))
}

#[tauri::command]
pub(crate) fn vacancy_inbox_favorite_ids(db: Db<'_>) -> Result<Vec<i64>, String> {
    with_db(db, |conn| inbox::favorite_ids(conn))
}

#[tauri::command]
pub(crate) fn vacancy_inbox_set_status(
    db: Db<'_>,
    id: Option<i64>,
    url: Option<String>,
    status: inbox::Status,
) -> Result<(), String> {
    with_db(db, |conn| {
        inbox::set_status(conn, id, url.as_deref(), status)
    })
}

#[tauri::command]
pub(crate) fn vacancy_inbox_paste_linkedin(
    db: Db<'_>,
    url: String,
    description: String,
) -> Result<crate::store::intake::Imported, String> {
    with_db(db, |conn| inbox::paste_linkedin(conn, &url, &description))
}
