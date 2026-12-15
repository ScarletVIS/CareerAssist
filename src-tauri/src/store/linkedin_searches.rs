use super::catalog::NOT_IMPORTED;
use super::{Result, intake::Draft};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::Serialize;
use std::collections::HashSet;

const NOT_FOUND: &str = "Поиск LinkedIn не найден. / LinkedIn search not found.";
const CHECKPOINT_LIMIT: usize = 200;
const INBOX_LIMIT: usize = 100;

fn list_query() -> String {
    format!("SELECT s.id,s.input,s.interval_minutes,s.result_limit,s.enabled,
    CASE WHEN s.enabled=1 THEN MAX(s.next_at,c.blocked_until) ELSE s.next_at END,s.last_error,
    (SELECT count(*) FROM linkedin_search_post p WHERE p.search_id=s.id AND p.dismissed=0 AND {NOT_IMPORTED})
    FROM linkedin_search s CROSS JOIN linkedin_cooldown c")
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Search {
    id: i64,
    input: String,
    interval_minutes: i64,
    limit: u32,
    enabled: bool,
    next_at: i64,
    last_error: Option<String>,
    pending: i64,
}

pub(crate) struct Claim {
    pub(crate) id: i64,
    pub(crate) input: String,
    pub(crate) limit: u32,
    pub(crate) checkpoint: HashSet<String>,
    pub(crate) staged: HashSet<String>,
    revision: i64,
    checkpoint_order: Vec<String>,
    staged_order: Vec<String>,
}

pub(super) fn last_check_error(error: Option<String>) -> Option<String> {
    // Older builds saved this countdown after blocking a manual check before it made a request.
    error
        .filter(|message| !message.starts_with("LinkedIn ответил HTTP 429. Повтор возможен через "))
}

fn read_search(row: &rusqlite::Row<'_>) -> rusqlite::Result<Search> {
    Ok(Search {
        id: row.get(0)?,
        input: row.get(1)?,
        interval_minutes: row.get(2)?,
        limit: row.get(3)?,
        enabled: row.get(4)?,
        next_at: row.get(5)?,
        last_error: last_check_error(row.get(6)?),
        pending: row.get(7)?,
    })
}

fn search(conn: &Connection, id: i64) -> Result<Search> {
    conn.query_row(
        &format!("{} WHERE s.id=?1", list_query()),
        [id],
        read_search,
    )
    .optional()?
    .ok_or_else(|| NOT_FOUND.into())
}

pub(crate) fn list(conn: &Connection) -> Result<Vec<Search>> {
    let mut stmt = conn.prepare(&format!("{} ORDER BY s.id", list_query()))?;
    Ok(stmt
        .query_map([], read_search)?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

pub(crate) fn save(
    conn: &Connection,
    id: Option<i64>,
    input: &str,
    interval_minutes: i64,
    limit: u32,
    enabled: bool,
    now: i64,
) -> Result<Search> {
    let input = input.trim();
    if input.is_empty() || input.len() > 4096 || input.chars().any(char::is_control) {
        return Err("Введите запрос LinkedIn. / Enter a LinkedIn search query.".into());
    }
    if !(30..=10_080).contains(&interval_minutes) {
        return Err("Укажите интервал от 30 минут до 7 суток. / Enter an interval from 30 minutes to 7 days.".into());
    }
    if !(1..=100).contains(&limit) {
        return Err("Выберите от 1 до 100 вакансий. / Select 1 to 100 vacancies.".into());
    }
    let next_at = now.saturating_add(interval_minutes * 60);
    let id = match id {
        Some(id) => {
            conn.execute(
                "UPDATE linkedin_search SET input=?2,interval_minutes=?3,result_limit=?4,enabled=?5,
                   next_at=CASE WHEN input<>?2 OR interval_minutes<>?3 OR enabled<>?5 THEN ?6 ELSE next_at END,
                   last_error=CASE WHEN input<>?2 THEN NULL ELSE last_error END,
                   checkpoint=CASE WHEN input<>?2 THEN '[]' ELSE checkpoint END,
                   staged=CASE WHEN input<>?2 THEN '[]' ELSE staged END,
                   revision=revision+1
                 WHERE id=?1 AND (input<>?2 OR interval_minutes<>?3 OR result_limit<>?4 OR enabled<>?5)",
                params![id, input, interval_minutes, limit, enabled, next_at],
            )?;
            id
        }
        None => {
            conn.execute(
                "INSERT INTO linkedin_search(input,interval_minutes,result_limit,enabled,next_at)
                 VALUES(?1,?2,?3,?4,?5)",
                params![input, interval_minutes, limit, enabled, next_at],
            )?;
            conn.last_insert_rowid()
        }
    };
    search(conn, id)
}

pub(crate) fn remove(conn: &Connection, id: i64) -> Result<()> {
    conn.execute("DELETE FROM linkedin_search WHERE id=?1", [id])?;
    Ok(())
}

#[cfg(test)]
pub(crate) fn due(conn: &Connection, now: i64) -> Result<Vec<i64>> {
    let mut stmt = conn.prepare(
        "SELECT s.id FROM linkedin_search s CROSS JOIN linkedin_cooldown c
         WHERE s.enabled=1 AND s.next_at<=?1 AND c.blocked_until<=?1 ORDER BY s.next_at,s.id",
    )?;
    Ok(stmt
        .query_map([now], |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

pub(crate) fn claim(conn: &Connection, id: i64, now: i64, manual: bool) -> Result<Option<Claim>> {
    let entry = conn
        .query_row(
            "SELECT s.input,s.result_limit,s.revision,s.checkpoint,s.staged
             FROM linkedin_search s CROSS JOIN linkedin_cooldown c
             WHERE s.id=?1 AND (?3 OR (s.enabled=1 AND s.next_at<=?2 AND c.blocked_until<=?2))",
            params![id, now, manual],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                ))
            },
        )
        .optional()?;
    entry
        .map(|(input, limit, revision, checkpoint, staged)| {
            let checkpoint_order: Vec<String> = serde_json::from_str(&checkpoint)?;
            let staged_order: Vec<String> = serde_json::from_str(&staged)?;
            Ok(Claim {
                id,
                input,
                limit,
                revision,
                checkpoint: checkpoint_order.iter().cloned().collect(),
                staged: staged_order.iter().cloned().collect(),
                checkpoint_order,
                staged_order,
            })
        })
        .transpose()
}

#[cfg(test)]
pub(crate) fn blocked_until(conn: &Connection) -> Result<i64> {
    Ok(conn.query_row(
        "SELECT blocked_until FROM linkedin_cooldown WHERE id=1",
        [],
        |row| row.get(0),
    )?)
}

pub(crate) fn block_until(conn: &Connection, unix_seconds: i64) -> Result<i64> {
    Ok(conn.query_row(
        "UPDATE linkedin_cooldown SET blocked_until=MAX(blocked_until,?1)
         WHERE id=1 RETURNING blocked_until",
        [unix_seconds],
        |row| row.get(0),
    )?)
}

pub(crate) fn reuse_descriptions(conn: &Connection, rows: &mut [Draft]) -> Result<()> {
    let mut saved = conn.prepare(
        "SELECT description, CASE WHEN reviewed_url IS NULL OR reviewed_url=url
            THEN reviewed_description END
         FROM vacancy_intake WHERE url<>'' AND url=?1",
    )?;
    let mut queued = conn.prepare(
        "SELECT draft FROM linkedin_search_post
         WHERE search_id IN (SELECT id FROM linkedin_search) AND url=?1 AND has_description=1
         ORDER BY id DESC LIMIT 1",
    )?;
    for row in rows {
        if !row.description.trim().is_empty() || !crate::linkedin::is_canonical_posting(&row.url) {
            continue;
        }
        let source = saved
            .query_row([&row.url], |entry| {
                Ok((
                    entry.get::<_, String>(0)?,
                    entry.get::<_, Option<String>>(1)?,
                ))
            })
            .optional()?
            .and_then(|(description, reviewed)| {
                if description.trim().is_empty() {
                    reviewed
                } else {
                    Some(description)
                }
            });
        let description = if let Some(text) = source.filter(|text| !text.trim().is_empty()) {
            text
        } else if let Some(draft) = queued
            .query_row([&row.url], |entry| entry.get::<_, String>(0))
            .optional()?
        {
            serde_json::from_str::<Draft>(&draft)?.description
        } else {
            continue;
        };
        if !description.trim().is_empty() {
            row.description = description;
        }
    }
    Ok(())
}

pub(crate) fn pending_descriptions(conn: &Connection, id: i64, limit: u32) -> Result<Vec<Draft>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT p.draft FROM linkedin_search_post p WHERE p.search_id=?1
         AND p.dismissed=0 AND p.has_description=0 AND {NOT_IMPORTED}
         ORDER BY p.attempted_at,p.id LIMIT ?2"
    ))?;
    stmt.query_map(params![id, limit], |row| row.get::<_, String>(0))?
        .map(|draft| Ok(serde_json::from_str(&draft?)?))
        .collect()
}

pub(crate) struct Scan<'a> {
    pub(crate) rows: &'a [Draft],
    pub(crate) observed: &'a [Draft],
    pub(crate) detail_attempts: &'a [Draft],
    pub(crate) complete: bool,
    pub(crate) error: Option<&'a str>,
}

