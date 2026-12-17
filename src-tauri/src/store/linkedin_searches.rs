use super::catalog::NOT_IMPORTED;
use super::{Result, intake::Draft};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

const NOT_FOUND: &str = "Поиск LinkedIn не найден. / LinkedIn search not found.";
const CHECKPOINT_LIMIT: usize = 200;
const INBOX_LIMIT: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum LinkedinMode {
    #[default]
    Public,
    Account,
    Recommendations,
}

impl LinkedinMode {
    fn key(self) -> &'static str {
        match self {
            Self::Public => "public",
            Self::Account => "account",
            Self::Recommendations => "recommendations",
        }
    }
}

impl rusqlite::types::FromSql for LinkedinMode {
    fn column_result(value: rusqlite::types::ValueRef<'_>) -> rusqlite::types::FromSqlResult<Self> {
        match value.as_str()? {
            "public" => Ok(Self::Public),
            "account" => Ok(Self::Account),
            "recommendations" => Ok(Self::Recommendations),
            _ => Err(rusqlite::types::FromSqlError::InvalidType),
        }
    }
}

pub(crate) fn mode(conn: &Connection, id: i64) -> Result<LinkedinMode> {
    conn.query_row(
        "SELECT linkedin_mode FROM linkedin_search WHERE id=?1",
        [id],
        |row| row.get(0),
    )
    .optional()?
    .ok_or_else(|| NOT_FOUND.into())
}

pub(super) fn require_connection(conn: &Connection, mode: LinkedinMode) -> Result<()> {
    if mode != LinkedinMode::Public
        && !conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM linkedin_connection
          WHERE singleton=1 AND needs_login=0 AND trim(profile)<>'')",
            [],
            |row| row.get::<_, bool>(0),
        )?
    {
        return Err(crate::linkedin_browser::LOGIN.into());
    }
    Ok(())
}

