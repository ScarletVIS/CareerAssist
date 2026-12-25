use super::{MAX_SAFE_ID, Result, workspace};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub(crate) mod review;
pub(crate) mod screening;
pub(crate) mod takes;

const NO_VACANCY: &str = "Вакансия не найдена. / Vacancy not found.";
const INVALID: &str =
    "Проверьте вопросы и ответы к собеседованию. / Check the interview questions and answers.";
const STALE: &str = "Подготовка к собеседованию уже изменилась. Откройте её заново. / Interview preparation has changed. Reopen it.";
pub(crate) const STALE_VACANCY: &str = "Вакансия изменилась во время подбора. Откройте её заново. / The vacancy changed during question generation. Reopen it.";
const BLOCK_EXISTS: &str =
    "Вопросы этого раздела уже сохранены. / Questions for this section are already saved.";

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

#[derive(Serialize, PartialEq, Eq)]
pub(crate) struct VacancyFact {
    pub title: String,
    company: String,
    pub description: String,
    skills: Vec<String>,
}

pub(crate) fn excerpt(text: &str, max_chars: usize) -> String {
    let mut chars = text.trim().chars();
    let mut value: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        value.push('…');
    }
    value
}

pub(crate) fn vacancy_facts(conn: &Connection, id: i64) -> Result<VacancyFact> {
    let (title, company, edited_description): (String, String, String) = conn
        .query_row(
            "SELECT v.title, v.company, COALESCE(f.description,'') FROM vacancy v
             LEFT JOIN fit_vacancy f ON f.vacancy_id=v.id WHERE v.id=?1",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?
        .ok_or(NO_VACANCY)?;
    let description = if edited_description.trim().is_empty() {
        crate::intake::sources(conn, id)?
            .into_iter()
            .find(|source| !source.description.trim().is_empty())
            .map(|source| source.description)
            .unwrap_or_default()
    } else {
        edited_description
    };
    let skills = conn
        .prepare(
            "SELECT sk.name FROM vacancy_skill v JOIN skill sk ON sk.id=v.skill_id
             WHERE v.vacancy_id=?1 ORDER BY sk.normalized LIMIT 40",
        )?
        .query_map([id], |row| Ok(excerpt(&row.get::<_, String>(0)?, 80)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(VacancyFact {
        title: excerpt(&title, 200),
        company: excerpt(&company, 160),
        description: excerpt(&description, 8000),
        skills,
    })
}

#[derive(PartialEq, Eq)]
pub(crate) struct GenerationSource {
    identity: VacancyIdentity,
    pub vacancy: VacancyFact,
}

pub(crate) fn generation_source(conn: &Connection, id: i64) -> Result<GenerationSource> {
    Ok(GenerationSource {
        identity: vacancy_identity(conn, id)?,
        vacancy: vacancy_facts(conn, id)?,
    })
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Preparation {
    pub revision: String,
    pub questions: Vec<Question>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) enum QuestionKind {
    #[default]
    Experience,
    Technical,
}

impl QuestionKind {
    fn is_experience(&self) -> bool {
        *self == Self::Experience
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Question {
    #[serde(default, skip_serializing_if = "QuestionKind::is_experience")]
    pub kind: QuestionKind,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub topic: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reference_answer: String,
    pub question: String,
    pub case_ids: Vec<i64>,
    pub answer: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follow_up: Option<String>,
    #[serde(default)]
    pub clarifications: Vec<Clarification>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<review::Review>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub turns: Vec<review::Turn>,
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

pub(crate) fn question_key(text: &str) -> String {
    text.split(|ch: char| !ch.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

pub(crate) fn validate_questions(questions: &[Question]) -> Result<()> {
    let technical = questions
        .iter()
        .filter(|q| q.kind == QuestionKind::Technical)
        .count();
    if questions.is_empty() || technical > 8 || questions.len() - technical > 5 {
        return Err(INVALID.into());
    }
    for question in questions {
        let valid_kind = match question.kind {
            QuestionKind::Experience => {
                question.topic.is_empty() && question.reference_answer.is_empty()
            }
            QuestionKind::Technical => {
                valid_text(&question.topic, 80)
                    && valid_text(&question.reference_answer, 2000)
                    && question.case_ids.is_empty()
                    && question.follow_up.is_none()
                    && question.clarifications.is_empty()
            }
        };
        let mut cases = HashSet::new();
        if !valid_kind
            || !valid_text(&question.question, 400)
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
            || !review::valid_history(question)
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

pub(crate) fn validate_new_questions(existing: &[Question], generated: &[Question]) -> Result<()> {
    validate_questions(generated)?;
    let mut seen: HashSet<_> = existing.iter().map(|q| question_key(&q.question)).collect();
    for question in generated {
        let key = question_key(&question.question);
        if key.is_empty() || !seen.insert(key) {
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

fn checked_current(
    conn: &Connection,
    vacancy_id: i64,
    expected_revision: Option<&str>,
) -> Result<Vec<Question>> {
    let current = get(conn, vacancy_id)?;
    if current.as_ref().map(|prep| prep.revision.as_str()) != expected_revision {
        return Err(STALE.into());
    }
    Ok(current.map(|p| p.questions).unwrap_or_default())
}

pub(crate) fn generation_base(
    conn: &Connection,
    vacancy_id: i64,
    expected_revision: Option<&str>,
    kind: QuestionKind,
) -> Result<Vec<Question>> {
    let questions = checked_current(conn, vacancy_id, expected_revision)?;
    if questions.iter().any(|q| q.kind == kind) {
        return Err(BLOCK_EXISTS.into());
    }
    Ok(questions)
}

pub(crate) fn save(
    conn: &mut Connection,
    vacancy_id: i64,
    expected_revision: Option<&str>,
    mut questions: Vec<Question>,
) -> Result<Preparation> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let mut saved = checked_current(&tx, vacancy_id, expected_revision)?;
    // Existing takes use the global question index. Do not silently reassign
    // them to a different prompt if a caller reorders or replaces questions.
    for (index, previous) in saved.iter().enumerate() {
        if questions
            .get(index)
            .is_none_or(|q| q.kind != previous.kind || q.question != previous.question)
            && takes::exists(&tx, vacancy_id, index)?
        {
            return Err(STALE.into());
        }
    }
    // Only a completed review can attach feedback. A quote may survive an edit
    // even though its explanation or the list of omissions is no longer valid.
    for (index, question) in questions.iter_mut().enumerate() {
        question.retain_feedback(saved.get_mut(index));
    }
    commit(tx, vacancy_id, questions)
}

pub(crate) fn append_generated(
    conn: &mut Connection,
    source: &GenerationSource,
    expected_revision: Option<&str>,
    generated: Vec<Question>,
) -> Result<Preparation> {
    let vacancy_id = source.identity.vacancy_id;
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if generation_source(&tx, vacancy_id)? != *source {
        return Err(STALE_VACANCY.into());
    }
    let kind = generated.first().ok_or(INVALID)?.kind;
    if generated.iter().any(|q| q.kind != kind) {
        return Err(INVALID.into());
    }
    let mut questions = generation_base(&tx, vacancy_id, expected_revision, kind)?;
    validate_new_questions(&questions, &generated)?;
    questions.extend(generated);
    commit(tx, vacancy_id, questions)
}

fn commit(tx: Transaction<'_>, vacancy_id: i64, questions: Vec<Question>) -> Result<Preparation> {
    validate_questions(&questions)?;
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