pub(crate) struct ScanResult {
    pub(crate) search: Search,
    pub(crate) new_urls: Vec<String>,
}

#[cfg(test)]
pub(crate) fn finish(
    conn: &mut Connection,
    claim: &Claim,
    now: i64,
    rows: &[Draft],
    complete: bool,
    error: Option<&str>,
) -> Result<Option<Search>> {
    finish_scan(
        conn,
        claim,
        now,
        Scan {
            rows,
            observed: &[],
            detail_attempts: &[],
            complete,
            error,
        },
    )
    .map(|result| result.map(|result| result.search))
}

pub(crate) fn finish_scan(
    conn: &mut Connection,
    claim: &Claim,
    now: i64,
    Scan {
        rows,
        observed,
        detail_attempts,
        complete,
        error,
    }: Scan<'_>,
) -> Result<Option<ScanResult>> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if tx.execute(
        "UPDATE linkedin_search SET next_at=?1+interval_minutes*60,last_error=?2,revision=revision+1
         WHERE id=?3 AND revision=?4",
        params![now, error, claim.id, claim.revision],
    )? == 0
    {
        return Ok(None);
    }
    for row in observed.iter().chain(detail_attempts) {
        super::publications::observe_known(&tx, row)?;
    }
    let mut new_urls = Vec::new();
    for draft in rows.iter().rev() {
        let canonical = draft
            .url
            .strip_prefix("https://www.linkedin.com/jobs/view/")
            .is_some_and(|id| {
                !id.is_empty() && id.len() <= 20 && id.bytes().all(|ch| ch.is_ascii_digit())
            });
        if !canonical || draft.title.trim().is_empty() {
            return Err("Некорректная карточка LinkedIn. / Invalid LinkedIn posting.".into());
        }
        super::publications::observe_known(&tx, draft)?;
        let description = !draft.description.trim().is_empty();
        let encoded = serde_json::to_string(draft)?;
        let inserted = tx.execute(
            "INSERT INTO linkedin_search_post(search_id,url,has_description,draft) VALUES(?1,?2,?3,?4)
             ON CONFLICT(search_id,url) DO NOTHING",
            params![claim.id, draft.url, description, encoded],
        )?;
        if inserted != 0 {
            new_urls.push(draft.url.clone());
        } else if description {
            tx.execute(
                "UPDATE linkedin_search_post SET draft=?3,has_description=1
                 WHERE search_id=?1 AND url=?2 AND has_description=0",
                params![claim.id, draft.url, encoded],
            )?;
        }
    }
    for draft in detail_attempts {
        let updated = (!draft.description.trim().is_empty())
            .then(|| serde_json::to_string(draft))
            .transpose()?;
        tx.execute(
            &format!("UPDATE linkedin_search_post AS p SET draft=COALESCE(?3,draft),
             has_description=(?3 IS NOT NULL), attempted_at=CASE WHEN ?3 IS NULL THEN ?4 END
             WHERE p.search_id=?1 AND p.url=?2 AND p.has_description=0 AND p.dismissed=0 AND {NOT_IMPORTED}"),
            params![claim.id, draft.url, updated, now],
        )?;
    }
    if !rows.is_empty() || complete && !claim.staged_order.is_empty() {
        let mut seen = HashSet::new();
        let discovered = claim
            .staged_order
            .iter()
            .map(String::as_str)
            .chain(rows.iter().map(|row| row.url.as_str()));
        if complete {
            let checkpoint: Vec<_> = discovered
                .chain(claim.checkpoint_order.iter().map(String::as_str))
                .filter(|url| seen.insert(*url))
                .take(CHECKPOINT_LIMIT)
                .collect();
            tx.execute(
                "UPDATE linkedin_search SET checkpoint=?1,staged='[]' WHERE id=?2",
                params![serde_json::to_string(&checkpoint)?, claim.id],
            )?;
        } else {
            let staged: Vec<_> = discovered
                .filter(|url| !claim.checkpoint.contains(*url) && seen.insert(*url))
                .collect();
            tx.execute(
                "UPDATE linkedin_search SET staged=?1 WHERE id=?2",
                params![serde_json::to_string(&staged)?, claim.id],
            )?;
        }
    }
    let search = search(&tx, claim.id)?;
    tx.commit()?;
    Ok(Some(ScanResult { search, new_urls }))
}

