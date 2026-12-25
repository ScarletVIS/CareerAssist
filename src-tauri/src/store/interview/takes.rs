use super::{Result, STALE, checked_current};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::Serialize;
use serde_json::Value;

const NOT_FOUND: &str = "Запись ответа не найдена. / Answer recording not found.";
const INVALID_TRANSCRIPT: &str = "Проверьте текст расшифровки. / Check the transcript.";

#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Take {
    pub recording_id: i64,
    index: usize,
    path: Vec<String>,
    transcript: String,
    seconds: u32,
    created_at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    delivery: Option<Value>,
}

pub(crate) fn list(conn: &Connection, id: i64) -> Result<Vec<Take>> {
    let mut statement = conn.prepare(
        "SELECT id,question_index,path,transcript,seconds,created_at,delivery
         FROM interview_take WHERE vacancy_id=?1 ORDER BY id DESC",
    )?;
    let mut rows = statement.query([id])?;
    let mut history = Vec::new();
    while let Some(row) = rows.next()? {
        history.push(Take {
            recording_id: row.get(0)?,
            index: row.get(1)?,
            path: serde_json::from_str(row.get_ref(2)?.as_str()?)?,
            transcript: row.get(3)?,
            seconds: row.get(4)?,
            created_at: row.get(5)?,
            delivery: row
                .get::<_, Option<String>>(6)?
                .as_deref()
                .map(serde_json::from_str)
                .transpose()?,
        });
    }
    Ok(history)
}

pub(super) fn exists(conn: &Connection, id: i64, index: usize) -> Result<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM interview_take WHERE vacancy_id=?1 AND question_index=?2)",
        params![id, index],
        |r| r.get(0),
    )?)
}

pub(crate) fn save(
    conn: &mut Connection,
    id: i64,
    revision: &str,
    index: usize,
    path: &[String],
    transcript: &str,
    wav: &[u8],
) -> Result<Take> {
    if transcript.trim().is_empty() || transcript.len() > 1_048_576 {
        return Err(INVALID_TRANSCRIPT.into());
    }
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let questions = checked_current(&tx, id, Some(revision))?;
    if !questions
        .get(index)
        .is_some_and(|q| q.has_prompt_path(path))
    {
        return Err(STALE.into());
    }
    let take = tx.query_row(
        "INSERT INTO interview_take(vacancy_id,question_index,path,transcript,wav)
         VALUES (?1,?2,?3,?4,?5) RETURNING id,seconds,created_at",
        params![id, index, serde_json::to_string(path)?, transcript, wav],
        |row| {
            Ok(Take {
                recording_id: row.get(0)?,
                index,
                path: path.to_owned(),
                transcript: transcript.to_owned(),
                seconds: row.get(1)?,
                created_at: row.get(2)?,
                delivery: None,
            })
        },
    )?;
    tx.commit()?;
    Ok(take)
}

pub(crate) fn audio(conn: &Connection, id: i64, recording_id: i64) -> Result<Vec<u8>> {
    conn.query_row(
        "SELECT wav FROM interview_take WHERE vacancy_id=?1 AND id=?2",
        [id, recording_id],
        |row| row.get(0),
    )
    .optional()?
    .ok_or_else(|| NOT_FOUND.into())
}

pub(crate) fn speech_input(
    conn: &Connection,
    id: i64,
    recording_id: i64,
) -> Result<(Vec<u8>, String)> {
    conn.query_row(
        "SELECT wav,transcript FROM interview_take WHERE vacancy_id=?1 AND id=?2",
        [id, recording_id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .optional()?
    .ok_or_else(|| NOT_FOUND.into())
}

pub(crate) fn save_delivery(
    conn: &Connection,
    id: i64,
    recording_id: i64,
    delivery: &Value,
) -> Result<()> {
    // Never re-create a recording deleted while the provider was answering.
    if conn.execute(
        "UPDATE interview_take SET delivery=?3 WHERE vacancy_id=?1 AND id=?2",
        params![id, recording_id, serde_json::to_string(delivery)?],
    )? == 0
    {
        return Err(NOT_FOUND.into());
    }
    Ok(())
}

pub(crate) fn delete(conn: &Connection, id: i64, recording_id: i64) -> Result<()> {
    if conn.execute(
        "DELETE FROM interview_take WHERE vacancy_id=?1 AND id=?2",
        [id, recording_id],
    )? == 0
    {
        return Err(NOT_FOUND.into());
    }
    Ok(())
}
