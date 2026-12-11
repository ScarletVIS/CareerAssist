use super::{Job, Result, catalog::Imported, write_job};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub(crate) use super::fit::VacancyDetails as Metadata;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Draft {
    pub title: String,
    pub company: String,
    pub skills: Vec<String>,
    pub description: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata: Option<Metadata>,
}

impl Draft {
    fn normalized(&self) -> Result<Self> {
        let title = self.title.trim();
        if title.is_empty() {
            return Err("Введите название вакансии. / Enter a vacancy title.".into());
        }
        let mut skills: Vec<_> = self
            .skills
            .iter()
            .map(|skill| {
                skill
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .to_lowercase()
            })
            .collect();
        if skills.iter().any(String::is_empty) {
            return Err("Название навыка пустое. / A skill name is empty.".into());
        }
        skills.sort_unstable();
        skills.dedup();
        let url = self.url.trim();
        let url = if url.is_empty() {
            String::new()
        } else {
            let parsed = reqwest::Url::parse(url)?;
            if !matches!(parsed.scheme(), "http" | "https")
                || parsed.host().is_none()
                || !parsed.username().is_empty()
                || parsed.password().is_some()
                || url.chars().any(char::is_control)
            {
                return Err("Некорректная ссылка на вакансию. / Invalid vacancy URL.".into());
            }
            parsed.into()
        };
        Ok(Self {
            title: title.to_owned(),
            company: self.company.trim().to_owned(),
            skills,
            description: self.description.trim().to_owned(),
            url,
            metadata: None,
        })
    }
}

#[derive(Serialize)]
pub(crate) struct Source {
    pub description: String,
    pub url: String,
}

pub(crate) fn source(conn: &Connection, id: i64) -> Result<Option<Source>> {
    Ok(conn
        .query_row(
            "SELECT description,url FROM vacancy_intake WHERE vacancy_id=?1",
            [id],
            |row| {
                Ok(Source {
                    description: row.get(0)?,
                    url: row.get(1)?,
                })
            },
        )
        .optional()?)
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Entry {
    pub(super) vacancy_id: i64,
    draft: Draft,
}

impl Entry {
    fn insert(&self, tx: &Transaction<'_>) -> Result<()> {
        let d = &self.draft;
        tx.execute(
            "INSERT INTO vacancy_intake(vacancy_id,title,company,skills,description,url)
             VALUES (?1,?2,?3,?4,?5,?6)",
            params![
                self.vacancy_id,
                d.title,
                d.company,
                serde_json::to_string(&d.skills)?,
                d.description,
                d.url
            ],
        )?;
        Ok(())
    }
}

pub(crate) fn save(conn: &mut Connection, draft: &Draft) -> Result<Imported> {
    let normalized = draft.normalized()?;
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let existing: Option<i64> = if normalized.url.is_empty() {
        tx.query_row(
            "SELECT vacancy_id FROM vacancy_intake
             WHERE url='' AND title=?1 AND company=?2 AND skills=?3 AND description=?4",
            params![
                normalized.title,
                normalized.company,
                serde_json::to_string(&normalized.skills)?,
                normalized.description
            ],
            |r| r.get(0),
        )
    } else {
        tx.query_row(
            "SELECT vacancy_id FROM vacancy_intake WHERE url<>'' AND url=?1",
            [&normalized.url],
            |r| r.get(0),
        )
    }
    .optional()?;
    if let Some(id) = existing {
        tx.commit()?;
        return Ok(Imported { id, existing: true });
    }
    let job = Job {
        id: None,
        title: normalized.title.clone(),
        company: normalized.company.clone(),
        skills: draft.skills.clone(),
    };
    let id = write_job(&tx, &job, true)?;
    if let Some(metadata) = &draft.metadata {
        super::fit::save_vacancy_details(&tx, id, metadata)?;
    }
    Entry {
        vacancy_id: id,
        draft: normalized,
    }
    .insert(&tx)?;
    tx.commit()?;
    Ok(Imported {
        id,
        existing: false,
    })
}

pub(super) fn snapshot(tx: &Transaction<'_>) -> Result<Vec<Entry>> {
    let mut stmt = tx.prepare("SELECT vacancy_id,title,company,skills,description,url FROM vacancy_intake ORDER BY vacancy_id")?;
    let mut rows = stmt.query([])?;
    let mut entries = Vec::new();
    while let Some(row) = rows.next()? {
        entries.push(Entry {
            vacancy_id: row.get(0)?,
            draft: Draft {
                title: row.get(1)?,
                company: row.get(2)?,
                skills: serde_json::from_str(&row.get::<_, String>(3)?)?,
                description: row.get(4)?,
                url: row.get(5)?,
                metadata: None,
            },
        });
    }
    Ok(entries)
}

pub(super) fn validate(entries: &[Entry], vacancies: &HashSet<i64>) -> Result<()> {
    let mut ids = HashSet::new();
    let mut urls = HashSet::new();
    let mut blocks = HashSet::new();
    for entry in entries {
        let draft = &entry.draft;
        if !vacancies.contains(&entry.vacancy_id)
            || !ids.insert(entry.vacancy_id)
            || draft.normalized()? != *draft
        {
            return Err(
                "Некорректный источник вакансии. / Invalid imported vacancy source.".into(),
            );
        }
        let unique = if draft.url.is_empty() {
            blocks.insert((
                &draft.title,
                &draft.company,
                &draft.skills,
                &draft.description,
            ))
        } else {
            urls.insert(&draft.url)
        };
        if !unique {
            return Err(
                "Дублирующийся источник вакансии. / Duplicate imported vacancy source.".into(),
            );
        }
    }
    Ok(())
}

pub(super) fn restore(tx: &Transaction<'_>, entries: &[Entry]) -> Result<()> {
    for entry in entries {
        entry.insert(tx)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
