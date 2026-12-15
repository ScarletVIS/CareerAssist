use super::{MAX_SAFE_ID, Result, workspace};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Kind {
    Resume,
    Letter,
}

impl Kind {
    fn value(self) -> &'static str {
        match self {
            Self::Resume => "resume",
            Self::Letter => "letter",
        }
    }

    fn parse(value: &str) -> Result<Self> {
        match value {
            "resume" => Ok(Self::Resume),
            "letter" => Ok(Self::Letter),
            _ => Err("Неизвестный тип документа.".into()),
        }
    }
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Source {
    pub id: i64,
    pub title: String,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Document {
    pub id: i64,
    pub vacancy_id: Option<i64>,
    pub kind: Kind,
    pub body: String,
    pub sources: Vec<Source>,
    pub sent_at: Option<i64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SentVersion {
    pub id: i64,
    pub vacancy_id: i64,
    pub kind: Kind,
    pub sent_at: i64,
}

fn mark_applied(tx: &Transaction<'_>, vacancy_id: i64) -> Result<()> {
    let app: Option<(String, String)> = tx
        .query_row(
            "SELECT status,next_action FROM application WHERE vacancy_id=?",
            [vacancy_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    if app.as_ref().is_none_or(|(status, _)| status == "planned") {
        workspace::record_application(
            tx,
            &workspace::Application {
                vacancy_id,
                status: workspace::Status::Applied,
                next_action: app.map(|(_, action)| action).unwrap_or_default(),
            },
        )?;
    }
    Ok(())
}

fn sources_for(tx: &Transaction<'_>, case_ids: &[i64]) -> Result<Vec<Source>> {
    let mut sources = Vec::new();
    for &id in case_ids {
        let title = tx
            .query_row("SELECT title FROM story WHERE id=?1", [id], |r| r.get(0))
            .optional()?
            .ok_or("Выбранный кейс отсутствует.")?;
        sources.push(Source { id, title });
    }
    Ok(sources)
}

/// Manual browser handoff saves the exact pair the applicant reviewed.
pub(super) fn record_prepared(
    tx: &Transaction<'_>,
    vacancy_id: i64,
    resume: &str,
    letter: &str,
    cases: &[i64],
    letter_cases: &[i64],
) -> Result<()> {
    mark_applied(tx, vacancy_id)?;
    let now = tx.query_row("SELECT unixepoch()", [], |row| row.get(0))?;
    for (kind, body, ids) in [
        (Kind::Resume, resume, cases),
        (Kind::Letter, letter, letter_cases),
    ] {
        insert(
            tx,
            &Document {
                id: 0,
                vacancy_id: Some(vacancy_id),
                kind,
                body: body.to_owned(),
                sources: sources_for(tx, ids)?,
                sent_at: Some(now),
            },
            None,
        )?;
    }
    Ok(())
}

/// Capture exactly the résumé body delivered and advance only a planned application.
pub(super) fn record_sent_resume(
    tx: &Transaction<'_>,
    vacancy_id: i64,
    general_id: i64,
    body: &str,
) -> Result<()> {
    mark_applied(tx, vacancy_id)?;
    let document_id: i64 = tx.query_row(
        "INSERT INTO document_version(vacancy_id,kind,body,sent_at)
            VALUES(?1,'resume',?2,unixepoch()) RETURNING id",
        params![vacancy_id, body],
        |r| r.get(0),
    )?;
    tx.execute(
        "INSERT INTO document_source(document_id,position,story_id,title)
        SELECT ?1,position,story_id,title FROM document_source WHERE document_id=?2",
        params![document_id, general_id],
    )?;
    Ok(())
}

pub(crate) fn sent_versions(conn: &Connection) -> Result<Vec<SentVersion>> {
    let mut stmt = conn.prepare(
        "SELECT id,vacancy_id,kind,sent_at FROM document_version WHERE sent_at IS NOT NULL ORDER BY id",
    )?;
    let mut rows = stmt.query([])?;
    let mut sent = Vec::new();
    while let Some(row) = rows.next()? {
        sent.push(SentVersion {
            id: row.get(0)?,
            vacancy_id: row.get(1)?,
            kind: Kind::parse(&row.get::<_, String>(2)?)?,
            sent_at: row.get(3)?,
        });
    }
    Ok(sent)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Draft {
    pub vacancy_id: Option<i64>,
    pub kind: Kind,
    pub body: String,
    pub case_ids: Vec<i64>,
}

fn read(conn: &Connection, vacancy_id: Option<i64>, all: bool) -> Result<Vec<Document>> {
    let mut stmt = conn.prepare(
        "SELECT d.id, d.vacancy_id, d.kind, d.body, d.sent_at, s.story_id, s.title
         FROM document_version d LEFT JOIN document_source s ON s.document_id=d.id
         WHERE ?2 OR d.vacancy_id IS ?1 ORDER BY d.id DESC, s.position",
    )?;
    let mut rows = stmt.query(params![vacancy_id, all])?;
    let mut docs: Vec<Document> = vec![];
    while let Some(row) = rows.next()? {
        let id: i64 = row.get(0)?;
        if docs.last().is_none_or(|doc| doc.id != id) {
            let kind = Kind::parse(&row.get::<_, String>(2)?)?;
            docs.push(Document {
                id,
                vacancy_id: row.get(1)?,
                kind,
                body: row.get(3)?,
                sent_at: row.get(4)?,
                sources: vec![],
            });
        }
        if let Some(story_id) = row.get::<_, Option<i64>>(5)? {
            docs.last_mut()
                .expect("document exists")
                .sources
                .push(Source {
                    id: story_id,
                    title: row.get(6)?,
                });
        }
    }
    Ok(docs)
}

pub(crate) fn all(conn: &Connection) -> Result<Vec<Document>> {
    read(conn, None, true)
}

pub(crate) fn list(conn: &Connection, vacancy_id: Option<i64>) -> Result<Vec<Document>> {
    read(conn, vacancy_id, false)
}

fn insert(tx: &Transaction, doc: &Document, id: Option<i64>) -> Result<i64> {
    tx.execute(
        "INSERT INTO document_version(id, vacancy_id, kind, body, sent_at) VALUES(?1,?2,?3,?4,?5)",
        params![id, doc.vacancy_id, doc.kind.value(), doc.body, doc.sent_at],
    )?;
    let id = tx.last_insert_rowid();
    if id > MAX_SAFE_ID {
        return Err(
            "Не удалось присвоить номер версии документа. / No document version IDs are available."
                .into(),
        );
    }
    for (position, source) in doc.sources.iter().enumerate() {
        tx.execute(
            "INSERT INTO document_source(document_id,position,story_id,title) VALUES(?1,?2,?3,?4)",
            params![id, position, source.id, source.title],
        )?;
    }
    Ok(id)
}

pub(crate) fn save(conn: &mut Connection, draft: Draft) -> Result<Document> {
    if draft.vacancy_id.is_none() && draft.kind != Kind::Resume {
        return Err(
            "Общее письмо требует выбора вакансии. / Choose a vacancy for a letter.".into(),
        );
    }
    if draft.body.trim().is_empty() || (draft.vacancy_id.is_some() && draft.case_ids.is_empty()) {
        return Err("Добавьте текст документа и выберите хотя бы один кейс.".into());
    }
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let sources = sources_for(&tx, &draft.case_ids)?;
    let mut doc = Document {
        id: 0,
        vacancy_id: draft.vacancy_id,
        kind: draft.kind,
        body: draft.body,
        sources,
        sent_at: None,
    };
    doc.id = insert(&tx, &doc, None)?;
    tx.commit()?;
    Ok(doc)
}

pub(crate) fn delete(conn: &Connection, vacancy_id: Option<i64>, id: i64) -> Result<()> {
    if conn.execute(
        "DELETE FROM document_version WHERE id=?1 AND vacancy_id IS ?2",
        params![id, vacancy_id],
    )? == 0
    {
        return Err("Версия документа не найдена. / Document version not found.".into());
    }
    Ok(())
}

pub(crate) fn mark_sent(conn: &mut Connection, vacancy_id: i64, id: i64) -> Result<Document> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let mut doc = list(&tx, Some(vacancy_id))?
        .into_iter()
        .find(|d| d.id == id)
        .ok_or("Версия документа для этой вакансии не найдена.")?;
    if doc.sent_at.is_none() {
        mark_applied(&tx, vacancy_id)?;
        doc.sent_at = Some(tx.query_row(
            "UPDATE document_version SET sent_at=unixepoch() WHERE id=?1 RETURNING sent_at",
            [id],
            |r| r.get(0),
        )?);
    }
    tx.commit()?;
    Ok(doc)
}

pub(crate) fn validate(
    docs: &[Document],
    vacancies: &HashSet<i64>,
    stories: &HashSet<i64>,
    tracked: &HashSet<i64>,
) -> Result<()> {
    let mut ids = HashSet::new();
    for doc in docs {
        if !(1..=MAX_SAFE_ID).contains(&doc.id)
            || !ids.insert(doc.id)
            || doc.vacancy_id.is_some_and(|id| !vacancies.contains(&id))
            || (doc.vacancy_id.is_none() && doc.kind != Kind::Resume)
            || doc.body.trim().is_empty()
            || (doc.vacancy_id.is_some() && doc.sources.is_empty() && doc.sent_at.is_none())
        {
            return Err("Недопустимая версия документа в резервной копии.".into());
        }
        if let Some(time) = doc.sent_at
            && (!(1..=253402300799).contains(&time)
                || !doc.vacancy_id.is_some_and(|id| tracked.contains(&id)))
        {
            return Err(
                "Отправленная версия не связана с откликом или содержит неверную дату.".into(),
            );
        }
        let mut linked = HashSet::new();
        for src in &doc.sources {
            if !stories.contains(&src.id) || !linked.insert(src.id) || src.title.trim().is_empty() {
                return Err("Некорректный источник документа.".into());
            }
        }
    }
    Ok(())
}

pub(crate) fn restore(tx: &Transaction, docs: &[Document]) -> Result<()> {
    for doc in docs {
        insert(tx, doc, Some(doc.id))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
