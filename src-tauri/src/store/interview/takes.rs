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

pub(crate) fn counts(conn: &Connection, id: i64, questions: usize) -> Result<Vec<usize>> {
    let mut counts = vec![0; questions];
    let mut statement = conn.prepare(
        "SELECT question_index,count(*) FROM interview_take WHERE vacancy_id=?1 GROUP BY question_index",
    )?;
    let mut rows = statement.query([id])?;
    while let Some(row) = rows.next()? {
        if let Some(count) = counts.get_mut(row.get::<_, usize>(0)?) {
            *count = row.get(1)?;
        }
    }
    Ok(counts)
}

#[derive(Serialize)]
struct Choice {
    value: String,
    label: String,
}

#[derive(Serialize)]
pub(crate) struct Page {
    items: Vec<Choice>,
    before: Option<i64>,
    selected: Option<i64>,
    more: bool,
}

// An empty path includes earlier follow-ups even if their prompts were replaced.
// Number attempts within that scope before filtering so a search never renames them.
#[allow(clippy::too_many_arguments)]
pub(crate) fn options(
    conn: &Connection,
    id: i64,
    index: usize,
    path: &[String],
    lang: &str,
    query: &str,
    before: Option<i64>,
    selected: Option<i64>,
) -> Result<Page> {
    use crate::store::vacancy_cards::dropdown::PAGE_SIZE;
    let path = (!path.is_empty())
        .then(|| serde_json::to_string(path))
        .transpose()?;
    let query = query.trim();
    let first = before.is_none() && query.is_empty();
    // Pin a restored selection (or the latest main answer) inside the first
    // page. Subsequent pages skip that ID, even if it predates their cursor.
    let mut statement = conn.prepare_cached(
        "WITH history AS (
            SELECT id,created_at,json_extract(path,'$[#-1]') AS prompt,
                   row_number() OVER (ORDER BY id) AS number
            FROM interview_take WHERE vacancy_id=?1 AND question_index=?2
                AND (?3 IS NULL OR path=?3) AND id<?4
        ), choices AS (
            SELECT id, CASE WHEN prompt IS NULL THEN ?5 ELSE ?6 END || ' ' || number
                || ' · ' || strftime(?7,created_at,'unixepoch','localtime')
                || coalesce(' · ' || prompt,'') AS label FROM history
        )
        SELECT id,label,count(*) OVER () FROM choices
        WHERE (?8='' OR instr(vacancy_key(label),vacancy_key(?8))>0)
            AND (?9 OR id IS NOT ?10)
        ORDER BY CASE WHEN ?9 THEN id IS coalesce(
            (SELECT id FROM history WHERE id=?10),
            (SELECT max(id) FROM history WHERE prompt IS NULL)
        ) END DESC,id DESC LIMIT ?11",
    )?;
    let (recording, follow_up, date) = if lang == "en" {
        ("Recording", "Follow-up", "%Y-%m-%d, %H:%M")
    } else {
        ("Запись", "Уточнение", "%d.%m.%Y, %H:%M")
    };
    let mut rows = statement.query(params![
        id,
        index,
        path,
        before.unwrap_or(i64::MAX),
        recording,
        follow_up,
        date,
        query,
        first,
        selected.filter(|_| query.is_empty()),
        PAGE_SIZE
    ])?;
    let mut choices = Vec::new();
    let mut more = false;
    while let Some(row) = rows.next()? {
        choices.push((row.get::<_, i64>(0)?, row.get::<_, String>(1)?));
        more = row.get::<_, usize>(2)? > PAGE_SIZE;
    }
    let pinned = choices.first().filter(|_| first).map(|row| row.0);
    let cursor = choices.last().filter(|_| more).map(|row| row.0);
    // Keep newest-first order unless the selection predates the page.
    if pinned > cursor {
        choices.sort_unstable_by_key(|row| std::cmp::Reverse(row.0));
    }
    let items = choices
        .into_iter()
        .map(|(id, label)| Choice {
            value: id.to_string(),
            label,
        })
        .collect();
    Ok(Page {
        items,
        before: cursor,
        selected: pinned,
        more,
    })
}

pub(crate) fn get(conn: &Connection, id: i64, recording_id: i64) -> Result<Take> {
    let (index, path, transcript, seconds, created_at, delivery) = conn
        .query_row(
            "SELECT question_index,path,transcript,seconds,created_at,delivery
         FROM interview_take WHERE vacancy_id=?1 AND id=?2",
            [id, recording_id],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get::<_, String>(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get::<_, Option<String>>(5)?,
                ))
            },
        )
        .optional()?
        .ok_or(NOT_FOUND)?;
    Ok(Take {
        recording_id,
        index,
        path: serde_json::from_str(&path)?,
        transcript,
        seconds,
        created_at,
        delivery: delivery.as_deref().map(serde_json::from_str).transpose()?,
    })
}

#[cfg(test)]
pub(crate) fn list(conn: &Connection, id: i64) -> Result<Vec<Take>> {
    conn.prepare("SELECT id FROM interview_take WHERE vacancy_id=?1 ORDER BY id DESC")?
        .query_map([id], |row| row.get(0))?
        .map(|recording_id| get(conn, id, recording_id?))
        .collect()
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
