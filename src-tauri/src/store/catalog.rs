use super::{Job, Result, write_job};
use crate::catalog::normalized_site;
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Serialize)]
pub(crate) struct Imported {
    pub id: i64,
    pub existing: bool,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Source {
    pub site: String,
    pub remote_id: i64,
    pub vacancy_id: i64,
    pub description: String,
    pub url: Option<String>,
}

impl Source {
    fn check(&self) -> Result<()> {
        if !(1..=super::MAX_SAFE_ID).contains(&self.remote_id) {
            return Err("Недопустимый ID вакансии каталога. / Invalid catalog vacancy ID.".into());
        }
        if let Some(value) = &self.url {
            let parsed = reqwest::Url::parse(value)?;
            if !matches!(parsed.scheme(), "http" | "https")
                || parsed.host().is_none()
                || !parsed.username().is_empty()
                || parsed.password().is_some()
                || value.chars().any(char::is_control)
            {
                return Err(
                    "Некорректная ссылка на вакансию. / Invalid vacancy source URL.".into(),
                );
            }
        }
        Ok(())
    }

    fn insert(&self, tx: &Transaction<'_>) -> rusqlite::Result<()> {
        tx.execute(
            "INSERT INTO catalog_vacancy(site,remote_id,vacancy_id,description,url) VALUES(?1,?2,?3,?4,?5)",
            params![self.site, self.remote_id, self.vacancy_id, self.description, self.url],
        )?;
        Ok(())
    }
}

pub(crate) fn import(
    conn: &mut Connection,
    site: &str,
    remote_id: i64,
    job: Job,
    description: &str,
    url: Option<&str>,
) -> Result<Imported> {
    let site = normalized_site(site)?;
    if !(1..=super::MAX_SAFE_ID).contains(&remote_id) || job.id.is_some() {
        return Err("Недопустимый ID вакансии каталога. / Invalid catalog vacancy ID.".into());
    }
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let existing = tx
        .query_row(
            "SELECT vacancy_id FROM catalog_vacancy WHERE site=?1 AND remote_id=?2",
            params![site, remote_id],
            |row| row.get::<_, i64>(0),
        )
        .optional()?;
    let imported = match existing {
        Some(id) => Imported { id, existing: true },
        None => {
            let id = write_job(&tx, &job, false)?;
            let source = Source {
                site,
                remote_id,
                vacancy_id: id,
                description: description.to_owned(),
                url: url
                    .map(str::trim)
                    .filter(|url| !url.is_empty())
                    .map(str::to_owned),
            };
            source.check()?;
            source.insert(&tx)?;
            Imported {
                id,
                existing: false,
            }
        }
    };
    tx.commit()?;
    Ok(imported)
}

pub(crate) fn linked_id(conn: &Connection, site: &str, local_id: i64) -> Result<Option<i64>> {
    let site = normalized_site(site)?;
    Ok(conn
        .query_row(
            "SELECT remote_id FROM catalog_vacancy WHERE vacancy_id=?1 AND site=?2",
            params![local_id, site],
            |r| r.get(0),
        )
        .optional()?)
}

pub(crate) fn link_snapshot(
    conn: &mut Connection,
    site: &str,
    local_id: i64,
    remote_id: i64,
    description: &str,
    url: Option<&str>,
) -> Result<()> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    link_in(&tx, site, local_id, remote_id, description, url)?;
    tx.commit()?;
    Ok(())
}

pub(crate) fn link_claim(
    conn: &mut Connection,
    site: &str,
    local_id: i64,
    remote_id: i64,
    claim: &str,
    description: &str,
    url: Option<&str>,
) -> Result<()> {
    let site = normalized_site(site)?;
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let active = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM publication_pending
         WHERE site=?1 AND vacancy_id=?2 AND claim=?3)",
        params![site, local_id, claim],
        |r| r.get::<_, bool>(0),
    )?;
    if !active {
        return Err("Локальная операция публикации изменилась. Сверьте результат с сайтом. / Publication changed locally. Check the catalog.".into());
    }
    link_in(&tx, &site, local_id, remote_id, description, url)?;
    tx.commit()?;
    Ok(())
}