pub(crate) fn count_reviewable(conn: &Connection, id: i64, urls: &[String]) -> Result<usize> {
    let mut statement = conn.prepare(&format!(
        "SELECT EXISTS(SELECT 1 FROM linkedin_search_post p
         WHERE p.search_id=?1 AND p.url=?2 AND p.dismissed=0 AND {NOT_IMPORTED})"
    ))?;
    let mut count = 0;
    for url in urls {
        count += statement.query_row(params![id, url], |row| row.get::<_, usize>(0))?;
    }
    Ok(count)
}

pub(crate) fn inbox(conn: &Connection, id: i64) -> Result<Vec<Draft>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT p.draft FROM linkedin_search_post p WHERE p.search_id=?1 AND p.dismissed=0
         AND {NOT_IMPORTED} ORDER BY p.id DESC LIMIT ?2"
    ))?;
    stmt.query_map(params![id, INBOX_LIMIT], |row| row.get::<_, String>(0))?
        .map(|draft| Ok(serde_json::from_str(&draft?)?))
        .collect()
}

pub(crate) fn dismiss(conn: &mut Connection, id: i64, urls: &[String]) -> Result<()> {
    if urls.len() > INBOX_LIMIT {
        return Err(
            "Выберите до 100 вакансий LinkedIn. / Select up to 100 LinkedIn postings.".into(),
        );
    }
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    {
        let mut update = tx
            .prepare("UPDATE linkedin_search_post SET dismissed=1 WHERE search_id=?1 AND url=?2")?;
        for url in urls {
            update.execute(params![id, url])?;
        }
    }
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests;
