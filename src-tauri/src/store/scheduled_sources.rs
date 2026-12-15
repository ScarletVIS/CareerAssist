use super::catalog::NOT_IMPORTED;
use super::{
    Result,
    intake::{self, Draft, Review},
    linkedin_searches, telegram_channels, vacancy_inbox, vacancy_searches,
};
use crate::{linkedin, telegram::channel_name};
use rusqlite::{Connection, OptionalExtension, Row, TransactionBehavior, params};
use serde::{Deserialize, Serialize};

const NOT_FOUND: &str = "Источник не найден. / Scheduled source not found.";

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Provider {
    Linkedin,
    Hh,
    Geekjob,
    Getmatch,
    Talanto,
    Greenhouse,
    Lever,
    Ashby,
    Telegram,
}

impl Provider {
    pub(super) fn key(self) -> &'static str {
        match self {
            Self::Linkedin => "linkedin",
            Self::Hh => "hh",
            Self::Geekjob => "geekjob",
            Self::Getmatch => "getmatch",
            Self::Talanto => "talanto",
            Self::Greenhouse => "greenhouse",
            Self::Lever => "lever",
            Self::Ashby => "ashby",
            Self::Telegram => "telegram",
        }
    }

    pub(crate) fn is_company_board(self) -> bool {
        matches!(self, Self::Greenhouse | Self::Lever | Self::Ashby)
    }

    pub(crate) fn can_import_without_ai(self) -> bool {
        self == Self::Talanto || self.is_company_board()
    }

    fn table(self) -> &'static str {
        match self {
            Self::Linkedin => "linkedin_search",
            Self::Telegram => "telegram_channel",
            _ => "vacancy_search",
        }
    }

    fn vacancy_provider(self) -> Option<vacancy_searches::Provider> {
        match self {
            Self::Hh => Some(vacancy_searches::Provider::Hh),
            Self::Geekjob => Some(vacancy_searches::Provider::Geekjob),
            Self::Getmatch => Some(vacancy_searches::Provider::Getmatch),
            Self::Talanto => Some(vacancy_searches::Provider::Talanto),
            Self::Greenhouse => Some(vacancy_searches::Provider::Greenhouse),
            Self::Lever => Some(vacancy_searches::Provider::Lever),
            Self::Ashby => Some(vacancy_searches::Provider::Ashby),
            Self::Linkedin | Self::Telegram => None,
        }
    }

    fn row_filter(self) -> &'static str {
        if self.vacancy_provider().is_some() {
            "id=?1 AND provider=?2"
        } else {
            "id=?1 AND ?2 IS NOT NULL"
        }
    }
}