fn link_in(
    tx: &Transaction<'_>,
    site: &str,
    local_id: i64,
    remote_id: i64,
    description: &str,
    url: Option<&str>,
) -> Result<()> {
    let source = Source {
        site: normalized_site(site)?,
        remote_id,
        vacancy_id: local_id,
        description: description.to_owned(),
        url: url
            .map(str::trim)
            .filter(|u| !u.is_empty())
            .map(str::to_owned),
    };
    source.check()?;
    match linked_id(tx, &source.site, local_id)? {
        Some(previous) if previous == remote_id => {
            tx.execute(
                "UPDATE catalog_vacancy SET description=?1,url=?2 WHERE site=?3 AND vacancy_id=?4",
                params![source.description, source.url, source.site, local_id],
            )?;
        }
        Some(_) => return Err(
            "У вакансии уже есть другой ID на этом сайте. / Vacancy has another ID on this site."
                .into(),
        ),
        None => source.insert(tx)?,
    }
    tx.execute(
        "DELETE FROM publication_pending WHERE site=?1 AND vacancy_id=?2",
        params![source.site, local_id],
    )?;
    Ok(())
}

fn read_source(row: &rusqlite::Row<'_>) -> rusqlite::Result<Source> {
    Ok(Source {
        site: row.get(0)?,
        remote_id: row.get(1)?,
        vacancy_id: row.get(2)?,
        description: row.get(3)?,
        url: row.get(4)?,
    })
}

pub(crate) fn sources(conn: &Connection, local_id: i64) -> Result<Vec<Source>> {
    let mut stmt = conn.prepare(
        "SELECT site,remote_id,vacancy_id,description,url FROM catalog_vacancy
         WHERE vacancy_id=?1 ORDER BY site",
    )?;
    let rows = stmt.query_map([local_id], read_source)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub(super) fn snapshot(tx: &Transaction<'_>) -> Result<Vec<Source>> {
    let mut stmt = tx.prepare(
        "SELECT site,remote_id,vacancy_id,description,url FROM catalog_vacancy
         ORDER BY site,remote_id",
    )?;
    let rows = stmt.query_map([], read_source)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Pending {
    site: String,
    vacancy_id: i64,
    #[serde(default)]
    description: String,
}

pub(super) fn pending(tx: &Transaction<'_>) -> Result<Vec<Pending>> {
    let mut stmt = tx.prepare(
        "SELECT site,vacancy_id,description FROM publication_pending ORDER BY site,vacancy_id",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(Pending {
            site: r.get(0)?,
            vacancy_id: r.get(1)?,
            description: r.get(2)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub(super) fn validate(
    sources: &[Source],
    pending: &[Pending],
    vacancies: &HashSet<i64>,
) -> Result<()> {
    let mut local = HashSet::new();
    let mut remote = HashSet::new();
    for source in sources {
        source.check()?;
        if normalized_site(&source.site)? != source.site
            || !vacancies.contains(&source.vacancy_id)
            || !local.insert((&source.site, source.vacancy_id))
            || !remote.insert((&source.site, source.remote_id))
        {
            return Err(
                "Некорректная привязка вакансии каталога. / Invalid catalog vacancy reference."
                    .into(),
            );
        }
    }
    for entry in pending {
        if entry.description.chars().count() > 20_000
            || normalized_site(&entry.site)? != entry.site
            || !vacancies.contains(&entry.vacancy_id)
            || !local.insert((&entry.site, entry.vacancy_id))
        {
            return Err(
                "Некорректная незавершённая публикация. / Invalid pending publication.".into(),
            );
        }
    }
    Ok(())
}

pub(super) fn restore(tx: &Transaction<'_>, sources: &[Source], pending: &[Pending]) -> Result<()> {
    for source in sources {
        source.insert(tx)?;
    }
    for entry in pending {
        tx.execute(
            "INSERT INTO publication_pending(site,vacancy_id,description) VALUES(?1,?2,?3)",
            params![entry.site, entry.vacancy_id, entry.description],
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
