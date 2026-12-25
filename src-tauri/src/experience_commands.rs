use crate::{Db, store::experience, with_db};

#[tauri::command]
pub(crate) fn list_experience(
    db: Db<'_>,
    kind: Option<experience::Section>,
) -> Result<experience::Snapshot, String> {
    with_db(db, |conn| {
        let tx = conn.transaction()?;
        let snapshot = experience::section_snapshot(&tx, kind)?;
        tx.commit()?;
        Ok(snapshot)
    })
}

#[tauri::command]
pub(crate) fn save_experience(db: Db<'_>, item: experience::Entry) -> Result<i64, String> {
    with_db(db, |conn| experience::save(conn, item))
}

#[tauri::command]
pub(crate) fn delete_experience(db: Db<'_>, id: i64) -> Result<(), String> {
    with_db(db, |conn| experience::delete(conn, id))
}
