use super::{Result, intake::Draft};
use reqwest::Url;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

const NOT_FOUND: &str = "Сохранённый поиск не найден. / Saved search not found.";
const INBOX_LIMIT: usize = 100;
const KNOWN_LIMIT: usize = 200;
const PENDING: &str = "p.draft IS NOT NULL
    AND NOT EXISTS(SELECT 1 FROM vacancy_intake i WHERE i.url<>'' AND i.url=p.url)
    AND NOT EXISTS(SELECT 1 FROM vacancy_intake i WHERE i.reviewed_url<>'' AND i.reviewed_url=p.url)";

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Provider {
    Hh,
    Geekjob,
    Getmatch,
    Greenhouse,
    Lever,
    Ashby,
}

impl Provider {
    fn key(self) -> &'static str {
        match self {
            Self::Hh => "hh",
            Self::Geekjob => "geekjob",
            Self::Getmatch => "getmatch",
            Self::Greenhouse => "greenhouse",
            Self::Lever => "lever",
            Self::Ashby => "ashby",
        }
    }

    pub(crate) fn accepts_url(self, url: &Url) -> bool {
        let host = url.host_str();
        let expected_host = match self {
            // Greenhouse can publish links on the employer’s own career domain.
            Self::Greenhouse => host.is_some(),
            Self::Lever => matches!(host, Some("jobs.lever.co" | "jobs.eu.lever.co")),
            Self::Ashby => host == Some("jobs.ashbyhq.com"),
            Self::Hh => Some("hh.ru") == host,
            Self::Geekjob => matches!(host, Some("geekjob.ru" | "www.geekjob.ru")),
            Self::Getmatch => matches!(host, Some("getmatch.ru" | "www.getmatch.ru")),
        };
        expected_host
            && url.scheme() == "https"
            && url.port().is_none()
            && url.username().is_empty()
            && url.password().is_none()
    }
}

impl rusqlite::types::FromSql for Provider {
    fn column_result(value: rusqlite::types::ValueRef<'_>) -> rusqlite::types::FromSqlResult<Self> {
        match value.as_str()? {
            "hh" => Ok(Self::Hh),
            "geekjob" => Ok(Self::Geekjob),
            "getmatch" => Ok(Self::Getmatch),
            "greenhouse" => Ok(Self::Greenhouse),
            "lever" => Ok(Self::Lever),
            "ashby" => Ok(Self::Ashby),
            _ => Err(rusqlite::types::FromSqlError::InvalidType),
        }
    }
}

pub(crate) struct Settings<'a> {
    pub(crate) provider: Provider,
    pub(crate) input: &'a str,
    pub(crate) interval_minutes: i64,
    pub(crate) limit: u32,
    pub(crate) enabled: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Search {
    pub(crate) id: i64,
    input: String,
    interval_minutes: i64,
    limit: u32,
    enabled: bool,
    next_at: i64,
    last_error: Option<String>,
    pending: i64,
}

pub(crate) struct Claim {
    id: i64,
    pub(crate) provider: Provider,
    pub(crate) input: String,
    pub(crate) limit: u32,
    pub(crate) known: HashSet<String>,
    pub(crate) filter: String,
    revision: i64,
}

fn search_sql(predicate: &str) -> String {
    format!(
        "SELECT s.id,s.input,s.interval_minutes,s.result_limit,s.enabled,
                CASE WHEN s.enabled=1 THEN MAX(s.next_at,c.blocked_until) ELSE s.next_at END,
                s.last_error,
                (SELECT count(*) FROM vacancy_search_post p WHERE p.search_id=s.id AND {PENDING})
         FROM vacancy_search s JOIN vacancy_source_cooldown c USING(provider)
         WHERE {predicate} ORDER BY s.id"
    )
}

fn read_search(row: &rusqlite::Row<'_>) -> rusqlite::Result<Search> {
    Ok(Search {
        id: row.get(0)?,
        input: row.get(1)?,
        interval_minutes: row.get(2)?,
        limit: row.get(3)?,
        enabled: row.get(4)?,
        next_at: row.get(5)?,
        last_error: row.get(6)?,
        pending: row.get(7)?,
    })
}

fn search(conn: &Connection, id: i64) -> Result<Search> {
    conn.query_row(&search_sql("s.id=?1"), [id], read_search)
        .optional()?
        .ok_or_else(|| NOT_FOUND.into())
}