fn list_query() -> String {
    format!("SELECT s.id,s.input,s.interval_minutes,s.result_limit,s.enabled,
    CASE WHEN s.enabled=1 THEN MAX(s.next_at,c.blocked_until) ELSE s.next_at END,s.last_error,
    (SELECT count(*) FROM linkedin_search_post p WHERE p.search_id=s.id AND p.dismissed=0 AND {NOT_IMPORTED}),
    s.linkedin_mode
    FROM linkedin_search s CROSS JOIN linkedin_cooldown c")
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Search {
    pub(crate) linkedin_mode: LinkedinMode,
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
    pub(crate) linkedin_mode: LinkedinMode,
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
        linkedin_mode: row.get(8)?,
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

#[cfg(test)]
pub(crate) fn save(
    conn: &Connection,
    id: Option<i64>,
    input: &str,
    interval_minutes: i64,
    limit: u32,
    enabled: bool,
    now: i64,
) -> Result<Search> {
    save_with_mode(conn, id, input, interval_minutes, limit, enabled, now, None)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn save_with_mode(
    conn: &Connection,
    id: Option<i64>,
    input: &str,
    interval_minutes: i64,
    limit: u32,
    enabled: bool,
    now: i64,
    requested: Option<LinkedinMode>,
) -> Result<Search> {
    let input = input.trim();
    let previous = id
        .map(|id| -> Result<_> {
            conn.query_row(
                "SELECT linkedin_mode,input FROM linkedin_search WHERE id=?1",
                [id],
                |row| Ok((row.get::<_, LinkedinMode>(0)?, row.get::<_, String>(1)?)),
            )
            .optional()?
            .ok_or_else(|| NOT_FOUND.into())
        })
        .transpose()?;
    let mode = requested
        .or_else(|| previous.as_ref().map(|(mode, _)| *mode))
        .unwrap_or_default();
    let recommendations = mode == LinkedinMode::Recommendations;
    // Only legacy public searches support replacing the query in place.
    if let Some((old, query)) = previous
        && ((old == LinkedinMode::Recommendations) != recommendations
            || (query != input && (old != LinkedinMode::Public || mode != LinkedinMode::Public)))
    {
        return Err("Создайте новый источник для другого запроса. / Add a new source for a different query.".into());
    }
    if recommendations {
        if !input.is_empty() {
            return Err("Оставьте запрос пустым для рекомендаций LinkedIn. / Leave the query empty for LinkedIn recommendations.".into());
        }
    } else {
        crate::linkedin::search_url(input, limit)?;
    }
    if enabled {
        require_connection(conn, mode)?;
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
                   linkedin_mode=?7,stopped=CASE WHEN ?5 THEN 0 ELSE stopped END,
                   next_at=CASE WHEN input<>?2 OR linkedin_mode<>?7 OR interval_minutes<>?3 OR enabled<>?5 OR (?5 AND stopped=1) THEN ?6 ELSE next_at END,
                   last_error=CASE WHEN input<>?2 OR linkedin_mode<>?7 OR (?5 AND enabled=0 AND ?7<>'public') THEN NULL ELSE last_error END,
                   checkpoint=CASE WHEN input<>?2 OR linkedin_mode<>?7 THEN '[]' ELSE checkpoint END,
                   staged=CASE WHEN input<>?2 OR linkedin_mode<>?7 THEN '[]' ELSE staged END,
                   revision=revision+1
                 WHERE id=?1 AND (input<>?2 OR linkedin_mode<>?7 OR interval_minutes<>?3 OR result_limit<>?4 OR enabled<>?5 OR (?5 AND stopped=1))",
                params![id, input, interval_minutes, limit, enabled, next_at, mode.key()],
            )?;
            id
        }
        None => {
            conn.execute(
                "INSERT INTO linkedin_search(input,interval_minutes,result_limit,enabled,next_at,linkedin_mode)
                 VALUES(?1,?2,?3,?4,?5,?6)",
                params![input, interval_minutes, limit, enabled, next_at, mode.key()],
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
            "SELECT s.input,s.result_limit,s.revision,s.checkpoint,s.staged,s.linkedin_mode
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
                    row.get(5)?,
                ))
            },
        )
        .optional()?;
    entry
        .map(
            |(input, limit, revision, checkpoint, staged, linkedin_mode)| {
                let checkpoint_order: Vec<String> = serde_json::from_str(&checkpoint)?;
                let staged_order: Vec<String> = serde_json::from_str(&staged)?;
                Ok(Claim {
                    linkedin_mode,
                    id,
                    input,
                    limit,
                    revision,
                    checkpoint: checkpoint_order.iter().cloned().collect(),
                    staged: staged_order.iter().cloned().collect(),
                    checkpoint_order,
                    staged_order,
                })
            },
        )
        .transpose()
}

pub(crate) fn blocked_until(conn: &Connection) -> Result<i64> {
    Ok(conn.query_row(
        "SELECT blocked_until FROM linkedin_cooldown WHERE id=1",
        [],
        |row| row.get(0),
    )?)
}

pub(crate) fn rate_limit_streak(conn: &Connection) -> Result<usize> {
    Ok(conn.query_row(
        "SELECT rate_limit_streak FROM linkedin_cooldown WHERE id=1",
        [],
        |row| row.get(0),
    )?)
}

pub(crate) fn reset_rate_limit_streak(conn: &Connection) -> Result<()> {
    conn.execute(
        "UPDATE linkedin_cooldown SET rate_limit_streak=0 WHERE id=1 AND rate_limit_streak<>0",
        [],
    )?;
    Ok(())
}

pub(crate) fn block_until(conn: &Connection, unix_seconds: i64) -> Result<i64> {
    Ok(conn.query_row(
        "UPDATE linkedin_cooldown SET blocked_until=MAX(blocked_until,?1),
           rate_limit_streak=MIN(rate_limit_streak+1,5)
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
            let Ok(cached) = serde_json::from_str::<Draft>(&draft) else {
                continue;
            };
            if cached.url != row.url {
                continue;
            }
            cached.description
        } else {
            continue;
        };
        if !description.trim().is_empty() {
            row.description = description;
        }
    }
    Ok(())
}

#[derive(Clone)]
pub(crate) struct Detail {
    pub(crate) linkedin_mode: LinkedinMode,
    pub(crate) search_id: i64,
    pub(crate) draft: Draft,
    post_id: i64,
    revision: i64,
    attempted_at: Option<i64>,
    detail_order: i64,
}

pub(crate) fn defer_rate_limited_detail(
    conn: &mut Connection,
    detail: &Detail,
    until: i64,
) -> Result<()> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    // The limit applies even if the original search disappeared during the request.
    block_until(&tx, until)?;
    tx.execute(
        "UPDATE linkedin_search_post
         SET detail_order=(SELECT MAX(detail_order)+1 FROM linkedin_search_post)
         WHERE url=?1 AND has_description=0 AND dismissed=0",
        [&detail.draft.url],
    )?;
    tx.commit()?;
    Ok(())
}

