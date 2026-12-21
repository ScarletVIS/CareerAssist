mod exchange;
pub(crate) mod v3;
pub(super) use exchange::{
    backfill_exchange_keys, backfill_linked_keys, matching_posting, reindex,
};
pub(crate) use exchange::{existing_id, pending_id, shared_id};

use super::{Job, Result, write_job};
use crate::catalog::normalized_site;
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

// Queue queries use alias p. LinkedIn and hh.ru collectors already emit canonical
// posting URLs. Compare only complete URL keys, never a description prefix.
pub(super) const NOT_IMPORTED: &str = "NOT EXISTS(
    SELECT 1 FROM vacancy_intake i WHERE i.url<>'' AND i.url=p.url
) AND NOT EXISTS(
    SELECT 1 FROM vacancy_intake i WHERE i.reviewed_url<>'' AND i.reviewed_url=p.url
) AND NOT (
    (p.url GLOB 'https://www.linkedin.com/jobs/view/[0-9]*'
     OR p.url GLOB 'https://hh.ru/vacancy/[0-9]*'
     OR p.url GLOB 'https://himalayas.app/companies/*/jobs/*'
     OR p.url GLOB 'https://talanto.work/jobs/????????-????-????-????-????????????'
     OR p.url GLOB 'https://t.me/*/[0-9]*'
     OR p.url GLOB 'https://jobs.lever.co/*/????????-????-????-????-????????????'
     OR p.url GLOB 'https://jobs.eu.lever.co/*/????????-????-????-????-????????????'
     OR p.url GLOB 'https://jobs.ashbyhq.com/*/????????-????-????-????-????????????'
     OR p.url GLOB 'https://boards.greenhouse.io/*/jobs/[0-9]*'
     OR p.url GLOB 'https://job-boards.greenhouse.io/*/jobs/[0-9]*'
     OR p.url GLOB 'https://job-boards.eu.greenhouse.io/*/jobs/[0-9]*')
    AND EXISTS(
        SELECT 1 FROM vacancy_exchange_key k WHERE k.kind='url' AND k.value=p.url
        UNION ALL SELECT 1 FROM vacancy_publication h WHERE h.source=p.url
    )
)";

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

    fn insert(&self, tx: &Transaction<'_>) -> Result<()> {
        tx.execute(
            "INSERT INTO catalog_vacancy(site,remote_id,vacancy_id,description,url) VALUES(?1,?2,?3,?4,?5)",
            params![self.site, self.remote_id, self.vacancy_id, self.description, self.url],
        )?;
        exchange::index_source(tx, self.vacancy_id, &self.description, self.url.as_deref())
    }
}

#[cfg(test)]
pub(crate) fn import(
    conn: &mut Connection,
    site: &str,
    remote_id: i64,
    job: Job,
    description: &str,
    url: Option<&str>,
) -> Result<Imported> {
    import_dated(conn, site, remote_id, job, description, url, None)
}

pub(crate) fn import_dated(
    conn: &mut Connection,
    site: &str,
    remote_id: i64,
    job: Job,
    description: &str,
    url: Option<&str>,
    published: Option<&str>,
) -> Result<Imported> {
    let site = normalized_site(site)?;
    if !(1..=super::MAX_SAFE_ID).contains(&remote_id) || job.id.is_some() {
        return Err("Недопустимый ID вакансии каталога. / Invalid catalog vacancy ID.".into());
    }
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let url = url.map(str::trim).filter(|url| !url.is_empty());
    let existing = existing_id(
        &tx,
        &site,
        remote_id,
        &job.title,
        &job.company,
        description,
        url,
    )?;
    let id = match existing {
        Some(id) => id,
        None => write_job(&tx, &job, false)?,
    };
    finish_import(
        &tx,
        site,
        remote_id,
        id,
        Snapshot {
            description,
            url,
            published,
        },
    )?;
    tx.commit()?;
    Ok(Imported {
        id,
        existing: existing.is_some(),
    })
}

fn finish_import(
    tx: &Transaction<'_>,
    site: String,
    remote_id: i64,
    id: i64,
    snapshot: Snapshot<'_>,
) -> Result<()> {
    let Snapshot {
        description,
        url,
        published,
    } = snapshot;
    // Preserve the first mapping on a site even if it serves the same posting
    // under another ID. Import is never an acknowledgement of a pending POST.
    if !reserved(tx, &site, id)? {
        super::publications::record(tx, id, url, published, Some((&site, remote_id)))?;
        let source = Source {
            site,
            remote_id,
            vacancy_id: id,
            description: description.to_owned(),
            url: url.map(str::to_owned),
        };
        source.check()?;
        source.insert(tx)?;
    } else if linked_id(tx, &site, id)?.is_some() {
        super::publications::record(tx, id, url, published, Some((&site, remote_id)))?;
    }
    if let Some(url) = url {
        super::vacancy_searches::record_pending_days(tx, id, url)?;
        if let Some(key) = crate::catalog_identity::url_key(url) {
            super::telegram_channels::resolve_linked(tx, id, &key)?;
        }
    }
    Ok(())
}

