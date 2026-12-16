use crate::{Db, store::vacancy_inbox as inbox, with_db};

#[tauri::command]
pub(crate) fn vacancy_inbox_favorite_ids(db: Db<'_>) -> Result<Vec<i64>, String> {
    with_db(db, |conn| inbox::favorite_ids(conn))
}