// Search discovery and description downloads have different clocks. Neither
// choosing nor completing a detail changes the search checkpoint or next_at.
fn eligible_details() -> String {
    format!(
        "FROM linkedin_search_post p JOIN linkedin_search s ON s.id=p.search_id
         WHERE s.enabled=1 AND s.stopped=0 AND p.dismissed=0 AND p.has_description=0
         AND (p.attempted_at IS NULL OR p.attempted_at+s.interval_minutes*60<=?1)
         AND NOT EXISTS(SELECT 1 FROM linkedin_inbox_state i WHERE i.url=p.url AND i.status='hidden')
         AND {NOT_IMPORTED}"
    )
}

pub(crate) fn resume_details_first(conn: &Connection, now: i64) -> Result<bool> {
    let until = blocked_until(conn)?;
    Ok(until > 0 && until <= now && next_detail(conn, now)?.is_some())
}

// Called by the worker while holding the shared request lock. Consume only
// expired cooldowns, so the next scheduled search gets its turn as well.
pub(crate) fn take_detail(conn: &Connection, now: i64) -> Result<Option<Detail>> {
    take_eligible_detail(conn, now, false)
}

pub(crate) fn take_public_detail(conn: &Connection, now: i64) -> Result<Option<Detail>> {
    take_eligible_detail(conn, now, true)
}

fn take_eligible_detail(conn: &Connection, now: i64, public_only: bool) -> Result<Option<Detail>> {
    let detail = next_eligible_detail(conn, now, public_only)?;
    if detail.is_some() && blocked_until(conn)? > 0 {
        conn.execute(
            "UPDATE linkedin_cooldown SET blocked_until=0 WHERE id=1 AND blocked_until<=?1",
            [now],
        )?;
    }
    Ok(detail)
}

pub(crate) fn next_detail(conn: &Connection, now: i64) -> Result<Option<Detail>> {
    next_eligible_detail(conn, now, false)
}

fn next_eligible_detail(conn: &Connection, now: i64, public_only: bool) -> Result<Option<Detail>> {
    if blocked_until(conn)? > now {
        return Ok(None);
    }
    // A deferred URL stays ahead of jobs discovered after the deferral.
    let mut stmt = conn.prepare(&format!(
        "SELECT p.id,p.search_id,p.url,p.draft,s.revision,p.attempted_at,p.detail_order,s.linkedin_mode {}
         AND (NOT ?2 OR s.linkedin_mode='public')
         ORDER BY p.detail_order,p.id",
        eligible_details()
    ))?;
    let mut rows = stmt.query(params![now, public_only])?;
    while let Some(row) = rows.next()? {
        let url: String = row.get(2)?;
        let encoded: String = row.get(3)?;
        // A damaged local draft must not prevent processing later jobs.
        let Ok(mut draft) = serde_json::from_str::<Draft>(&encoded) else {
            continue;
        };
        if draft.title.trim().is_empty()
            || url != draft.url
            || !crate::linkedin::is_canonical_posting(&url)
        {
            continue;
        }
        reuse_descriptions(conn, std::slice::from_mut(&mut draft))?;
        return Ok(Some(Detail {
            post_id: row.get(0)?,
            search_id: row.get(1)?,
            draft,
            revision: row.get(4)?,
            attempted_at: row.get(5)?,
            detail_order: row.get(6)?,
            linkedin_mode: row.get(7)?,
        }));
    }
    Ok(None)
}

pub(crate) fn detail_active(conn: &Connection, detail: &Detail, now: i64) -> Result<bool> {
    if blocked_until(conn)? > now {
        return Ok(false);
    }
    Ok(conn.query_row(
        &format!(
            "SELECT EXISTS(SELECT 1 {} AND p.id=?2 AND p.search_id=?3 AND p.url=?4
             AND s.revision=?5 AND p.attempted_at IS ?6 AND p.detail_order=?7)",
            eligible_details()
        ),
        params![
            now,
            detail.post_id,
            detail.search_id,
            detail.draft.url,
            detail.revision,
            detail.attempted_at,
            detail.detail_order
        ],
        |row| row.get(0),
    )?)
}

