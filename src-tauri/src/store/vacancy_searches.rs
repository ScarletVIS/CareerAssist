use super::catalog::NOT_IMPORTED;
use super::{Result, intake::Draft};
use reqwest::Url;
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

const NOT_FOUND: &str = "Сохранённый поиск не найден. / Saved search not found.";
const INBOX_LIMIT: usize = 100;
const KNOWN_LIMIT: usize = 200;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Provider {
    Hh,
    Geekjob,
    Getmatch,
    Talanto,
    Himalayas,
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
            Self::Talanto => "talanto",
            Self::Himalayas => "himalayas",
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
            Self::Talanto => host == Some("talanto.work"),
            Self::Himalayas => crate::job_boards::is_himalayas_card(url),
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
            "talanto" => Ok(Self::Talanto),
            "himalayas" => Ok(Self::Himalayas),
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
    pub(crate) catalog_cursor: String,
    revision: i64,
}

// Dates can arrive while a posting is awaiting review. Keep the extra days
// local to the queue, so neither the IPC draft nor the application payload changes.
#[derive(Deserialize, Serialize)]
struct QueuedPost {
    #[serde(
        default,
        rename = "previousPublicationDays",
        skip_serializing_if = "Vec::is_empty"
    )]
    previous: Vec<String>,
    #[serde(flatten)]
    draft: Draft,
}

pub(super) fn queued_draft(json: &str) -> Result<Draft> {
    Ok(serde_json::from_str::<QueuedPost>(json)?.draft)
}

pub(super) fn record_pending_days(tx: &Transaction<'_>, id: i64, url: &str) -> Result<()> {
    if url.is_empty() {
        return Ok(());
    }
    // The same URL can be pending in more than one search. Probe the unique
    // (search_id, url) index, including for an older preview open in the UI.
    let mut query = tx.prepare_cached(
        "SELECT json_extract(p.draft, '$.publishedAt'), json_extract(p.draft, '$.previousPublicationDays')
         FROM vacancy_search s CROSS JOIN vacancy_search_post p
         WHERE p.search_id=s.id AND p.url=?1 AND p.draft IS NOT NULL",
    )?;
    let mut rows = query.query([url])?;
    let mut days = HashSet::new();
    while let Some(row) = rows.next()? {
        days.extend(row.get::<_, Option<String>>(0)?);
        if let Some(previous) = row.get::<_, Option<String>>(1)? {
            days.extend(serde_json::from_str::<Vec<String>>(&previous)?);
        }
    }
    for day in days {
        super::publications::record(tx, id, Some(url), Some(&day), None)?;
    }
    Ok(())
}

fn search_sql(predicate: &str) -> String {
    format!(
        "SELECT s.id,s.input,s.interval_minutes,s.result_limit,s.enabled,
                CASE WHEN s.enabled=1 THEN MAX(s.next_at,c.blocked_until) ELSE s.next_at END,
                s.last_error,
                (SELECT count(*) FROM vacancy_search_post p WHERE p.search_id=s.id AND p.draft IS NOT NULL AND {NOT_IMPORTED})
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
                  enabled=?6,next_at=?7,last_error=NULL,revision=revision+1,
                  catalog_cursor=CASE WHEN input=?2 THEN catalog_cursor ELSE '' END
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
            "SELECT s.provider,s.input,s.result_limit,s.revision,s.filter,s.catalog_cursor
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
                    catalog_cursor: row.get(5)?,
                })
            },
        )
        .optional()?;
    if let Some(claim) = &mut saved {
        let history_limit = match claim.provider {
            Provider::Geekjob | Provider::Talanto | Provider::Himalayas => Some(KNOWN_LIMIT as i64),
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
         SET next_at=?1+interval_minutes*60,last_error=?2,revision=revision+1,catalog_cursor=?5,
             enabled=CASE WHEN ?6 THEN 0 ELSE enabled END
         WHERE id=?3 AND revision=?4",
        params![
            base_time,
            error,
            claim.id,
            claim.revision,
            claim.catalog_cursor,
            claim.provider == Provider::Hh && error == Some(crate::headhunter::CAPTCHA)
        ],
    )? == 0
    {
        return Ok(None);
    }
    {
        let mut insert = tx.prepare(
            "INSERT INTO vacancy_search_post(search_id,url,draft) VALUES(?1,?2,?3)
             ON CONFLICT(search_id,url) DO NOTHING",
        )?;
        let mut previous = tx.prepare(
            "SELECT draft FROM vacancy_search_post WHERE search_id=?1 AND url=?2
             AND draft IS NOT NULL AND json_extract(draft,'$.publishedAt') IS NOT ?3",
        )?;
        let mut update = tx.prepare(
            "UPDATE vacancy_search_post SET draft=?3 WHERE search_id=?1 AND url=?2 AND draft IS NOT NULL",
        )?;
        let mut observed = tx.prepare(
            "SELECT EXISTS(SELECT 1 FROM vacancy_publication WHERE source=?1 AND day=?2 AND confirmed=1)",
        )?;
        for draft in rows.iter().rev() {
            if draft.title.trim().is_empty()
                || !Url::parse(&draft.url).is_ok_and(|url| claim.provider.accepts_url(&url))
            {
                return Err(
                    "Некорректная карточка источника. / Invalid posting from the source.".into(),
                );
            }
            let known = claim.known.contains(&draft.url);
            let day = draft
                .published_at
                .as_deref()
                .and_then(super::publications::date);
            if known
                && let Some(day) = &day
                && observed.query_row(params![draft.url, day], |row| row.get::<_, bool>(0))?
            {
                continue;
            }
            super::publications::observe_known(&tx, draft)?;
            if !known
                && insert.execute(params![claim.id, draft.url, serde_json::to_string(draft)?])? != 0
            {
                continue;
            }
            if let Some(day) = day
                && let Some(json) = previous
                    .query_row(params![claim.id, draft.url, day], |row| {
                        row.get::<_, String>(0)
                    })
                    .optional()?
            {
                let mut post: QueuedPost = serde_json::from_str(&json)?;
                if post.previous.contains(&day) {
                    continue;
                }
                if let Some(old) = post.draft.published_at.replace(day) {
                    post.previous.push(old);
                }
                update.execute(params![claim.id, draft.url, serde_json::to_string(&post)?])?;
            }
        }
    }
    let saved = search(&tx, claim.id)?;
    tx.commit()?;
    Ok(Some(saved))
}

pub(crate) fn inbox(conn: &Connection, id: i64) -> Result<Vec<Draft>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT p.draft FROM vacancy_search_post p WHERE p.search_id=?1 AND p.draft IS NOT NULL AND {NOT_IMPORTED}
         ORDER BY p.id DESC LIMIT ?2"
    ))?;
    stmt.query_map(params![id, INBOX_LIMIT], |row| row.get::<_, String>(0))?
        .map(|draft| queued_draft(&draft?))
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
