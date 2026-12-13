use crate::store::{
    cv_import::{Draft, ExperienceMatches},
    experience_chat as chats,
};
use crate::{Db, with_db};

#[tauri::command]
pub(crate) fn experience_chat_list(db: Db<'_>) -> Result<Vec<chats::Summary>, String> {
    with_db(db, |conn| chats::list(conn))
}

#[tauri::command]
pub(crate) fn experience_chat_get(db: Db<'_>, id: i64) -> Result<chats::Snapshot, String> {
    with_db(db, |conn| chats::get(conn, id))
}

#[tauri::command]
pub(crate) fn experience_chat_resolve_saved_question(
    db: Db<'_>,
    id: i64,
    revision: i64,
) -> Result<Option<chats::AppliedChat>, String> {
    with_db(db, |conn| chats::resolve_saved_question(conn, id, revision))
}

#[tauri::command]
pub(crate) fn experience_chat_matches(
    db: Db<'_>,
    id: i64,
    revision: i64,
) -> Result<ExperienceMatches, String> {
    with_db(db, |conn| chats::matches(conn, id, revision))
}

#[tauri::command]
pub(crate) fn experience_chat_save(
    db: Db<'_>,
    id: Option<i64>,
    revision: Option<i64>,
    chat: chats::Chat,
) -> Result<chats::SavedChat, String> {
    with_db(db, |conn| chats::save(conn, id, revision, chat))
}

#[tauri::command]
pub(crate) fn experience_chat_apply(
    db: Db<'_>,
    id: i64,
    revision: i64,
    draft: Draft,
    tab: chats::Tab,
    matches: Option<ExperienceMatches>,
) -> Result<chats::AppliedChat, String> {
    with_db(db, |conn| {
        chats::apply(conn, id, revision, draft, tab, matches.as_ref())
    })
}
