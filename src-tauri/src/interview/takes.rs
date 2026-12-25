use super::recording::voice;
use crate::{
    Db,
    store::interview::takes::{self, Take},
    with_db,
};
use base64::{Engine, engine::general_purpose::STANDARD};

#[tauri::command]
pub(crate) async fn interview_take_save(
    db: Db<'_>,
    id: i64,
    revision: String,
    index: usize,
    path: Vec<String>,
    transcript: String,
    audio: String,
) -> Result<Take, String> {
    let wav = voice::decode_audio(&audio)?;
    with_db(db, |conn| {
        takes::save(conn, id, &revision, index, &path, &transcript, &wav)
    })
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub(crate) async fn interview_take_options(
    db: Db<'_>,
    id: i64,
    index: usize,
    path: Vec<String>,
    lang: String,
    query: String,
    before: Option<i64>,
    selected: Option<i64>,
) -> Result<takes::Page, String> {
    with_db(db, |conn| {
        takes::options(conn, id, index, &path, &lang, &query, before, selected)
    })
}

#[tauri::command]
pub(crate) async fn interview_take_get(
    db: Db<'_>,
    id: i64,
    recording_id: i64,
) -> Result<Take, String> {
    with_db(db, |conn| takes::get(conn, id, recording_id))
}

#[tauri::command]
pub(crate) async fn interview_take_audio(
    db: Db<'_>,
    id: i64,
    recording_id: i64,
) -> Result<String, String> {
    let wav = with_db(db, |conn| takes::audio(conn, id, recording_id))?;
    Ok(STANDARD.encode(wav))
}

#[tauri::command]
pub(crate) async fn interview_take_delete(
    db: Db<'_>,
    id: i64,
    recording_id: i64,
) -> Result<(), String> {
    with_db(db, |conn| takes::delete(conn, id, recording_id))
}
