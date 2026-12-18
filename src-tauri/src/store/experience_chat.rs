use super::{Result, cv_import, experience_context};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};

const HISTORY_LIMIT: i64 = 20;
const TITLE_LIMIT: usize = 80;
const NOT_FOUND: &str = "Чат не найден в истории. / The chat is no longer in history.";
const STALE: &str =
    "Чат изменился. Откройте его снова из истории. / The chat changed. Reopen it from history.";
const COMPLETED: &str =
    "Карточки этого чата уже сохранены. / The records from this chat are already saved.";
const NO_DRAFT: &str = "В этом чате нет черновика. / There is no draft in this chat.";

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Clarification {
    pub(crate) question: String,
    pub(crate) answer: String,
    #[serde(
        rename = "fromExperience",
        default,
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub(crate) from_experience: bool,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Tab {
    Cases,
    Workplaces,
    Projects,
    Achievements,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
enum Role {
    User,
    Assistant,
    SavedExperience,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Message {
    role: Role,
    text: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct SavedRecords {
    tab: Tab,
    added: usize,
    existing: usize,
}

#[derive(Default, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
enum Mode {
    #[default]
    Experience,
    General,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Chat {
    #[serde(default)]
    mode: Mode,
    source: String,
    questions: Vec<String>,
    clarifications: Vec<Clarification>,
    draft: Option<cv_import::Draft>,
    messages: Vec<Message>,
    saved: Option<SavedRecords>,
}

#[derive(Serialize)]
pub(crate) struct Summary {
    id: i64,
    title: String,
}

#[derive(Serialize)]
pub(crate) struct Snapshot {
    chat: Chat,
    revision: i64,
}

#[derive(Serialize)]
pub(crate) struct SavedChat {
    id: i64,
    revision: i64,
    chats: Vec<Summary>,
}

#[derive(Serialize)]
pub(crate) struct AppliedChat {
    chat: Chat,
    revision: i64,
    chats: Vec<Summary>,
}

fn title(source: &str) -> String {
    let line = source.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = line.chars();
    let mut excerpt: String = chars.by_ref().take(TITLE_LIMIT).collect();
    if chars.next().is_some() {
        excerpt.push('…');
    }
    excerpt
}

pub(crate) fn list(conn: &Connection) -> Result<Vec<Summary>> {
    let mut stmt = conn.prepare("SELECT id,title FROM experience_chat ORDER BY position DESC")?;
    let rows = stmt.query_map([], |row| {
        Ok(Summary {
            id: row.get(0)?,
            title: row.get(1)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn get(conn: &Connection, id: i64) -> Result<Snapshot> {
    let (revision, state): (i64, String) = conn
        .query_row(
            "SELECT position,state FROM experience_chat WHERE id=?1",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?
        .ok_or(NOT_FOUND)?;
    Ok(Snapshot {
        chat: serde_json::from_str(&state)?,
        revision,
    })
}

fn active_chat(conn: &Connection, id: i64, revision: Option<i64>) -> Result<Chat> {
    let current = get(conn, id)?;
    if Some(current.revision) != revision {
        return Err(STALE.into());
    }
    if current.chat.saved.is_some() {
        return Err(COMPLETED.into());
    }
    Ok(current.chat)
}

pub(crate) fn recent_messages(
    conn: &Connection,
    id: Option<i64>,
    revision: Option<i64>,
) -> Result<Vec<Message>> {
    let Some(id) = id else {
        return if revision.is_none() {
            Ok(Vec::new())
        } else {
            Err(STALE.into())
        };
    };
    let mut chat = active_chat(conn, id, revision)?;
    if chat.mode != Mode::General {
        return Err(STALE.into());
    }
    let mut remaining = 96_000;
    let mut start = chat.messages.len();
    for pair in chat.messages.rchunks_exact(2).take(16) {
        let size = pair
            .iter()
            .map(|entry| entry.text.chars().count())
            .sum::<usize>();
        if size > remaining {
            break;
        }
        start -= 2;
        remaining -= size;
    }
    Ok(chat.messages.split_off(start))
}

pub(crate) fn matches(
    conn: &mut Connection,
    id: i64,
    revision: i64,
) -> Result<cv_import::ExperienceMatches> {
    let tx = conn.transaction()?;
    let chat = active_chat(&tx, id, Some(revision))?;
    let draft = chat.draft.ok_or(NO_DRAFT)?;
    let context = experience_context::lookup(&tx, &chat.source, &chat.clarifications)?;
    cv_import::experience_matches(&tx, &draft, &context)
}

pub(crate) fn resolve_saved_question(
    conn: &mut Connection,
    id: i64,
    revision: i64,
) -> Result<Option<AppliedChat>> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let current = get(&tx, id)?;
    if current.revision != revision {
        return Err(STALE.into());
    }
    let mut chat = current.chat;
    let Some(question) = chat.questions.first() else {
        return Ok(None);
    };
    if chat.saved.is_some()
        || !matches!(chat.messages.last(), Some(Message { role: Role::Assistant, text }) if text == question)
    {
        return Ok(None);
    }
    let context = experience_context::lookup(&tx, &chat.source, &chat.clarifications)?;
    let Some(title) = experience_context::job_title_answer(question, &context) else {
        return Ok(None);
    };
    if chat.clarifications.iter().any(|entry| {
        !entry.from_experience
            && entry.answer.trim() != title
            && experience_context::job_title_answer(&entry.question, &context).is_some()
    }) {
        return Ok(None);
    }

    let answered = chat
        .questions
        .iter()
        .take_while(|question| experience_context::job_title_answer(question, &context).is_some())
        .count();
    chat.clarifications.extend(
        chat.questions
            .drain(..answered)
            .map(|question| Clarification {
                question,
                answer: title.to_owned(),
                from_experience: true,
            }),
    );
    chat.messages.push(Message {
        role: Role::SavedExperience,
        text: title.to_owned(),
    });
    if let Some(next) = chat.questions.first() {
        chat.messages.push(Message {
            role: Role::Assistant,
            text: next.clone(),
        });
    }
    let (_, revision) = write(&tx, Some(id), &chat)?;
    let chats = list(&tx)?;
    tx.commit()?;
    Ok(Some(AppliedChat {
        chat,
        revision,
        chats,
    }))
}

fn write(tx: &Transaction<'_>, id: Option<i64>, chat: &Chat) -> Result<(i64, i64)> {
    // The immediate transaction makes this both a recency order and a revision token.
    let revision: i64 = tx.query_row(
        "SELECT COALESCE(MAX(position),0)+1 FROM experience_chat",
        [],
        |row| row.get(0),
    )?;
    let state = serde_json::to_string(chat)?;
    let title = title(&chat.source);
    let id = if let Some(id) = id {
        tx.execute(
            "UPDATE experience_chat SET position=?1,title=?2,state=?3 WHERE id=?4",
            params![revision, title, state, id],
        )?;
        id
    } else {
        tx.execute(
            "INSERT INTO experience_chat(position,title,state) VALUES(?1,?2,?3)",
            params![revision, title, state],
        )?;
        tx.execute(
            "DELETE FROM experience_chat WHERE id IN (
                SELECT id FROM experience_chat ORDER BY position DESC LIMIT -1 OFFSET ?1
             )",
            [HISTORY_LIMIT],
        )?;
        tx.last_insert_rowid()
    };
    Ok((id, revision))
}

pub(crate) fn save(
    conn: &mut Connection,
    id: Option<i64>,
    revision: Option<i64>,
    mut chat: Chat,
) -> Result<SavedChat> {
    let valid_general = || {
        let (pairs, remainder) = chat.messages.as_chunks::<2>();
        chat.draft.is_none()
            && chat.questions.is_empty()
            && chat.clarifications.is_empty()
            && remainder.is_empty()
            && pairs.iter().all(|[user, assistant]| {
                matches!(user.role, Role::User) && matches!(assistant.role, Role::Assistant)
            })
    };
    if chat.source.trim().is_empty()
        || !matches!(chat.messages.first(), Some(Message{role: Role::User, text}) if *text == chat.source)
        || chat.saved.is_some()
        || (chat.mode == Mode::General && !valid_general())
    {
        return Err("Некорректная история чата. / Invalid chat history.".into());
    }
    if let Some(draft) = &mut chat.draft {
        draft.clear_profile();
        draft.validate()?;
    }
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if let Some(id) = id {
        if active_chat(&tx, id, revision)?.mode != chat.mode {
            return Err(STALE.into());
        }
    } else if revision.is_some() {
        return Err(STALE.into());
    }
    let (id, revision) = write(&tx, id, &chat)?;
    let chats = list(&tx)?;
    tx.commit()?;
    Ok(SavedChat {
        id,
        revision,
        chats,
    })
}

pub(crate) fn apply(
    conn: &mut Connection,
    id: i64,
    revision: i64,
    mut draft: cv_import::Draft,
    tab: Tab,
    matches: Option<&cv_import::ExperienceMatches>,
) -> Result<AppliedChat> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let mut chat = active_chat(&tx, id, Some(revision))?;
    if chat.draft.is_none() {
        return Err(NO_DRAFT.into());
    }
    draft.clear_profile();
    let result = cv_import::apply_experience_in(&tx, draft, matches)?;
    chat.saved = Some(SavedRecords {
        tab,
        added: result.added,
        existing: result.existing,
    });
    let (_, revision) = write(&tx, Some(id), &chat)?;
    let chats = list(&tx)?;
    tx.commit()?;
    Ok(AppliedChat {
        chat,
        revision,
        chats,
    })
}

#[cfg(test)]
mod tests;
