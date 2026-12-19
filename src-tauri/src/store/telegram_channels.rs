use super::{
    Result,
    intake::{
        self, Draft, Review, canonical_telegram_post, description_identity, find_duplicate,
        remember_duplicate_link,
    },
};
use crate::{
    catalog_identity,
    telegram::{canonical_public_post, channel_name, details::posting_key},
};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

const NOT_FOUND: &str = "Канал Telegram не найден. / Telegram channel not found.";
const INVALID_POST: &str = "Проверьте ссылку на сообщение канала. / Check the channel post link.";
const STALE_SCAN: &str = "Настройки канала изменились во время проверки. Запустите её снова. / Channel settings changed during the check. Run it again.";
const INVALID_BACKUP: &str =
    "Некорректный список Telegram-каналов в копии. / Invalid Telegram channel list in backup.";
// Control characters were forbidden in saved filters. Older literal phrases
// containing " | " must never expand a search or an automatic application rule.
pub(super) const ALTERNATIVE: &str = "\x1f";

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Channel {
    id: i64,
    pub(crate) channel: String,
    interval_minutes: i64,
    filter: String,
    enabled: bool,
    last_checked: Option<i64>,
    last_error: Option<String>,
    pending: i64,
}

#[derive(Clone, Debug)]
pub(crate) struct Check {
    pub(crate) id: i64,
    revision: i64,
    filter: String,
    pub(crate) channel: String,
}

#[derive(Debug, Default, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ScanResult {
    pub(crate) added: usize,
    pub(crate) existing: usize,
}

fn channel_query() -> String {
    format!(
        "SELECT c.id,c.channel,c.interval_minutes,c.filter,c.enabled,c.last_checked,c.last_error,
            (SELECT COUNT(*) FROM telegram_channel_post p WHERE p.channel_id=c.id AND p.dismissed=0 AND {})
        FROM telegram_channel c",
        super::catalog::NOT_IMPORTED
    )
}

fn read_channel(row: &rusqlite::Row<'_>) -> rusqlite::Result<Channel> {
    Ok(Channel {
        id: row.get(0)?,
        channel: row.get(1)?,
        interval_minutes: row.get(2)?,
        filter: row.get(3)?,
        enabled: row.get(4)?,
        last_checked: row.get(5)?,
        last_error: row.get(6)?,
        pending: row.get(7)?,
    })
}