pub(crate) fn reserved(conn: &Connection, site: &str, id: i64) -> Result<bool> {
    let site = normalized_site(site)?;
    Ok(conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM catalog_vacancy WHERE site=?1 AND vacancy_id=?2)
             OR EXISTS(SELECT 1 FROM publication_pending WHERE site=?1 AND vacancy_id=?2)",
        params![site, id],
        |row| row.get(0),
    )?)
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

#[cfg(test)]
pub(crate) fn link_snapshot(
    conn: &mut Connection,
    site: &str,
    local_id: i64,
    remote_id: i64,
    description: &str,
    url: Option<&str>,
) -> Result<()> {
    link_verified(
        conn,
        site,
        local_id,
        remote_id,
        Snapshot {
            description,
            url,
            published: None,
        },
    )
}

pub(crate) fn link_verified(
    conn: &mut Connection,
    site: &str,
    local_id: i64,
    remote_id: i64,
    snapshot: Snapshot<'_>,
) -> Result<()> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    link_in(&tx, site, local_id, remote_id, snapshot)?;
    tx.commit()?;
    Ok(())
}

pub(crate) struct Snapshot<'a> {
    pub description: &'a str,
    pub url: Option<&'a str>,
    pub published: Option<&'a str>,
}

pub(crate) fn link_claim(
    conn: &mut Connection,
    site: &str,
    local_id: i64,
    remote_id: i64,
    claim: &str,
    snapshot: Snapshot<'_>,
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
    link_in(&tx, &site, local_id, remote_id, snapshot)?;
    tx.commit()?;
    Ok(())
}

fn link_in(
    tx: &Transaction<'_>,
    site: &str,
    local_id: i64,
    remote_id: i64,
    snapshot: Snapshot<'_>,
) -> Result<()> {
    let Snapshot {
        description,
        url,
        published,
    } = snapshot;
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
            // A corrected catalog link supersedes an unconfirmed observation
            // made from that snapshot alone. Preserve dated and local evidence.
            let old_url: Option<String> = tx.query_row(
                "SELECT url FROM catalog_vacancy WHERE site=?1 AND vacancy_id=?2",
                params![source.site, local_id],
                |r| r.get(0),
            )?;
            if let Some(key) = old_url
                .as_deref()
                .and_then(crate::catalog_identity::url_key)
                && Some(&key) != url.and_then(crate::catalog_identity::url_key).as_ref()
            {
                tx.execute(
                    "DELETE FROM vacancy_publication WHERE vacancy_id=?1
                    AND source=?2 AND confirmed=0 AND NOT EXISTS (
                        SELECT 1 FROM vacancy_intake WHERE vacancy_id=?1
                        UNION ALL SELECT 1 FROM catalog_vacancy WHERE vacancy_id=?1 AND site<>?3
                    )",
                    params![local_id, key, source.site],
                )?;
            }
            tx.execute(
                "UPDATE catalog_vacancy SET description=?1,url=?2 WHERE site=?3 AND vacancy_id=?4",
                params![source.description, source.url, source.site, local_id],
            )?;
            exchange::reindex(tx, local_id)?;
        }
        Some(_) => return Err(
            "У вакансии уже есть другой ID на этом сайте. / Vacancy has another ID on this site."
                .into(),
        ),
        None => source.insert(tx)?,
    }
    super::publications::record(
        tx,
        local_id,
        source.url.as_deref(),
        published,
        Some((&source.site, remote_id)),
    )?;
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

#[test]
fn renamed_talanto_post_keeps_its_catalog_id_and_stays_out_of_the_queue() {
    use super::scheduled_sources::{Provider, board_post_pending};
    let mut db = super::open(std::path::Path::new(":memory:")).unwrap();
    let url = "https://talanto.work/jobs/11111111-aaaa-ffff-8888-999999999999";
    let site = "https://jobs.example";
    let job = Job {
        id: None,
        title: "Engineer".into(),
        company: "Example".into(),
        skills: vec!["Rust".into()],
    };
    db.execute_batch(
        "INSERT INTO vacancy_search(id,provider,input,interval_minutes,result_limit,enabled,next_at)
         VALUES(1,'talanto','Rust',60,10,1,0);",
    )
    .unwrap();
    db.execute(
        "INSERT INTO vacancy_search_post(search_id,url,draft) VALUES(1,?1,'{}')",
        [url],
    )
    .unwrap();
    assert!(board_post_pending(&db, Provider::Talanto, 1, url).unwrap());
    let saved = import(&mut db, site, 1, job, "Original", Some(url)).unwrap();
    assert_eq!(
        existing_id(&db, site, 2, "Developer", "New name", "Updated", Some(url)).unwrap(),
        Some(saved.id)
    );
    assert!(!board_post_pending(&db, Provider::Talanto, 1, url).unwrap());
}

#[cfg(test)]
mod tests;
