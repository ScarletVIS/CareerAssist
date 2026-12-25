//! One rehearsal belongs to one vacancy, independent of the application tracker.
use super::{MAX_SAFE_ID, Result};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

const STALE: &str = "Репетиция изменилась или удалена. Откройте её заново. / Rehearsal changed or deleted. Reopen it.";
const INVALID: &str = "Некорректные данные репетиции. / Invalid rehearsal data.";

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Mode {
    Hr,
    Technical,
    Strict,
    Free,
    Debrief,
}

impl Mode {
    fn key(self) -> &'static str {
        match self {
            Self::Hr => "hr",
            Self::Technical => "technical",
            Self::Strict => "strict",
            Self::Free => "free",
            Self::Debrief => "debrief",
        }
    }

    fn parse(key: &str) -> Result<Self> {
        [
            Self::Hr,
            Self::Technical,
            Self::Strict,
            Self::Free,
            Self::Debrief,
        ]
        .into_iter()
        .find(|mode| mode.key() == key)
        .ok_or_else(|| INVALID.into())
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Card {
    pub(crate) topic: String,
    pub(crate) question: String,
    pub(crate) brief: String,
    pub(crate) full: String,
    #[serde(default)]
    pub(crate) follow_up: String,
    #[serde(default)]
    pub(crate) verify: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Reply {
    #[serde(default)]
    pub(crate) feedback: String,
    #[serde(default)]
    pub(crate) question: String,
    pub(crate) card: Option<Card>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Turn {
    pub(crate) text: String,
    pub(crate) reply: Reply,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) audio_seconds: Option<u32>,
    pub(crate) saved: bool,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Session {
    pub(crate) id: i64,
    pub(crate) mode: Mode,
    pub(crate) title: String,
    pub(crate) revision: String,
    pub(crate) updated_at: i64,
    pub(crate) turns: Vec<Turn>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Summary {
    pub(crate) id: i64,
    pub(crate) mode: Mode,
    pub(crate) title: String,
    pub(crate) updated_at: i64,
    pub(crate) count: usize,
}

fn valid(text: &str, limit: usize) -> bool {
    !text.trim().is_empty() && text.chars().count() <= limit
}

impl Turn {
    fn validate(&self, first: bool) -> Result<()> {
        let reply = &self.reply;
        let opening = first && self.text.is_empty() && self.audio_seconds.is_none();
        if (!opening && !valid(&self.text, 16_000))
            || (reply.feedback.trim().is_empty() && reply.question.trim().is_empty())
            || reply.feedback.chars().count() > 12_000
            || reply.question.chars().count() > 4_000
            || (self.saved && reply.card.is_none())
            || reply.card.as_ref().is_some_and(|card| {
                !valid(&card.topic, 160)
                    || !valid(&card.question, 4_000)
                    || !valid(&card.brief, 4_000)
                    || !valid(&card.full, 12_000)
                    || card.follow_up.chars().count() > 4_000
                    || card.verify.chars().count() > 4_000
            })
        {
            return Err(INVALID.into());
        }
        Ok(())
    }
}

pub(crate) fn list(conn: &Connection, id: i64) -> Result<Vec<Summary>> {
    let mut stmt = conn.prepare(
        "SELECT id,mode,title,updated_at,
                (SELECT count(*) FROM rehearsal_turn WHERE session_id=s.id)
         FROM rehearsal_session s WHERE vacancy_id=?1 ORDER BY updated_at DESC,id DESC",
    )?;
    let mut rows = stmt.query([id])?;
    let mut summaries = Vec::new();
    while let Some(row) = rows.next()? {
        summaries.push(Summary {
            id: row.get(0)?,
            mode: Mode::parse(row.get_ref(1)?.as_str()?)?,
            title: row.get(2)?,
            updated_at: row.get(3)?,
            count: row.get(4)?,
        });
    }
    Ok(summaries)
}

pub(crate) fn get(conn: &Connection, id: i64, session_id: i64) -> Result<Session> {
    let mut stmt = conn.prepare(
        "SELECT s.mode,s.title,s.revision,s.updated_at,t.body,t.reply,t.saved,a.seconds
         FROM rehearsal_session s JOIN rehearsal_turn t ON t.session_id=s.id
         LEFT JOIN rehearsal_audio a ON a.session_id=t.session_id AND a.position=t.position
         WHERE s.vacancy_id=?1 AND s.id=?2 ORDER BY t.position",
    )?;
    let mut rows = stmt.query([id, session_id])?;
    let mut row = rows.next()?.ok_or(STALE)?;
    let mut session = Session {
        id: session_id,
        mode: Mode::parse(row.get_ref(0)?.as_str()?)?,
        title: row.get(1)?,
        revision: row.get(2)?,
        updated_at: row.get(3)?,
        turns: Vec::new(),
    };
    loop {
        session.turns.push(Turn {
            text: row.get(4)?,
            reply: serde_json::from_str(row.get_ref(5)?.as_str()?)?,
            saved: row.get(6)?,
            audio_seconds: row.get(7)?,
        });
        match rows.next()? {
            Some(next) => row = next,
            None => break,
        }
    }
    Ok(session)
}

pub(crate) fn audio(conn: &Connection, id: i64, session_id: i64, index: usize) -> Result<Vec<u8>> {
    conn.query_row(
        "SELECT a.wav FROM rehearsal_audio a JOIN rehearsal_session s ON s.id=a.session_id
         WHERE s.vacancy_id=?1 AND s.id=?2 AND a.position=?3",
        params![id, session_id, index],
        |row| row.get(0),
    )
    .optional()?
    .ok_or_else(|| "Голосовое сообщение недоступно. / Voice message unavailable.".into())
}

fn insert(tx: &Transaction<'_>, session_id: i64, index: usize, turn: &Turn) -> Result<()> {
    tx.execute(
        "INSERT INTO rehearsal_turn(session_id,position,body,reply,saved) VALUES(?1,?2,?3,?4,?5)",
        params![
            session_id,
            index,
            turn.text,
            serde_json::to_string(&turn.reply)?,
            turn.saved
        ],
    )?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn append(
    conn: &mut Connection,
    id: i64,
    session_id: Option<i64>,
    revision: Option<&str>,
    mode: Mode,
    title: &str,
    turn: Turn,
    audio: Option<&[u8]>,
) -> Result<Session> {
    turn.validate(session_id.is_none())?;
    if turn.audio_seconds.is_some() != audio.is_some() {
        return Err(INVALID.into());
    }
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let (session_id, index) = match (session_id, revision) {
        (None, None) if valid(title, 100) => {
            let session_id = tx.query_row(
                "INSERT INTO rehearsal_session(vacancy_id,mode,title) VALUES(?1,?2,?3) RETURNING id",
                params![id, mode.key(), title],
                |row| row.get(0),
            )?;
            (session_id, 0)
        }
        (Some(session_id), Some(revision)) => {
            if tx.execute(
                "UPDATE rehearsal_session SET revision=lower(hex(randomblob(16))), updated_at=unixepoch()
                 WHERE vacancy_id=?1 AND id=?2 AND revision=?3 AND mode=?4",
                params![id, session_id, revision, mode.key()],
            )? != 1 {
                return Err(STALE.into());
            }
            let index = tx.query_row(
                "SELECT max(position)+1 FROM rehearsal_turn WHERE session_id=?1",
                [session_id],
                |row| row.get(0),
            )?;
            (session_id, index)
        }
        _ => return Err(INVALID.into()),
    };
    insert(&tx, session_id, index, &turn)?;
    if let (Some(wav), Some(seconds)) = (audio, turn.audio_seconds) {
        tx.execute(
            "INSERT INTO rehearsal_audio(session_id,position,seconds,wav) VALUES(?1,?2,?3,?4)",
            params![session_id, index, seconds, wav],
        )?;
    }
    let session = get(&tx, id, session_id)?;
    tx.commit()?;
    Ok(session)
}

pub(crate) fn bookmark(
    conn: &mut Connection,
    id: i64,
    session_id: i64,
    revision: &str,
    index: usize,
    saved: bool,
) -> Result<Session> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if tx.execute(
        "UPDATE rehearsal_session SET revision=lower(hex(randomblob(16)))
         WHERE vacancy_id=?1 AND id=?2 AND revision=?3",
        params![id, session_id, revision],
    )? != 1
    {
        return Err(STALE.into());
    }
    if tx.execute(
        "UPDATE rehearsal_turn SET saved=?3 WHERE session_id=?1 AND position=?2
         AND json_type(reply,'$.card')='object'",
        params![session_id, index, saved],
    )? != 1
    {
        return Err(INVALID.into());
    }
    let session = get(&tx, id, session_id)?;
    tx.commit()?;
    Ok(session)
}

pub(crate) fn delete(
    conn: &mut Connection,
    id: i64,
    session_id: i64,
    revision: &str,
) -> Result<()> {
    if conn.execute(
        "DELETE FROM rehearsal_session WHERE vacancy_id=?1 AND id=?2 AND revision=?3",
        params![id, session_id, revision],
    )? != 1
    {
        return Err(STALE.into());
    }
    Ok(())
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Snapshot {
    id: i64,
    vacancy_id: i64,
    mode: Mode,
    title: String,
    updated_at: i64,
    turns: Vec<Turn>,
}

pub(super) fn snapshot(tx: &Transaction<'_>) -> Result<Vec<Snapshot>> {
    let mut stmt = tx.prepare("SELECT id,vacancy_id FROM rehearsal_session ORDER BY id")?;
    let mut rows = stmt.query([])?;
    let mut sessions = Vec::new();
    while let Some(row) = rows.next()? {
        let id = row.get(0)?;
        let vacancy_id = row.get(1)?;
        let mut session = get(tx, vacancy_id, id)?;
        for turn in &mut session.turns {
            turn.audio_seconds = None;
        }
        sessions.push(Snapshot {
            id,
            vacancy_id,
            mode: session.mode,
            title: session.title,
            updated_at: session.updated_at,
            turns: session.turns,
        });
    }
    Ok(sessions)
}

pub(super) fn validate_snapshot(sessions: &[Snapshot], vacancies: &HashSet<i64>) -> Result<()> {
    let mut ids = HashSet::new();
    for session in sessions {
        if !vacancies.contains(&session.vacancy_id)
            || !(1..=MAX_SAFE_ID).contains(&session.id)
            || !ids.insert(session.id)
            || !(1..=8_640_000_000_000).contains(&session.updated_at)
            || !valid(&session.title, 100)
            || session.turns.is_empty()
        {
            return Err(INVALID.into());
        }
        for (index, turn) in session.turns.iter().enumerate() {
            if turn.audio_seconds.is_some() {
                return Err(INVALID.into());
            }
            turn.validate(index == 0)?;
        }
    }
    Ok(())
}

pub(super) fn restore(tx: &Transaction<'_>, sessions: &[Snapshot]) -> Result<()> {
    for session in sessions {
        tx.execute(
            "INSERT INTO rehearsal_session(id,vacancy_id,mode,title,updated_at)
             VALUES(?1,?2,?3,?4,?5)",
            params![
                session.id,
                session.vacancy_id,
                session.mode.key(),
                session.title,
                session.updated_at
            ],
        )?;
        for (index, turn) in session.turns.iter().enumerate() {
            insert(tx, session.id, index, turn)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
