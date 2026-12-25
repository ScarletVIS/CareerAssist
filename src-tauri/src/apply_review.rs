//! A local edit replaces the preview ID. Sending still takes only the ID and a decision.
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Serialize;
use sha2::{Digest, Sha256};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Review {
    pub id: String,
    pub title: String,
    pub url: String,
    pub recipient: String,
    pub message: String,
    pub min_length: usize,
    pub max_length: usize,
    pub resume: String,
    pub contacts: String,
    pub description: String,
}

pub(crate) fn validate_message(
    message: &str,
    minimum: usize,
    maximum: usize,
) -> crate::store::Result<()> {
    if maximum == 0 {
        return Err("В форме нет поля для письма. / This form has no cover letter field.".into());
    }
    if message.trim().is_empty() || message.contains('\0') {
        return Err("Введите текст отклика. / Enter an application message.".into());
    }
    if !(minimum..=maximum).contains(&message.encode_utf16().count()) {
        return Err(format!(
            "Допустимая длина сообщения от {minimum} до {maximum} символов. / The message must be {minimum} to {maximum} characters long."
        ).into());
    }
    Ok(())
}

#[tauri::command]
pub(crate) fn apply_review_edit(
    db: crate::Db<'_>,
    telegram: bool,
    unified: Option<bool>,
    id: String,
    message: String,
) -> Result<String, String> {
    crate::with_db(db, |conn| {
        if unified.unwrap_or(false) {
            crate::store::unified_apply::edit_review(conn, &id, &message)
        } else if telegram {
            crate::store::telegram_apply::edit_review(conn, &id, &message)
        } else {
            crate::store::external_apply::edit_review(conn, &id, &message)
        }
    })
}

pub(crate) fn fingerprint(value: &impl Serialize) -> crate::store::Result<String> {
    Ok(STANDARD.encode(Sha256::digest(serde_json::to_vec(value)?)))
}

#[tauri::command]
pub(crate) fn apply_review_pending(
    db: crate::Db<'_>,
    telegram: bool,
    unified: Option<bool>,
) -> Result<bool, String> {
    crate::with_db(db, |conn| {
        let sql = if unified.unwrap_or(false) {
            "SELECT EXISTS(SELECT 1 FROM active_unified_apply WHERE status='review')"
        } else if telegram {
            "SELECT EXISTS(SELECT 1 FROM telegram_apply_job j JOIN telegram_channel c ON c.id=j.channel_id
             WHERE j.review_id IS NOT NULL AND c.enabled=1 AND c.stopped=0)"
        } else {
            "SELECT EXISTS(SELECT 1 FROM external_apply_job j JOIN vacancy_search s ON s.id=j.search_id
             WHERE j.review_id IS NOT NULL AND s.enabled=1 AND s.stopped=0)"
        };
        Ok(conn.query_row(sql, [], |row| row.get(0))?)
    })
}