// A verification page is not a failed description. Keep the posting eligible
// for the user's next run, and ignore stale responses after an edit or stop.
pub(crate) fn pause_for_captcha(
    conn: &mut Connection,
    detail: &Detail,
    now: i64,
    retry_at: Option<i64>,
) -> Result<bool> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let active = detail_active(&tx, detail, now)?;
    if active {
        tx.execute(
            "UPDATE linkedin_search SET enabled=0,last_error=?2,revision=revision+1 WHERE id=?1",
            params![detail.search_id, crate::linkedin::CAPTCHA],
        )?;
    }
    // The provider deadline still applies if the source was removed in flight.
    if let Some(until) = retry_at {
        block_until(&tx, until)?;
    }
    tx.commit()?;
    Ok(active)
}

pub(crate) fn pause_for_login(conn: &Connection, id: i64, error: &str) -> Result<()> {
    conn.execute(
        "UPDATE linkedin_search SET enabled=0,last_error=?2,revision=revision+1
         WHERE id=?1 AND linkedin_mode<>'public'",
        params![id, error],
    )?;
    Ok(())
}

pub(crate) fn pause_detail_for_login(
    conn: &mut Connection,
    detail: &Detail,
    now: i64,
    error: &str,
) -> Result<bool> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if detail.linkedin_mode == LinkedinMode::Public || !detail_active(&tx, detail, now)? {
        return Ok(false);
    }
    pause_for_login(&tx, detail.search_id, error)?;
    tx.commit()?;
    Ok(true)
}

pub(crate) fn finish_detail(conn: &mut Connection, detail: &Detail, now: i64) -> Result<bool> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if !detail_active(&tx, detail, now)? {
        return Ok(false);
    }
    let draft = &detail.draft;
    if draft.description.trim().is_empty() {
        // A failed public lookup can still succeed through the connected account.
        // A 429 is handled separately: never mark the interrupted URL attempted.
        tx.execute(
            &format!(
                "UPDATE linkedin_search_post SET attempted_at=?1,
                      detail_order=(SELECT MAX(detail_order)+1 FROM linkedin_search_post)
                      WHERE id IN (SELECT p.id {} AND p.url=?2 AND (s.linkedin_mode='public')=?3)",
                eligible_details()
            ),
            params![now, draft.url, detail.linkedin_mode == LinkedinMode::Public],
        )?;
    } else {
        super::publications::observe_known(&tx, draft)?;
        tx.execute(
            "UPDATE linkedin_search_post SET draft=?2,has_description=1,attempted_at=NULL WHERE id=?1",
            params![detail.post_id, serde_json::to_string(draft)?],
        )?;
    }
    tx.commit()?;
    Ok(true)
}

#[cfg(test)]
pub(crate) fn pending_descriptions(conn: &Connection, id: i64, limit: u32) -> Result<Vec<Draft>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT p.draft FROM linkedin_search_post p WHERE p.search_id=?1
         AND p.dismissed=0 AND p.has_description=0 AND {NOT_IMPORTED}
         ORDER BY p.detail_order,p.id LIMIT ?2"
    ))?;
    stmt.query_map(params![id, limit], |row| row.get::<_, String>(0))?
        .map(|draft| Ok(serde_json::from_str(&draft?)?))
        .collect()
}

pub(crate) struct Scan<'a> {
    pub(crate) rows: &'a [Draft],
    pub(crate) observed: &'a [Draft],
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
        complete,
        error,
    }: Scan<'_>,
) -> Result<Option<ScanResult>> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let pause = error == Some(crate::linkedin::CAPTCHA)
        || (claim.linkedin_mode != LinkedinMode::Public
            && error == Some(crate::linkedin_browser::LOGIN));
    if tx.execute(
        "UPDATE linkedin_search SET next_at=?1+interval_minutes*60,last_error=?2,revision=revision+1,
            enabled=CASE WHEN ?5 THEN 0 ELSE enabled END
         WHERE id=?3 AND revision=?4",
        params![now, error, claim.id, claim.revision, pause],
    )? == 0
    {
        return Ok(None);
    }
    for row in observed {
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