pub(crate) fn list(conn: &Connection, provider: Provider) -> Result<Vec<Search>> {
    let mut stmt = conn.prepare(&search_sql("s.provider=?1"))?;
    Ok(stmt
        .query_map([provider.key()], read_search)?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

pub(crate) fn save(
    conn: &Connection,
    id: Option<i64>,
    settings: &Settings<'_>,
    base_time: i64,
) -> Result<Search> {
    if !(30..=10_080).contains(&settings.interval_minutes) {
        return Err("Укажите интервал от 30 минут до 7 суток. / Enter an interval from 30 minutes to 7 days.".into());
    }
    if !(1..=100).contains(&settings.limit) {
        return Err("Выберите от 1 до 100 вакансий. / Select 1 to 100 vacancies.".into());
    }
    let next_at = base_time.saturating_add(settings.interval_minutes * 60);
    let provider = settings.provider.key();
    // The v12 schema requires a non-NULL contact for hh.ru.
    let legacy_contact = (settings.provider == Provider::Hh).then_some("");
    let fields = params![
        provider,
        settings.input,
        legacy_contact,
        settings.interval_minutes,
        settings.limit,
        settings.enabled,
        next_at,
        id,
    ];
    let id = if id.is_some() {
        conn.query_row(
            "UPDATE vacancy_search SET input=?2,contact=?3,interval_minutes=?4,result_limit=?5,
                  enabled=?6,next_at=?7,last_error=NULL,revision=revision+1
             WHERE id=?8 AND provider=?1 RETURNING id",
            fields,
            |row| row.get(0),
        )
        .optional()?
        .ok_or(NOT_FOUND)?
    } else {
        conn.query_row(
            "INSERT INTO vacancy_search(provider,input,contact,interval_minutes,result_limit,enabled,next_at)
             VALUES(?1,?2,?3,?4,?5,?6,?7) RETURNING id",
            &fields[..7],
            |row| row.get(0),
        )?
    };
    search(conn, id)
}

pub(crate) fn remove(conn: &Connection, id: i64) -> Result<()> {
    conn.execute("DELETE FROM vacancy_search WHERE id=?1", [id])?;
    Ok(())
}

pub(crate) fn blocked_until(conn: &Connection, provider: Provider) -> Result<i64> {
    Ok(conn.query_row(
        "SELECT blocked_until FROM vacancy_source_cooldown WHERE provider=?1",
        [provider.key()],
        |row| row.get(0),
    )?)
}

pub(crate) fn block_until(conn: &Connection, provider: Provider, until: i64) -> Result<i64> {
    Ok(conn.query_row(
        "UPDATE vacancy_source_cooldown SET blocked_until=MAX(blocked_until,?2)
         WHERE provider=?1 RETURNING blocked_until",
        params![provider.key(), until],
        |row| row.get(0),
    )?)
}

#[cfg(test)]
pub(crate) fn due(conn: &Connection, provider: Provider, now: i64) -> Result<Vec<i64>> {
    let mut stmt = conn.prepare(
        "SELECT s.id FROM vacancy_search s JOIN vacancy_source_cooldown c USING(provider)
         WHERE s.provider=?1 AND s.enabled=1 AND s.next_at<=?2 AND c.blocked_until<=?2
         ORDER BY s.next_at,s.id",
    )?;
    Ok(stmt
        .query_map(params![provider.key(), now], |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

pub(crate) fn claim(conn: &Connection, id: i64, now: i64, manual: bool) -> Result<Option<Claim>> {
    let mut saved = conn
        .query_row(
            "SELECT s.provider,s.input,s.result_limit,s.revision,s.filter
             FROM vacancy_search s JOIN vacancy_source_cooldown c USING(provider)
             WHERE s.id=?1 AND (?3 OR (s.enabled=1 AND s.next_at<=?2 AND c.blocked_until<=?2))",
            params![id, now, manual],
            |row| {
                Ok(Claim {
                    id,
                    provider: row.get(0)?,
                    input: row.get(1)?,
                    limit: row.get(2)?,
                    known: HashSet::new(),
                    revision: row.get(3)?,
                    filter: row.get(4)?,
                })
            },
        )
        .optional()?;
    if let Some(claim) = &mut saved {
        let history_limit = match claim.provider {
            Provider::Geekjob => Some(KNOWN_LIMIT as i64),
            Provider::Greenhouse | Provider::Lever | Provider::Ashby => Some(-1),
            _ => None,
        };
        if let Some(limit) = history_limit {
            let mut known = conn.prepare(
                "SELECT url FROM vacancy_search_post WHERE search_id=?1 ORDER BY id DESC LIMIT ?2",
            )?;
            claim.known = known
                .query_map(params![id, limit], |row| row.get(0))?
                .collect::<rusqlite::Result<_>>()?;
        }
    }
    Ok(saved)
}

pub(crate) fn finish(
    conn: &mut Connection,
    claim: &Claim,
    base_time: i64,
    rows: &[Draft],
    error: Option<&str>,
) -> Result<Option<Search>> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if tx.execute(
        "UPDATE vacancy_search
         SET next_at=?1+interval_minutes*60,last_error=?2,revision=revision+1
         WHERE id=?3 AND revision=?4",
        params![base_time, error, claim.id, claim.revision],
    )? == 0
    {
        return Ok(None);
    }
    {
        let mut insert = tx.prepare(
            "INSERT INTO vacancy_search_post(search_id,url,draft) VALUES(?1,?2,?3)
             ON CONFLICT(search_id,url) DO NOTHING",
        )?;
        for draft in rows.iter().rev() {
            if draft.title.trim().is_empty()
                || !Url::parse(&draft.url).is_ok_and(|url| claim.provider.accepts_url(&url))
            {
                return Err(
                    "Некорректная карточка источника. / Invalid posting from the source.".into(),
                );
            }
            insert.execute(params![claim.id, draft.url, serde_json::to_string(draft)?])?;
        }
    }
    let saved = search(&tx, claim.id)?;
    tx.commit()?;
    Ok(Some(saved))
}

pub(crate) fn inbox(conn: &Connection, id: i64) -> Result<Vec<Draft>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT p.draft FROM vacancy_search_post p WHERE p.search_id=?1 AND {PENDING}
         ORDER BY p.id DESC LIMIT ?2"
    ))?;
    stmt.query_map(params![id, INBOX_LIMIT], |row| row.get::<_, String>(0))?
        .map(|draft| Ok(serde_json::from_str(&draft?)?))
        .collect()
}

pub(crate) fn dismiss(conn: &mut Connection, id: i64, urls: &[String]) -> Result<()> {
    if urls.len() > INBOX_LIMIT {
        return Err("Выберите до 100 вакансий. / Select up to 100 postings.".into());
    }
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    {
        // Keep the URL so a later scan doesn't offer a dismissed posting again.
        let mut update =
            tx.prepare("UPDATE vacancy_search_post SET draft=NULL WHERE search_id=?1 AND url=?2")?;
        for url in urls {
            update.execute(params![id, url])?;
        }
    }
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests;
