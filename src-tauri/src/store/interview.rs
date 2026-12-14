use super::{MAX_SAFE_ID, Result, workspace};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub(crate) mod screening;

const NO_VACANCY: &str = "Вакансия не найдена. / Vacancy not found.";
const INVALID: &str =
    "Проверьте вопросы и ответы к собеседованию. / Check the interview questions and answers.";
const STALE: &str = "Подготовка к собеседованию уже изменилась. Откройте её заново. / Interview preparation has changed. Reopen it.";

#[derive(PartialEq, Eq)]
pub(crate) struct VacancyIdentity {
    vacancy_id: i64,
    title: String,
    company: String,
    restore_revision: String,
}

pub(crate) fn vacancy_identity(conn: &Connection, vacancy_id: i64) -> Result<VacancyIdentity> {
    conn.query_row(
        "SELECT v.title, v.company, s.revision FROM vacancy v CROSS JOIN collection_restore_state s
             WHERE v.id=?1 AND s.singleton=1",
        [vacancy_id],
        |row| {
            Ok(VacancyIdentity {
                vacancy_id,
                title: row.get(0)?,
                company: row.get(1)?,
                restore_revision: row.get(2)?,
            })
        },
    )
    .optional()?
    .ok_or_else(|| NO_VACANCY.into())
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Preparation {
    pub revision: String,
    pub questions: Vec<Question>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Question {
    pub question: String,
    pub case_ids: Vec<i64>,
    pub answer: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follow_up: Option<String>,
    #[serde(default)]
    pub clarifications: Vec<Clarification>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Clarification {
    pub question: String,
    pub answer: String,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Snapshot {
    vacancy_id: i64,
    questions: Vec<Question>,
}

fn valid_text(text: &str, max_chars: usize) -> bool {
    !text.trim().is_empty() && text.chars().count() <= max_chars
}

pub(crate) fn validate_questions(questions: &[Question]) -> Result<()> {
    if !(1..=5).contains(&questions.len()) {
        return Err(INVALID.into());
    }
    for question in questions {
        let mut cases = HashSet::new();
        if !valid_text(&question.question, 400)
            || question.case_ids.len() > 3
            || question
                .case_ids
                .iter()
                .any(|id| !(1..=MAX_SAFE_ID).contains(id) || !cases.insert(*id))
            || question.answer.chars().count() > 6000
            || question
                .follow_up
                .as_deref()
                .is_some_and(|text| !valid_text(text, 400))
            || question.clarifications.len() > 10
            || question
                .clarifications
                .iter()
                .any(|turn| !valid_text(&turn.question, 400) || !valid_text(&turn.answer, 2000))
        {
            return Err(INVALID.into());
        }
    }
    Ok(())
}

pub(crate) fn get(conn: &Connection, vacancy_id: i64) -> Result<Option<Preparation>> {
    let stored = conn
        .query_row(
            "SELECT i.revision, i.questions FROM vacancy v LEFT JOIN interview_preparation i
             ON i.vacancy_id=v.id WHERE v.id=?1",
            [vacancy_id],
            |row| {
                row.get::<_, Option<String>>(0)?
                    .map(|revision| Ok((revision, row.get::<_, String>(1)?)))
                    .transpose()
            },
        )
        .optional()?
        .ok_or(NO_VACANCY)?;
    let Some((revision, questions)) = stored else {
        return Ok(None);
    };
    Ok(Some(Preparation {
        revision,
        questions: serde_json::from_str(&questions)?,
    }))
}

fn write(tx: &Transaction, vacancy_id: i64, questions: &[Question]) -> Result<String> {
    Ok(tx.query_row(
        "INSERT INTO interview_preparation(vacancy_id,questions) VALUES (?1,?2)
         ON CONFLICT(vacancy_id) DO UPDATE SET revision=excluded.revision, questions=excluded.questions
         RETURNING revision",
        params![vacancy_id, serde_json::to_string(questions)?],
        |row| row.get(0),
    )?)
}

pub(crate) fn save(
    conn: &mut Connection,
    vacancy_id: i64,
    expected_revision: Option<&str>,
    questions: Vec<Question>,
) -> Result<Preparation> {
    validate_questions(&questions)?;
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let current = get(&tx, vacancy_id)?;
    if current.as_ref().map(|prep| prep.revision.as_str()) != expected_revision {
        return Err(STALE.into());
    }
    ensure_application(&tx, vacancy_id)?;
    let revision = write(&tx, vacancy_id, &questions)?;
    tx.commit()?;
    Ok(Preparation {
        revision,
        questions,
    })
}

pub(super) fn ensure_application(tx: &Transaction, vacancy_id: i64) -> Result<()> {
    let has_application: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM application WHERE vacancy_id=?1)",
        [vacancy_id],
        |row| row.get(0),
    )?;
    if !has_application {
        workspace::record_application(
            tx,
            &workspace::Application {
                vacancy_id,
                status: workspace::Status::Planned,
                next_action: String::new(),
            },
        )?;
    }
    Ok(())
}

pub(super) fn snapshot(tx: &Transaction) -> Result<Vec<Snapshot>> {
    let mut stmt =
        tx.prepare("SELECT vacancy_id,questions FROM interview_preparation ORDER BY vacancy_id")?;
    let mut rows = stmt.query([])?;
    let mut items = Vec::new();
    while let Some(row) = rows.next()? {
        items.push(Snapshot {
            vacancy_id: row.get(0)?,
            questions: serde_json::from_str(&row.get::<_, String>(1)?)?,
        });
    }
    Ok(items)
}

pub(super) fn validate_snapshot(entries: &[Snapshot], tracked: &HashSet<i64>) -> Result<()> {
    let mut seen = HashSet::new();
    for entry in entries {
        if !tracked.contains(&entry.vacancy_id) || !seen.insert(entry.vacancy_id) {
            return Err("Подготовка к собеседованию связана с неизвестным откликом или продублирована. / Interview preparation has an unknown or duplicate application.".into());
        }
        validate_questions(&entry.questions)?;
    }
    Ok(())
}

pub(super) fn restore(tx: &Transaction, entries: &[Snapshot]) -> Result<()> {
    for entry in entries {
        write(tx, entry.vacancy_id, &entry.questions)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
