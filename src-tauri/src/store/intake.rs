use super::fit::{self, Requirements};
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
    fn has_source(&self) -> bool {
        !(self.title.is_empty() && self.description.is_empty() && self.url.is_empty())
    }

    fn normalized(&self) -> Result<Self> {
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
        Ok(Self {
            title: self.title.trim().to_owned(),
            company: self.company.trim().to_owned(),
            skills,
            description: self.description.trim().to_owned(),
            url: normalized_url(&self.url)?,
            metadata: None,
        })
    }
}

fn normalized_url(url: &str) -> Result<String> {
    let url = url.trim();
    if url.is_empty() {
        return Ok(String::new());
    }
    let parsed = reqwest::Url::parse(url)?;
    if !matches!(parsed.scheme(), "http" | "https")
        || parsed.host().is_none()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || url.chars().any(char::is_control)
    {
        return Err("Некорректная ссылка на вакансию. / Invalid vacancy URL.".into());
    }
    Ok(parsed.into())
}

fn normalized_analysis(value: Option<&str>) -> Result<Option<&str>> {
    let text = value.map(str::trim).filter(|text| !text.is_empty());
    if text.is_some_and(|value| value.chars().count() > 4000) {
        return Err(
            "Сократите анализ до 4000 символов. / Shorten the analysis to 4,000 characters.".into(),
        );
    }
    Ok(text)
}

#[derive(Serialize)]
pub(crate) struct Source {
    pub description: String,
    pub url: String,
    pub analysis: Option<String>,
}

pub(crate) fn source(conn: &Connection, id: i64) -> Result<Option<Source>> {
    Ok(conn
        .query_row(
            "SELECT COALESCE(reviewed_description, description), COALESCE(reviewed_url, url), analysis
             FROM vacancy_intake WHERE vacancy_id=?1",
            [id],
            |row| {
                Ok(Source {
                    description: row.get(0)?,
                    url: row.get(1)?,
                    analysis: row.get(2)?,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reviewed_description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reviewed_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    analysis: Option<String>,
}

impl Entry {
    fn insert(&self, tx: &Transaction<'_>) -> Result<()> {
        let d = &self.draft;
        tx.execute(
            "INSERT INTO vacancy_intake(vacancy_id,title,company,skills,description,url,reviewed_description,reviewed_url,analysis)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            params![
                self.vacancy_id,
                d.title,
                d.company,
                serde_json::to_string(&d.skills)?,
                d.description,
                d.url,
                self.reviewed_description,
                self.reviewed_url,
                self.analysis
            ],
        )?;
        Ok(())
    }
}

#[derive(Default)]
pub(crate) struct Review<'a> {
    pub original: Option<&'a Draft>,
    pub analysis: Option<&'a str>,
    pub requirements: Option<&'a Requirements>,
}

#[cfg(test)]
pub(crate) fn save(conn: &mut Connection, draft: &Draft) -> Result<Imported> {
    save_review(conn, draft, Review::default())
}

pub(crate) fn save_review(
    conn: &mut Connection,
    draft: &Draft,
    review: Review<'_>,
) -> Result<Imported> {
    let normalized = draft.normalized()?;
    if normalized.title.is_empty() {
        return Err("Введите название вакансии. / Enter a vacancy title.".into());
    }
    let original = review.original.map(Draft::normalized).transpose()?;
    let identity = original.as_ref().unwrap_or(&normalized);
    if !identity.has_source() {
        return Err("Нет исходного объявления. / Missing source posting.".into());
    }
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let existing: Option<i64> = tx
        .query_row(
            "WITH matches AS (
                 SELECT vacancy_id, url = ?1 AND (
                     ?1 <> '' OR (title=?3 AND company=?4 AND skills=?5 AND description=?6)
                 ) AS original_match,
                 (url <> '' AND url IN (?1, ?2)) OR
                 (reviewed_url <> '' AND reviewed_url IN (?1, ?2)) AS link_match
                 FROM vacancy_intake
             )
             SELECT vacancy_id FROM matches WHERE original_match OR link_match
             ORDER BY original_match DESC, vacancy_id LIMIT 1",
            params![
                identity.url,
                normalized.url,
                identity.title,
                identity.company,
                serde_json::to_string(&identity.skills)?,
                identity.description
            ],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(id) = existing {
        tx.commit()?;
        return Ok(Imported { id, existing: true });
    }
    let job = Job {
        id: None,
        title: draft.title.clone(),
        company: draft.company.clone(),
        skills: draft.skills.clone(),
    };
    let id = write_job(&tx, &job, true)?;
    if draft.metadata.is_some() || review.requirements.is_some() {
        fit::save_vacancy_details(
            &tx,
            id,
            draft.metadata.as_ref().unwrap_or(&Metadata::default()),
            review.requirements,
        )?;
    }
    Entry {
        vacancy_id: id,
        reviewed_description: (identity.description != normalized.description)
            .then(|| normalized.description.clone()),
        reviewed_url: (identity.url != normalized.url).then(|| normalized.url.clone()),
        draft: original.unwrap_or(normalized),
        analysis: normalized_analysis(review.analysis)?.map(str::to_owned),
    }
    .insert(&tx)?;
    tx.commit()?;
    Ok(Imported {
        id,
        existing: false,
    })
}

pub(super) fn snapshot(tx: &Transaction<'_>) -> Result<Vec<Entry>> {
    let mut stmt = tx.prepare(
        "SELECT vacancy_id,title,company,skills,description,url,reviewed_description,reviewed_url,analysis
         FROM vacancy_intake ORDER BY vacancy_id",
    )?;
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
            reviewed_description: row.get(6)?,
            reviewed_url: row.get(7)?,
            analysis: row.get(8)?,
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
            || !draft.has_source()
            || draft.normalized()? != *draft
            || normalized_analysis(entry.analysis.as_deref())? != entry.analysis.as_deref()
            || entry
                .reviewed_description
                .as_ref()
                .is_some_and(|description| {
                    description.trim() != description || *description == draft.description
                })
            || entry
                .reviewed_url
                .as_ref()
                .is_some_and(|url| url == &draft.url)
        {
            return Err(
                "Некорректный источник вакансии. / Invalid imported vacancy source.".into(),
            );
        }
        if draft.url.is_empty()
            && !blocks.insert((
                &draft.title,
                &draft.company,
                &draft.skills,
                &draft.description,
            ))
        {
            return Err(
                "Дублирующийся источник вакансии. / Duplicate imported vacancy source.".into(),
            );
        }
        for url in [&draft.url].into_iter().chain(entry.reviewed_url.iter()) {
            if normalized_url(url)? != *url || (!url.is_empty() && !urls.insert(url)) {
                return Err(
                    "Недопустимый или повторяющийся URL. / Invalid or duplicate URL.".into(),
                );
            }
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
