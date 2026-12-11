//! A chat turn is stored as one question/answer pair, only after a successful reply.
use super::Result;
use rusqlite::{Connection, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Serialize)]
pub(crate) struct History {
    pub revision: String,
    pub messages: Vec<Message>,
}

#[derive(Serialize)]
pub(crate) struct Message {
    pub role: &'static str,
    pub text: String,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Turn {
    vacancy_id: i64,
    question: String,
    answer: String,
}

fn require_chat(tx: &Transaction<'_>, id: i64) -> Result<()> {
    tx.execute(
        "INSERT INTO vacancy_chat(vacancy_id) VALUES(?1) ON CONFLICT(vacancy_id) DO NOTHING",
        [id],
    )?;
    Ok(())
}

fn read(tx: &Transaction<'_>, id: i64) -> Result<History> {
    let revision = tx.query_row(
        "SELECT revision FROM vacancy_chat WHERE vacancy_id=?1",
        [id],
        |r| r.get(0),
    )?;
    let mut stmt =
        tx.prepare("SELECT question,answer FROM chat_turn WHERE vacancy_id=?1 ORDER BY position")?;
    let mut rows = stmt.query([id])?;
    let mut messages = Vec::new();
    while let Some(row) = rows.next()? {
        messages.push(Message {
            role: "user",
            text: row.get(0)?,
        });
        messages.push(Message {
            role: "assistant",
            text: row.get(1)?,
        });
    }
    Ok(History { revision, messages })
}

pub(crate) fn history(conn: &mut Connection, id: i64) -> Result<History> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    require_chat(&tx, id)?;
    let history = read(&tx, id)?;
    tx.commit()?;
    Ok(history)
}

pub(crate) fn clear(conn: &mut Connection, id: i64) -> Result<History> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    require_chat(&tx, id)?;
    tx.execute("DELETE FROM chat_turn WHERE vacancy_id=?1", [id])?;
    tx.execute(
        "UPDATE vacancy_chat SET revision=lower(hex(randomblob(16))) WHERE vacancy_id=?1",
        [id],
    )?;
    let result = read(&tx, id)?;
    tx.commit()?;
    Ok(result)
}

fn insert(tx: &Transaction<'_>, id: i64, question: &str, answer: &str) -> Result<()> {
    tx.execute(
        "INSERT INTO chat_turn(vacancy_id,position,question,answer)
         SELECT ?1,COALESCE(MAX(position)+1,0),?2,?3 FROM chat_turn WHERE vacancy_id=?1",
        params![id, question, answer],
    )?;
    Ok(())
}

fn validate_turn(question: &str, answer: &str) -> Result<()> {
    if question.trim().is_empty()
        || question.chars().count() > 32_000
        || answer.trim().is_empty()
        || answer.chars().count() > 64_000
    {
        return Err(
            "Пустое или слишком длинное сообщение чата. / Empty or oversized chat message.".into(),
        );
    }
    Ok(())
}

pub(crate) fn append_turn(
    conn: &mut Connection,
    id: i64,
    expected_revision: &str,
    question: &str,
    answer: &str,
) -> Result<History> {
    validate_turn(question, answer)?;
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if tx.execute("UPDATE vacancy_chat SET revision=lower(hex(randomblob(16))) WHERE vacancy_id=?1 AND revision=?2", params![id,expected_revision])? != 1 {
        return Err("История чата изменилась. Откройте чат повторно. / Chat changed. Reopen the conversation.".into());
    }
    insert(&tx, id, question, answer)?;
    let result = read(&tx, id)?;
    tx.commit()?;
    Ok(result)
}

pub(super) fn snapshot(tx: &Transaction<'_>) -> Result<Vec<Turn>> {
    let mut stmt = tx
        .prepare("SELECT vacancy_id,question,answer FROM chat_turn ORDER BY vacancy_id,position")?;
    let rows = stmt.query_map([], |r| {
        Ok(Turn {
            vacancy_id: r.get(0)?,
            question: r.get(1)?,
            answer: r.get(2)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub(super) fn validate(turns: &[Turn], vacancies: &HashSet<i64>) -> Result<()> {
    for turn in turns {
        if !vacancies.contains(&turn.vacancy_id) {
            return Err("Чат ссылается на неизвестную вакансию. / Unknown chat vacancy.".into());
        }
        validate_turn(&turn.question, &turn.answer)?;
    }
    Ok(())
}

pub(super) fn restore(tx: &Transaction<'_>, turns: &[Turn]) -> Result<()> {
    for turn in turns {
        require_chat(tx, turn.vacancy_id)?;
        insert(tx, turn.vacancy_id, &turn.question, &turn.answer)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