pub(crate) fn list(conn: &Connection) -> Result<Vec<Channel>> {
    let mut stmt = conn.prepare(&format!("{} ORDER BY c.channel", channel_query()))?;
    Ok(stmt
        .query_map([], read_channel)?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

pub(super) fn check_settings(interval_minutes: i64, filter: &str) -> Result<()> {
    if !(5..=10_080).contains(&interval_minutes) {
        return Err(
            "Укажите интервал от 5 минут до 7 суток. / Enter an interval from 5 minutes to 7 days."
                .into(),
        );
    }
    if filter.contains(ALTERNATIVE) && filter.split(ALTERNATIVE).any(|term| term.trim().is_empty())
    {
        return Err("Укажите непустые фразы для поиска. / Enter non-empty search phrases.".into());
    }
    super::scheduled_sources::validate_filter(&filter.replace(ALTERNATIVE, " | "))
}

pub(crate) fn save(
    conn: &Connection,
    input: &str,
    interval_minutes: i64,
    filter: &str,
    enabled: bool,
) -> Result<Channel> {
    let channel = channel_name(input)?;
    check_settings(interval_minutes, filter)?;
    let filter = filter.trim();
    let changed_id = conn
        .query_row(
            "SELECT id FROM telegram_channel WHERE channel=?1 AND filter<>?2",
            params![channel, filter],
            |row| row.get::<_, i64>(0),
        )
        .optional()?;
    conn.execute(
        "INSERT INTO telegram_channel(channel,interval_minutes,filter,enabled)
         VALUES(?1,?2,?3,?4)
         ON CONFLICT(channel) DO UPDATE SET
         interval_minutes=excluded.interval_minutes, filter=excluded.filter, enabled=excluded.enabled,
         retry_fetch=CASE WHEN telegram_channel.filter<>excluded.filter THEN 0 ELSE retry_fetch END,
         next_at=CASE WHEN telegram_channel.filter<>excluded.filter THEN NULL
                      WHEN retry_fetch=0 AND telegram_channel.interval_minutes<>excluded.interval_minutes
                      THEN last_checked+excluded.interval_minutes*60 ELSE next_at END,
         last_checked=CASE WHEN telegram_channel.filter<>excluded.filter THEN NULL ELSE last_checked END,
         last_error=CASE WHEN telegram_channel.filter<>excluded.filter THEN NULL ELSE last_error END,
         last_run=CASE WHEN telegram_channel.filter<>excluded.filter THEN NULL ELSE last_run END,
         last_found=CASE WHEN telegram_channel.filter<>excluded.filter THEN NULL ELSE last_found END,
         last_added=CASE WHEN telegram_channel.filter<>excluded.filter THEN NULL ELSE last_added END,
         revision=revision+1 WHERE telegram_channel.interval_minutes<>excluded.interval_minutes
             OR telegram_channel.filter<>excluded.filter OR telegram_channel.enabled<>excluded.enabled",
        params![channel, interval_minutes, filter, enabled],
    )?;
    if let Some(id) = changed_id {
        discard_nonmatching_posts(conn, id, filter)?;
    }
    Ok(conn.query_row(
        &format!("{} WHERE c.channel=?1", channel_query()),
        [&channel],
        read_channel,
    )?)
}

pub(crate) fn remove(conn: &Connection, input: &str) -> Result<()> {
    conn.execute(
        "DELETE FROM telegram_channel WHERE channel=?1",
        [channel_name(input)?],
    )?;
    Ok(())
}

// The write transaction and AUTOINCREMENT isolate the newly inserted batch, even
// when existing channels in the selection were skipped by ON CONFLICT.
pub(super) fn spread_first_checks(conn: &Connection, first_id: i64) -> Result<()> {
    conn.execute(
        "WITH batch AS (
             SELECT id,interval_minutes,
                    row_number() OVER (PARTITION BY interval_minutes ORDER BY id)-1 AS position,
                    count(*) OVER (PARTITION BY interval_minutes) AS size
             FROM telegram_channel
             WHERE id>=?1 AND enabled=1 AND stopped=0 AND last_checked IS NULL AND next_at IS NULL
         )
         UPDATE telegram_channel SET next_at=unixepoch()+batch.position*batch.interval_minutes*60/batch.size
         FROM batch WHERE telegram_channel.id=batch.id AND batch.size>=10",
        [first_id],
    )?;
    Ok(())
}

pub(super) const DUE: &str =
    "enabled=1 AND stopped=0 AND (next_at IS NULL OR next_at<=?1 OR last_checked>?1)";

pub(crate) fn due(conn: &Connection, now: i64) -> Result<Vec<String>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT channel FROM telegram_channel WHERE {DUE} ORDER BY next_at,channel"
    ))?;
    Ok(stmt
        .query_map([now], |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

pub(crate) fn begin(
    conn: &Connection,
    channel: &str,
    now: i64,
    force: bool,
) -> Result<Option<Check>> {
    let check = conn
        .query_row(
            &format!(
                "SELECT id,revision,filter FROM telegram_channel WHERE channel=?2 AND (?3 OR ({DUE}))"
            ),
            params![now, channel, force],
            |row| {
                Ok(Check {
                    id: row.get(0)?,
                    revision: row.get(1)?,
                    filter: row.get(2)?,
                    channel: channel.to_owned(),
                })
            },
        )
        .optional()?;
    if force && check.is_none() {
        return Err(NOT_FOUND.into());
    }
    Ok(check)
}

fn post_number(channel: &str, url: &str) -> Result<(String, i64)> {
    let url = canonical_public_post(url).ok_or(INVALID_POST)?;
    let path = url.strip_prefix("https://t.me/").ok_or(INVALID_POST)?;
    let (owner, post) = path.split_once('/').ok_or(INVALID_POST)?;
    if owner != channel {
        return Err(INVALID_POST.into());
    }
    let id = post.parse()?;
    Ok((url, id))
}

/// A single phrase retains the original substring semantics. In a list, short
/// keywords such as Go and QA need word boundaries to avoid unrelated matches.
pub(super) fn matches_filter(description: &str, lowercase_filter: &str) -> bool {
    if lowercase_filter.is_empty() {
        return true;
    }
    let text = crate::telegram::details::visible_text(description).to_lowercase();
    if !lowercase_filter.contains(ALTERNATIVE) {
        return text.contains(lowercase_filter);
    }
    lowercase_filter
        .split(ALTERNATIVE)
        .map(str::trim)
        .any(|term| {
            if term.is_empty() {
                return false;
            }
            if term.chars().count() > 3 {
                return text.contains(term);
            }
            text.match_indices(term).any(|(index, _)| {
                !text[..index].ends_with(char::is_alphanumeric)
                    && !text[index + term.len()..].starts_with(char::is_alphanumeric)
            })
        })
}

fn discard_nonmatching_posts(conn: &Connection, id: i64, filter: &str) -> Result<()> {
    if filter.is_empty() {
        return Ok(());
    }
    let mut queued = conn.prepare(
        "SELECT url,description FROM telegram_channel_post WHERE channel_id=?1 AND dismissed=0",
    )?;
    let mut remove = conn.prepare(
        "DELETE FROM telegram_channel_post WHERE channel_id=?1 AND url=?2 AND dismissed=0",
    )?;
    let filter = filter.to_lowercase();
    let urls = queued.query_map([id], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;
    let urls = urls.collect::<rusqlite::Result<Vec<_>>>()?;
    for (url, description) in urls {
        if !matches_filter(&description, &filter) {
            remove.execute(params![id, url])?;
        }
    }
    Ok(())
}

pub(crate) fn complete(
    conn: &mut Connection,
    check: &Check,
    now: i64,
    outcome: std::result::Result<&[Draft], &str>,
) -> Result<ScanResult> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    record_check(&tx, check, now, outcome.as_ref().err().copied())?;
    let filter = check.filter.to_lowercase();
    let mut counts = ScanResult::default();
    if let Ok(drafts) = outcome {
        for draft in drafts
            .iter()
            .filter(|draft| matches_filter(&draft.description, &filter))
        {
            let (url, post_id) = post_number(&check.channel, &draft.url)?;
            super::publications::observe_known(&tx, draft)?;
            let published_at = draft
                .published_at
                .as_deref()
                .and_then(super::publications::date);
            let body_key = description_identity(&draft.description);
            let admitted: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM telegram_channel_post WHERE channel_id=?1 AND url=?2)",
                params![check.id, url],
                |row| row.get(0),
            )?;
            if admitted {
                if let Some(day) = published_at {
                    tx.execute(
                        "UPDATE telegram_channel_post SET published_at=?3
                         WHERE channel_id=?1 AND url=?2 AND published_at IS NULL",
                        params![check.id, url, day],
                    )?;
                }
                counts.existing += 1;
                continue;
            }
            let repeated_body: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM telegram_channel_post WHERE body_key=?1)",
                [&body_key],
                |row| row.get(0),
            )?;
            let duplicate = find_duplicate(&tx, draft)?;
            if let Some(id) = duplicate {
                remember_duplicate_link(&tx, id, draft)?;
            }
            // Until the first import, the unique body_key belongs to the queued
            // post. Keep its normalized text on hidden copies for resolve_import.
            if repeated_body || duplicate.is_some() {
                let pending_body = if duplicate.is_none() {
                    body_key.as_deref().unwrap_or_default()
                } else {
                    ""
                };
                tx.execute(
                    "INSERT INTO telegram_channel_post(channel_id,url,post_id,title,description,dismissed,published_at)
                     VALUES(?1,?2,?3,'',?4,1,?5)",
                    params![check.id, url, post_id, pending_body, published_at],
                )?;
                counts.existing += 1;
            } else {
                tx.execute(
                    "INSERT INTO telegram_channel_post(channel_id,url,post_id,title,description,body_key,published_at,posting_key)
                     VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
                    params![check.id, url, post_id, draft.title, draft.description, body_key, published_at, posting_key(&draft.description)],
                )?;
                counts.added += 1;
            }
        }
    }
    tx.commit()?;
    Ok(counts)
}