impl rusqlite::types::FromSql for Provider {
    fn column_result(value: rusqlite::types::ValueRef<'_>) -> rusqlite::types::FromSqlResult<Self> {
        match value.as_str()? {
            "linkedin" => Ok(Self::Linkedin),
            "hh" => Ok(Self::Hh),
            "geekjob" => Ok(Self::Geekjob),
            "getmatch" => Ok(Self::Getmatch),
            "talanto" => Ok(Self::Talanto),
            "greenhouse" => Ok(Self::Greenhouse),
            "lever" => Ok(Self::Lever),
            "ashby" => Ok(Self::Ashby),
            "telegram" => Ok(Self::Telegram),
            _ => Err(rusqlite::types::FromSqlError::InvalidType),
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Mode {
    Active,
    Paused,
    Stopped,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum CheckPhase {
    Fetching,
    Analyzing,
    Saving,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
pub(crate) struct CheckProgress {
    pub(crate) phase: CheckPhase,
    pub(crate) processed: usize,
    pub(crate) total: Option<usize>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Settings {
    pub(crate) id: Option<i64>,
    pub(crate) provider: Provider,
    pub(crate) name: String,
    pub(crate) query: String,
    pub(crate) filter: String,
    pub(crate) interval: i64,
    pub(crate) limit: u32,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Source {
    pub(crate) id: i64,
    pub(crate) provider: Provider,
    pub(crate) name: String,
    pub(crate) query: String,
    pub(crate) filter: String,
    pub(crate) interval: i64,
    pub(crate) limit: u32,
    pub(crate) mode: Mode,
    pub(crate) last_run: Option<i64>,
    pub(crate) last_found: Option<usize>,
    pub(crate) last_added: Option<usize>,
    pub(crate) last_error: Option<String>,
    pub(crate) pending: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) linkedin_missing: Option<usize>,
    pub(crate) next_run: Option<i64>,
    pub(crate) blocked_until: Option<i64>,
    pub(crate) running: bool,
    pub(crate) progress: Option<CheckProgress>,
}

fn source_query() -> String {
    format!(
        "SELECT 'linkedin' AS provider,s.id,s.name,s.input,'' AS filter,s.interval_minutes,
            s.result_limit,s.enabled,s.stopped,s.last_run,s.last_added,s.last_error,
            (SELECT count(*) FROM linkedin_search_post p
             WHERE p.search_id=s.id AND p.dismissed=0 AND {NOT_IMPORTED}) AS pending,
            MAX(s.next_at,c.blocked_until) AS next_run,
            s.last_found,
            CASE WHEN c.blocked_until>unixepoch() THEN c.blocked_until END AS blocked_until,
            (SELECT count(*) FROM linkedin_search_post p
             WHERE p.search_id=s.id AND p.dismissed=0 AND p.has_description=0 AND {NOT_IMPORTED}
               AND NOT EXISTS(SELECT 1 FROM linkedin_inbox_state i WHERE i.url=p.url AND i.status='hidden')
            ) AS linkedin_missing
         FROM linkedin_search s CROSS JOIN linkedin_cooldown c
         UNION ALL
         SELECT s.provider,s.id,s.name,s.input,s.filter,s.interval_minutes,
            s.result_limit,s.enabled,s.stopped,s.last_run,s.last_added,s.last_error,
            (SELECT count(*) FROM vacancy_search_post p
             WHERE p.search_id=s.id AND p.draft IS NOT NULL AND {NOT_IMPORTED}),
            MAX(s.next_at,c.blocked_until),
            s.last_found,
            CASE WHEN c.blocked_until>unixepoch() THEN c.blocked_until END, NULL
         FROM vacancy_search s JOIN vacancy_source_cooldown c USING(provider)
         UNION ALL
         SELECT 'telegram',s.id,s.name,'https://t.me/' || s.channel,s.filter,s.interval_minutes,
            s.result_limit,s.enabled,s.stopped,COALESCE(s.last_run,s.last_checked),
            s.last_added,s.last_error,
            (SELECT count(*) FROM telegram_channel_post p
             WHERE p.channel_id=s.id AND p.dismissed=0 AND {NOT_IMPORTED}),
            s.last_checked+s.interval_minutes*60,
            s.last_found,
            NULL, NULL
         FROM telegram_channel s"
    )
}

fn read_source(row: &Row<'_>) -> rusqlite::Result<Source> {
    let provider = row.get(0)?;
    let mode = match (row.get(7)?, row.get(8)?) {
        (_, true) => Mode::Stopped,
        (true, false) => Mode::Active,
        (false, false) => Mode::Paused,
    };
    let last_error = row.get(11)?;
    Ok(Source {
        provider,
        id: row.get(1)?,
        name: row.get(2)?,
        query: row.get(3)?,
        filter: row.get(4)?,
        interval: row.get(5)?,
        limit: row.get(6)?,
        mode,
        last_run: row.get(9)?,
        last_found: row.get(14)?,
        last_added: row.get(10)?,
        last_error: if provider == Provider::Linkedin {
            linkedin_searches::last_check_error(last_error)
        } else {
            last_error
        },
        pending: row.get(12)?,
        linkedin_missing: row.get(16)?,
        next_run: if mode == Mode::Active {
            row.get(13)?
        } else {
            None
        },
        blocked_until: row.get(15)?,
        running: false,
        progress: None,
    })
}

pub(crate) fn list(conn: &Connection) -> Result<Vec<Source>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT * FROM ({}) ORDER BY provider,id",
        source_query()
    ))?;
    Ok(stmt
        .query_map([], read_source)?
        .collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn get(conn: &Connection, provider: Provider, id: i64) -> Result<Source> {
    conn.query_row(
        &format!(
            "SELECT * FROM ({}) WHERE provider=?1 AND id=?2",
            source_query()
        ),
        params![provider.key(), id],
        read_source,
    )
    .optional()?
    .ok_or_else(|| NOT_FOUND.into())
}

pub(super) fn validate_filter(filter: &str) -> Result<()> {
    if filter.chars().count() > 200 || filter.chars().any(char::is_control) {
        return Err("Введите фильтр длиной до 200 символов в одной строке. / Enter a single-line filter up to 200 characters.".into());
    }
    Ok(())
}

pub(crate) fn save(conn: &mut Connection, settings: &Settings, now: i64) -> Result<Source> {
    let provider = settings.provider;
    let name = settings.name.trim();
    if name.chars().count() > 120 || name.chars().any(char::is_control) {
        return Err("Введите название длиной до 120 символов в одной строке. / Enter a single-line name up to 120 characters.".into());
    }
    if !(1..=100).contains(&settings.limit) {
        return Err("Выберите от 1 до 100 вакансий. / Select 1 to 100 vacancies.".into());
    }
    let query = settings.query.trim();
    if settings.id.is_none() {
        if let Some(board) = provider.vacancy_provider() {
            crate::vacancy_searches::validate(board, query, settings.limit)?;
        } else if provider == Provider::Linkedin {
            linkedin::search_url(query, settings.limit)?;
        }
    }
    let channel = (provider == Provider::Telegram)
        .then(|| channel_name(query))
        .transpose()?;
    let canonical_channel = channel.as_ref().map(|name| format!("https://t.me/{name}"));
    let normalized_query = canonical_channel.as_deref().unwrap_or(query);
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let existing = settings.id.map(|id| get(&tx, provider, id)).transpose()?;
    if existing
        .as_ref()
        .is_some_and(|source| source.query != normalized_query)
    {
        return Err("Создайте новый источник для другого запроса. / Add a new source for a different query.".into());
    }
    let enabled = existing
        .as_ref()
        .is_none_or(|source| source.mode == Mode::Active);
    let interval = settings.interval;
    let limit = settings.limit;
    let id = if let Some(channel) = channel {
        let filter = settings.filter.trim();
        let previous_id = tx
            .query_row(
                "SELECT id FROM telegram_channel WHERE channel=?1",
                [&channel],
                |row| row.get(0),
            )
            .optional()?;
        if settings.id.is_none() && previous_id.is_some() {
            return Err("Этот канал уже добавлен. / This channel is already saved.".into());
        }
        telegram_channels::save(&tx, &channel, interval, filter, enabled)?;
        let id = previous_id.unwrap_or_else(|| tx.last_insert_rowid());
        let filter_changed = existing
            .as_ref()
            .is_some_and(|source| source.filter != filter);
        tx.execute(
            "UPDATE telegram_channel SET name=?2,result_limit=?3,
               revision=revision+(result_limit<>?3),
               last_run=CASE WHEN ?4 THEN NULL ELSE last_run END,
               last_found=CASE WHEN ?4 THEN NULL ELSE last_found END,
               last_added=CASE WHEN ?4 THEN NULL ELSE last_added END
             WHERE id=?1",
            params![id, name, limit, filter_changed],
        )?;
        if filter_changed {
            discard_nonmatching_posts(&tx, id, filter)?;
        }
        id
    } else {
        if !(30..=10_080).contains(&interval) {
            return Err("Укажите интервал от 30 минут до 7 суток. / Enter an interval from 30 minutes to 7 days.".into());
        }
        let current_id = existing.as_ref().map(|source| source.id);
        let filter = settings.filter.trim();
        if provider.is_company_board() {
            validate_filter(filter)?;
        }
        let filter_changed = provider.is_company_board()
            && existing
                .as_ref()
                .is_some_and(|source| source.filter != filter);
        let changed = filter_changed
            || existing
                .as_ref()
                .is_none_or(|source| source.interval != interval || source.limit != limit);
        let id = if changed {
            let base_time = if current_id.is_some() && !filter_changed {
                now
            } else {
                now.saturating_sub(interval * 60)
            };
            if let Some(board) = provider.vacancy_provider() {
                vacancy_searches::save(
                    &tx,
                    current_id,
                    &vacancy_searches::Settings {
                        provider: board,
                        input: query,
                        interval_minutes: interval,
                        limit,
                        enabled,
                    },
                    base_time,
                )?
                .id
            } else {
                linkedin_searches::save(
                    &tx, current_id, query, interval, limit, enabled, base_time,
                )?;
                current_id.unwrap_or_else(|| tx.last_insert_rowid())
            }
        } else {
            current_id.ok_or(NOT_FOUND)?
        };
        if provider.is_company_board() {
            tx.execute(
                "UPDATE vacancy_search SET filter=?2 WHERE id=?1",
                params![id, filter],
            )?;
            if filter_changed {
                discard_nonmatching_board_posts(&tx, id, filter)?;
                tx.execute("UPDATE vacancy_search SET last_run=NULL,last_found=NULL,last_added=NULL WHERE id=?1", [id])?;
            }
        }
        tx.execute(
            &format!(
                "UPDATE {} SET name=?3 WHERE {}",
                provider.table(),
                provider.row_filter()
            ),
            params![id, provider.key(), name],
        )?;
        id
    };
    let source = get(&tx, provider, id)?;
    tx.commit()?;
    Ok(source)
}

fn discard_nonmatching_board_posts(conn: &Connection, id: i64, filter: &str) -> Result<()> {
    if filter.is_empty() {
        return Ok(());
    }
    let filter = filter.to_lowercase();
    let mut pending = conn.prepare(&format!(
        "SELECT p.id,p.draft FROM vacancy_search_post p
         WHERE p.search_id=?1 AND p.draft IS NOT NULL AND {NOT_IMPORTED}"
    ))?;
    let rows = pending.query_map([id], |row| {
        Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut removed = Vec::new();
    for row in rows {
        let (id, json) = row?;
        let draft = vacancy_searches::queued_draft(&json)?;
        let location = draft
            .metadata
            .as_ref()
            .map_or("", |meta| meta.location.as_str());
        if !crate::boards::matches_scheduled_filter(
            &draft.title,
            &draft.description,
            location,
            &filter,
        ) {
            removed.push(id);
        }
    }
    let mut delete = conn.prepare("DELETE FROM vacancy_search_post WHERE id=?1")?;
    for id in removed {
        delete.execute([id])?;
    }
    Ok(())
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
        if !description.to_lowercase().contains(&filter) {
            remove.execute(params![id, url])?;
        }
    }
    Ok(())
}

pub(crate) fn set_mode(
    conn: &Connection,
    provider: Provider,
    id: i64,
    mode: Mode,
    _now: i64,
) -> Result<Source> {
    let stopped = mode == Mode::Stopped;
    let changed = conn.execute(
        &format!(
            "UPDATE {} SET enabled=?3,stopped=?4,revision=revision+?4 WHERE {}",
            provider.table(),
            provider.row_filter(),
        ),
        params![id, provider.key(), mode == Mode::Active, stopped],
    )?;
    if changed == 0 {
        return Err(NOT_FOUND.into());
    }
    get(conn, provider, id)
}

pub(crate) fn due(conn: &Connection, now: i64) -> Result<Vec<(Provider, i64)>> {
    let mut stmt = conn.prepare(
        "SELECT 'linkedin' AS provider,s.id,s.next_at AS due_at
         FROM linkedin_search s CROSS JOIN linkedin_cooldown c
         WHERE s.enabled=1 AND s.stopped=0 AND s.next_at<=?1 AND c.blocked_until<=?1
         UNION ALL
         SELECT s.provider,s.id,s.next_at
         FROM vacancy_search s JOIN vacancy_source_cooldown c USING(provider)
         WHERE s.enabled=1 AND s.stopped=0 AND s.next_at<=?1 AND c.blocked_until<=?1
         UNION ALL
         SELECT 'telegram',id,last_checked+interval_minutes*60
         FROM telegram_channel WHERE enabled=1 AND stopped=0 AND
            (last_checked IS NULL OR last_checked<=?1-interval_minutes*60 OR last_checked>?1)
         ORDER BY due_at,provider,id",
    )?;
    Ok(stmt
        .query_map([now], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn queued(conn: &Connection, without_ai: bool) -> Result<Vec<(Provider, i64)>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT provider,id FROM ({}) AS source WHERE enabled=1 AND stopped=0 AND pending>0
         AND (NOT ?1 OR provider IN ('greenhouse','lever','ashby','talanto'))
         AND (provider<>'linkedin' OR EXISTS(
             SELECT 1 FROM linkedin_search_post p WHERE p.search_id=source.id
             AND p.dismissed=0 AND p.has_description=1 AND {NOT_IMPORTED}
         ))
         ORDER BY provider,id",
        source_query()
    ))?;
    Ok(stmt
        .query_map([without_ai], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn record_queue_result(
    conn: &Connection,
    provider: Provider,
    id: i64,
    added: usize,
    error: Option<&str>,
) -> Result<()> {
    let error = error.map(|value| value.chars().take(1000).collect::<String>());
    let checked = if provider == Provider::Telegram {
        "COALESCE(last_run,last_checked)"
    } else {
        "last_run"
    };
    conn.execute(
        &format!(
            "UPDATE {} SET
               last_run=CASE WHEN ?3>0 THEN {checked} ELSE last_run END,
               last_added=CASE WHEN ?3>0 AND {checked} IS NOT NULL THEN ?3 ELSE last_added END,
               last_error=?4 WHERE {}",
            provider.table(),
            provider.row_filter()
        ),
        params![id, provider.key(), added, error],
    )?;
    Ok(())
}

pub(crate) fn record(
    conn: &Connection,
    provider: Provider,
    id: i64,
    checked: i64,
    found: Option<usize>,
    added: usize,
    error: Option<&str>,
) -> Result<()> {
    let error = error.map(|value| value.chars().take(1000).collect::<String>());
    let changed = conn.execute(
        &format!(
            "UPDATE {} SET last_run=?3,last_found=?4,last_added=?5,last_error=?6 WHERE {}",
            provider.table(),
            provider.row_filter(),
        ),
        params![id, provider.key(), checked, found, added, error],
    )?;
    if changed == 0 {
        return Err(NOT_FOUND.into());
    }
    Ok(())
}

pub(crate) fn remove(conn: &Connection, provider: Provider, id: i64) -> Result<()> {
    if conn.execute(
        &format!(
            "DELETE FROM {} WHERE {}",
            provider.table(),
            provider.row_filter()
        ),
        params![id, provider.key()],
    )? == 0
    {
        return Err(NOT_FOUND.into());
    }
    Ok(())
}

fn board_queue(provider: Provider) -> Result<(&'static str, &'static str)> {
    match provider {
        Provider::Linkedin => Ok((
            "linkedin_search_post",
            "p.dismissed=0 AND p.has_description=1 AND ?2 IS NOT NULL",
        )),
        Provider::Telegram => Err("У Telegram своя очередь. / Telegram uses its own queue.".into()),
        _ => Ok((
            "vacancy_search_post",
            "p.draft IS NOT NULL AND EXISTS(
                SELECT 1 FROM vacancy_search s WHERE s.id=p.search_id AND s.provider=?2
            )",
        )),
    }
}

pub(crate) fn pending_board(
    conn: &Connection,
    provider: Provider,
    id: i64,
    limit: u32,
) -> Result<Vec<Draft>> {
    let (table, available) = board_queue(provider)?;
    let mut stmt = conn.prepare(&format!(
        "SELECT p.draft FROM {table} p WHERE p.search_id=?1 AND {available} AND {NOT_IMPORTED}
         ORDER BY p.attempted_at,p.id LIMIT ?3"
    ))?;
    stmt.query_map(params![id, provider.key(), limit.min(100)], |row| {
        row.get::<_, String>(0)
    })?
    .map(|draft| vacancy_searches::queued_draft(&draft?))
    .collect()
}

pub(crate) fn board_post_pending(
    conn: &Connection,
    provider: Provider,
    id: i64,
    url: &str,
) -> Result<bool> {
    let (table, available) = board_queue(provider)?;
    Ok(conn.query_row(
        &format!(
            "SELECT EXISTS(
                SELECT 1 FROM {table} p
                WHERE p.search_id=?1 AND {available} AND p.url=?3 AND {NOT_IMPORTED}
            )"
        ),
        params![id, provider.key(), url],
        |row| row.get(0),
    )?)
}

pub(crate) fn mark_attempt(
    conn: &Connection,
    provider: Provider,
    id: i64,
    url: &str,
    now: i64,
) -> Result<()> {
    let (table, available) = board_queue(provider)?;
    conn.execute(
        &format!(
            "UPDATE {table} AS p SET attempted_at=?4 WHERE p.search_id=?1 AND {available} AND p.url=?3 AND {NOT_IMPORTED}"
        ),
        params![id, provider.key(), url, now],
    )?;
    Ok(())
}

pub(crate) fn save_board_post(
    conn: &mut Connection,
    provider: Provider,
    id: i64,
    original: &Draft,
    reviewed: &Draft,
    review: Review<'_>,
) -> Result<bool> {
    let (table, available) = board_queue(provider)?;
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let saved_draft: Option<String> = tx
        .query_row(
            &format!(
                "SELECT p.draft FROM {table} p WHERE p.search_id=?1 AND {available} AND p.url=?3 AND {NOT_IMPORTED}"
            ),
            params![id, provider.key(), original.url],
            |row| row.get(0),
        )
        .optional()?;
    let Some(saved_draft) = saved_draft else {
        return Ok(false);
    };
    let mut queued = vacancy_searches::queued_draft(&saved_draft)?;
    // An intervening scan may have learned a publication day. It is not
    // part of the text reviewed by the user or the model.
    if provider != Provider::Linkedin {
        queued.published_at.clone_from(&original.published_at);
    }
    if queued != *original {
        return Ok(false);
    }
    let mut source = original.clone();
    source.skills.retain(|skill| !skill.trim().is_empty());
    let saved = intake::save_review_in_transaction(
        &tx,
        reviewed,
        Review {
            original: Some(&source),
            ..review
        },
    )?;
    if !saved.existing {
        vacancy_inbox::mark_scheduled(&tx, saved.id, provider, &original.url)?;
    }
    let acknowledge = if provider == Provider::Linkedin {
        "dismissed=1"
    } else {
        "draft=NULL"
    };
    tx.execute(
        &format!("UPDATE {table} SET {acknowledge} WHERE search_id=?1 AND url=?2"),
        params![id, original.url],
    )?;
    tx.commit()?;
    Ok(!saved.existing)
}

#[cfg(test)]
mod tests;