fn record_check(conn: &Connection, check: &Check, now: i64, error: Option<&str>) -> Result<()> {
    let error = error.map(|text| text.chars().take(1000).collect::<String>());
    if conn.execute(
        "UPDATE telegram_channel SET last_checked=?1,last_error=?2,retry_fetch=(?2 IS NOT NULL),
             next_at=?1+CASE WHEN ?2 IS NULL THEN interval_minutes*60 ELSE 300 END
         WHERE id=?3 AND revision=?4",
        params![now, error, check.id, check.revision],
    )? == 0
    {
        return Err(STALE_SCAN.into());
    }
    Ok(())
}

pub(crate) fn record_analysis_error(conn: &Connection, check: &Check, error: &str) -> Result<()> {
    if conn.execute(
        "UPDATE telegram_channel SET last_error=?1 WHERE id=?2 AND revision=?3",
        params![
            error.chars().take(1000).collect::<String>(),
            check.id,
            check.revision
        ],
    )? == 0
    {
        return Err(STALE_SCAN.into());
    }
    Ok(())
}

pub(crate) fn pending_urls(
    conn: &Connection,
    check: &Check,
    limit: Option<usize>,
) -> Result<Vec<String>> {
    if !conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM telegram_channel WHERE id=?1 AND revision=?2)",
        params![check.id, check.revision],
        |row| row.get::<_, bool>(0),
    )? {
        return Err(STALE_SCAN.into());
    }
    let order = if limit.is_some() {
        "p.attempted_at,p.post_id"
    } else {
        "p.post_id DESC"
    };
    let mut stmt = conn.prepare(&format!(
        "SELECT p.url FROM telegram_channel_post p
         WHERE p.channel_id=?1 AND p.dismissed=0 AND {}
         AND NOT EXISTS(SELECT 1 FROM vacancy_intake_key k WHERE k.kind='telegram' AND k.value=p.url)
         ORDER BY {order} LIMIT ?2",
         super::catalog::NOT_IMPORTED
    ))?;
    Ok(stmt
        .query_map(
            params![check.id, limit.map_or(-1, |n| n.min(100) as i64)],
            |row| row.get(0),
        )?
        .collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn pending_draft(conn: &Connection, check: &Check, url: &str) -> Result<Option<Draft>> {
    if !is_pending(conn, check, url)? {
        return Ok(None);
    }
    let draft = conn.query_row(
        "SELECT title,description,published_at FROM telegram_channel_post WHERE channel_id=?1 AND url=?2",
        params![check.id, url],
        |row| Ok(Draft {
            title: row.get(0)?,
            company: String::new(),
            skills: Vec::new(),
            description: row.get(1)?,
            url: url.to_owned(),
            application_url: None,
            published_at: row.get(2)?,
            metadata: None,
        }),
    )?;
    // Imports and reviewed descriptions can resolve a posting while it waits.
    Ok(find_duplicate(conn, &draft)?.is_none().then_some(draft))
}

#[cfg(test)]
pub(crate) fn pending(conn: &Connection, input: &str) -> Result<Vec<Draft>> {
    let check = begin(conn, &channel_name(input)?, 0, true)?.ok_or(NOT_FOUND)?;
    read_pending(conn, &check, None)
}

#[cfg(test)]
pub(crate) fn pending_for_source(
    conn: &Connection,
    check: &Check,
    limit: usize,
) -> Result<Vec<Draft>> {
    read_pending(conn, check, Some(limit))
}

#[cfg(test)]
fn read_pending(conn: &Connection, check: &Check, limit: Option<usize>) -> Result<Vec<Draft>> {
    pending_urls(conn, check, limit)?
        .into_iter()
        .filter_map(|url| pending_draft(conn, check, &url).transpose())
        .collect()
}

pub(crate) fn mark_schedule_attempt(
    conn: &Connection,
    check: &Check,
    url: &str,
    checked: i64,
) -> Result<()> {
    conn.execute(
        "UPDATE telegram_channel_post SET attempted_at=?4
         WHERE channel_id=?1 AND url=?3 AND dismissed=0
           AND EXISTS(SELECT 1 FROM telegram_channel WHERE id=?1 AND revision=?2)",
        params![check.id, check.revision, url, checked],
    )?;
    Ok(())
}

pub(crate) fn is_pending(conn: &Connection, check: &Check, url: &str) -> Result<bool> {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM telegram_channel_post p
                       WHERE p.channel_id=c.id AND p.url=?3 AND p.dismissed=0)
         FROM telegram_channel c WHERE c.id=?1 AND c.revision=?2",
        params![check.id, check.revision, url],
        |row| row.get(0),
    )
    .optional()?
    .ok_or_else(|| STALE_SCAN.into())
}

pub(crate) enum PostResult {
    Imported,
    Skipped,
    Existing,
}

pub(crate) fn finish_post(
    conn: &mut Connection,
    check: &Check,
    original: &Draft,
    reviewed: Option<(&Draft, Review<'_>)>,
) -> Result<PostResult> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if !is_pending(&tx, check, &original.url)? {
        return Ok(PostResult::Existing);
    }
    let result = if let Some((draft, review)) = reviewed {
        let saved = intake::save_review_in_transaction(
            &tx,
            draft,
            Review {
                original: Some(original),
                ..review
            },
        )?;
        if saved.existing {
            PostResult::Existing
        } else {
            super::vacancy_inbox::mark_scheduled(
                &tx,
                saved.id,
                super::scheduled_sources::Provider::Telegram,
                &original.url,
            )?;
            PostResult::Imported
        }
    } else {
        tx.execute(
            "UPDATE telegram_channel_post SET dismissed=1 WHERE channel_id=?1 AND url=?2",
            params![check.id, original.url],
        )?;
        PostResult::Skipped
    };
    tx.commit()?;
    Ok(result)
}

// Keep this derived column out of backups. Rebuild it for pre-v35 queues and
// retire pending posts whose job was already saved through another source.
pub(super) fn backfill_links(tx: &Transaction<'_>, pattern: Option<&str>) -> Result<()> {
    let mut scan = tx.prepare(
        "SELECT rowid,description FROM telegram_channel_post
         WHERE dismissed=0 AND (?1 IS NULL OR description LIKE ?1)",
    )?;
    let mut update =
        tx.prepare("UPDATE telegram_channel_post SET posting_key=?2 WHERE rowid=?1")?;
    let mut rows = scan.query([pattern])?;
    while let Some(row) = rows.next()? {
        if let Some(key) = posting_key(&row.get::<_, String>(1)?) {
            update.execute(params![row.get::<_, i64>(0)?, key])?;
        }
    }
    let imported = tx
        .prepare(
            "SELECT p.posting_key, MIN(k.vacancy_id) FROM telegram_channel_post p
         JOIN vacancy_exchange_key k ON k.kind='url' AND k.value=p.posting_key
         WHERE p.dismissed=0 AND p.posting_key IS NOT NULL AND (?1 IS NULL OR p.posting_key LIKE ?1)
         GROUP BY p.posting_key HAVING MIN(k.vacancy_id)=MAX(k.vacancy_id)",
        )?
        .query_map([pattern], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (key, id) in imported {
        resolve_linked(tx, id, &key)?;
    }
    Ok(())
}

pub(super) fn resolve_linked(tx: &Transaction<'_>, id: i64, key: &str) -> Result<()> {
    let mut resolve = tx.prepare_cached(
        "UPDATE telegram_channel_post SET dismissed=1
         WHERE posting_key=?1 AND dismissed=0 RETURNING url,published_at",
    )?;
    let mut rows = resolve.query([key])?;
    while let Some(row) = rows.next()? {
        let url: String = row.get(0)?;
        let day: Option<String> = row.get(1)?;
        super::publications::record(tx, id, Some(&url), day.as_deref(), None)?;
    }
    Ok(())
}

// Called in the same transaction as the vacancy write (including an existing match).
pub(crate) fn resolve_import(tx: &Transaction<'_>, id: i64, draft: &Draft) -> Result<()> {
    let mut keys = HashSet::new();
    let mut posts = HashSet::new();
    if let Some(key) = catalog_identity::telegram_link(Some(&draft.url), &draft.description)
        .or_else(|| catalog_identity::url_key(&draft.url))
    {
        resolve_linked(tx, id, &key)?;
    }
    if let Some(url) = canonical_telegram_post(&draft.url) {
        // Additional positions in a numbered jobAssist post are independent.
        if url.contains("?n=") {
            return Ok(());
        }
        if let Some((key, day)) = tx.query_row(
                "UPDATE telegram_channel_post SET dismissed=1 WHERE url=?1
                 RETURNING CASE WHEN title='' THEN NULLIF(description,'') ELSE body_key END,published_at",
                [&url],
                |row| Ok((row.get::<_, Option<String>>(0)?,row.get::<_, Option<String>>(1)?)),
            ).optional()? {
                keys.extend(key);
                posts.insert((url, day));
            }
    }
    keys.extend(description_identity(&draft.description));
    for key in keys {
        // Use the unique index first. Unrelated imports never scan hidden posts.
        let Some(owner) = tx.query_row(
            "UPDATE telegram_channel_post SET dismissed=1 WHERE body_key=?1 RETURNING url,published_at",
            [&key],
            |row| Ok((row.get(0)?, row.get(1)?)),
        ).optional()? else { continue };
        posts.insert(owner);
        let mut copies = tx.prepare(
            "UPDATE telegram_channel_post SET description=''
             WHERE dismissed=1 AND title='' AND description=?1 RETURNING url,published_at",
        )?;
        for copy in copies.query_map([&key], |row| Ok((row.get(0)?, row.get(1)?)))? {
            posts.insert(copy?);
        }
    }
    for (url, day) in posts {
        super::publications::record(tx, id, Some(&url), day.as_deref(), None)?;
    }
    Ok(())
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Snapshot {
    channels: Vec<SavedChannel>,
}

impl Snapshot {
    pub(crate) fn is_empty(&self) -> bool {
        self.channels.is_empty()
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SavedChannel {
    channel: String,
    interval_minutes: i64,
    filter: String,
    enabled: bool,
    last_checked: Option<i64>,
    last_error: Option<String>,
    posts: Vec<SavedPost>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    schedule: Option<SavedSchedule>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SavedSchedule {
    name: String,
    stopped: bool,
    result_limit: u32,
    last_run: Option<i64>,
    last_added: Option<usize>,
}

impl Default for SavedSchedule {
    fn default() -> Self {
        Self {
            name: String::new(),
            stopped: false,
            result_limit: 100,
            last_run: None,
            last_added: None,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SavedPost {
    url: String,
    title: String,
    description: String,
    dismissed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    attempted_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    published_at: Option<String>,
}

pub(crate) fn snapshot(conn: &Connection) -> Result<Snapshot> {
    let channels = list(conn)?;
    let mut read = conn.prepare(
        "SELECT p.url,p.title,p.description,p.dismissed,p.attempted_at,p.published_at FROM telegram_channel_post p
         JOIN telegram_channel c ON c.id=p.channel_id WHERE c.channel=?1 ORDER BY p.post_id",
    )?;
    let mut read_schedule = conn.prepare(
        "SELECT name,stopped,result_limit,last_run,last_added FROM telegram_channel WHERE id=?1",
    )?;
    let mut backup = Snapshot::default();
    for channel in channels {
        let posts = read
            .query_map([&channel.channel], |row| {
                Ok(SavedPost {
                    url: row.get(0)?,
                    title: row.get(1)?,
                    description: row.get(2)?,
                    dismissed: row.get(3)?,
                    attempted_at: row.get(4)?,
                    published_at: row.get(5)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let schedule = read_schedule.query_row([channel.id], |row| {
            Ok(SavedSchedule {
                name: row.get(0)?,
                stopped: row.get(1)?,
                result_limit: row.get(2)?,
                last_run: row.get(3)?,
                last_added: row.get(4)?,
            })
        })?;
        backup.channels.push(SavedChannel {
            channel: channel.channel,
            interval_minutes: channel.interval_minutes,
            filter: channel.filter,
            enabled: channel.enabled && !schedule.stopped,
            last_checked: channel.last_checked,
            last_error: channel.last_error,
            posts,
            schedule: Some(schedule),
        });
    }
    Ok(backup)
}

pub(crate) fn validate(backup: &Snapshot, has_schedule_fields: bool) -> Result<()> {
    let mut channels = HashSet::new();
    let mut bodies = HashSet::new();
    for channel in &backup.channels {
        if channel_name(&channel.channel)? != channel.channel
            || !channels.insert(&channel.channel)
            || channel.filter.trim() != channel.filter
            || channel.schedule.is_some() != has_schedule_fields
            || channel.last_checked.is_some_and(|time| time < 0)
            || channel
                .last_error
                .as_ref()
                .is_some_and(|error| error.chars().count() > 1000 || channel.last_checked.is_none())
        {
            return Err(INVALID_BACKUP.into());
        }
        if let Some(schedule) = &channel.schedule
            && (schedule.name.trim() != schedule.name
                || schedule.name.chars().count() > 120
                || schedule.name.chars().any(char::is_control)
                || !(1..=100).contains(&schedule.result_limit)
                || schedule.stopped && channel.enabled
                || schedule.last_run.is_some_and(|time| time < 0)
                || schedule.last_added.is_some_and(|count| count > 100)
                || schedule.last_added.is_some() != schedule.last_run.is_some())
        {
            return Err(INVALID_BACKUP.into());
        }
        check_settings(channel.interval_minutes, &channel.filter)?;
        let mut urls = HashSet::new();
        for post in &channel.posts {
            let (url, _) = post_number(&channel.channel, &post.url)?;
            let marker = post.dismissed && post.title.is_empty();
            let body = description_identity(&post.description);
            if url != post.url
                || post
                    .published_at
                    .as_deref()
                    .is_some_and(|day| super::publications::date(day).as_deref() != Some(day))
                || !urls.insert(&post.url)
                || post
                    .attempted_at
                    .is_some_and(|time| !has_schedule_fields || time < 0)
                || (!marker && (post.title.trim().is_empty() || post.description.trim().is_empty()))
                || (marker
                    && !post.description.is_empty()
                    && body.as_ref() != Some(&post.description))
                || (!marker && body.is_some_and(|body| !bodies.insert(body)))
            {
                return Err(INVALID_BACKUP.into());
            }
        }
    }
    Ok(())
}

// Called inside backup's transaction after validation.
pub(crate) fn restore(conn: &Transaction<'_>, backup: &Snapshot) -> Result<()> {
    conn.execute("DELETE FROM telegram_channel", [])?;
    let defaults = SavedSchedule::default();
    for channel in &backup.channels {
        let schedule = channel.schedule.as_ref().unwrap_or(&defaults);
        conn.execute(
            "INSERT INTO telegram_channel(channel,interval_minutes,filter,enabled,last_checked,last_error,
                name,stopped,result_limit,last_run,last_added,next_at)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?5+?2*60)",
            params![
                channel.channel, channel.interval_minutes, channel.filter, channel.enabled,
                channel.last_checked, channel.last_error, schedule.name, schedule.stopped,
                schedule.result_limit, schedule.last_run, schedule.last_added
            ],
        )?;
        let channel_id = conn.last_insert_rowid();
        for post in &channel.posts {
            let (_, post_id) = post_number(&channel.channel, &post.url)?;
            let body_key = if post.dismissed && post.title.is_empty() {
                None
            } else {
                description_identity(&post.description)
            };
            conn.execute(
                "INSERT INTO telegram_channel_post(channel_id,url,post_id,title,description,body_key,
                    dismissed,attempted_at,published_at)
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",
                params![
                    channel_id, post.url, post_id, post.title, post.description,
                    body_key, post.dismissed, post.attempted_at, post.published_at
                ],
            )?;
        }
    }
    backfill_links(conn, None)?;
    spread_first_checks(conn, 0)
}

#[cfg(test)]
mod tests;
