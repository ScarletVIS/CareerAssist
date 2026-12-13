use crate::{
    Db,
    linkedin::{self, MAX_SCHEDULED_DETAILS},
    scheduled_sources::Cancellation,
    store::linkedin_searches::{self as searches, Search},
    with_db,
};
use reqwest::Url;
use std::{
    collections::HashSet,
    time::{SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Manager};

const BUSY: &str = "Загрузка LinkedIn уже выполняется. / LinkedIn is already loading.";
const MISSING: &str = "Сохранённый поиск LinkedIn не найден или был изменён. / The saved LinkedIn search was removed or changed.";
const RATE_LIMITED: &str = "Во время последней проверки LinkedIn ответил HTTP 429. / LinkedIn returned HTTP 429 during the last check.";

#[derive(Default)]
pub(crate) struct Runs(tokio::sync::Mutex<()>);

pub(crate) fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

fn cooldown_message(until: i64, has_rows: bool) -> String {
    let minutes = (until.saturating_sub(now()).max(1) as u64).div_ceil(60);
    let (ru, en) = if has_rows {
        (
            "Показаны полученные вакансии. ",
            "Showing the vacancies received so far. ",
        )
    } else {
        ("", "")
    };
    format!(
        "{ru}LinkedIn ответил HTTP 429. Повтор возможен через {minutes} мин. / {en}LinkedIn returned HTTP 429. Retry in {minutes} min."
    )
}

async fn fetch(
    app: &AppHandle,
    url: Url,
    limit: u32,
    checkpoint: &HashSet<String>,
    staged: &HashSet<String>,
) -> Result<linkedin::SearchResult, String> {
    match linkedin::search(url, limit, checkpoint, staged).await {
        Ok(mut result) => {
            if let Some(until) = result.retry_at {
                let until = with_db(app.state(), |conn| searches::block_until(conn, until))?;
                result.message = Some(cooldown_message(until, !result.rows.is_empty()));
            }
            with_db(app.state(), |conn| {
                searches::reuse_descriptions(conn, &mut result.rows)
            })?;
            Ok(result)
        }
        Err(linkedin::SearchError::RateLimited(until)) => {
            let until = with_db(app.state(), |conn| searches::block_until(conn, until))?;
            Err(cooldown_message(until, false))
        }
        Err(linkedin::SearchError::Failure(message)) => Err(message.into()),
    }
}

#[tauri::command]
pub(crate) async fn linkedin_vacancies(
    app: AppHandle,
    input: String,
    limit: u32,
) -> Result<linkedin::SearchResult, String> {
    let url = linkedin::import_url(&input, limit)?;
    let runs = app.state::<Runs>();
    let _run = runs.0.try_lock().map_err(|_| BUSY)?;
    let blocked = with_db(app.state(), |conn| searches::blocked_until(conn))?;
    if blocked > now() {
        return Err(cooldown_message(blocked, false));
    }
    let empty = HashSet::new();
    fetch(&app, url, limit, &empty, &empty).await
}

fn newest_first(mut url: Url) -> Url {
    let params: Vec<_> = url
        .query_pairs()
        .into_owned()
        .filter(|(key, _)| key != "sortBy")
        .collect();
    url.query_pairs_mut()
        .clear()
        .extend_pairs(params)
        .append_pair("sortBy", "DD");
    url
}

pub(crate) async fn run_saved(
    app: &AppHandle,
    id: i64,
    manual: bool,
    stop: Option<&Cancellation>,
) -> Result<Option<(Search, Option<usize>)>, String> {
    let state = app.state::<Runs>();
    let Ok(_run) = state.0.try_lock() else {
        return if manual { Err(BUSY.into()) } else { Ok(None) };
    };
    let blocked = with_db(app.state(), |conn| searches::blocked_until(conn))?;
    if blocked > now() {
        return if manual {
            Err(cooldown_message(blocked, false))
        } else {
            Ok(None)
        };
    }
    let Some(claim) = with_db(app.state(), |conn| {
        if stop.is_some_and(Cancellation::requested) {
            return Ok(None);
        }
        searches::claim(conn, id, now(), manual)
    })?
    else {
        return Ok(None);
    };
    let mut detail_attempts = Vec::new();
    let fetched: Result<Option<_>, String> = async {
        let url = newest_first(linkedin::search_url(&claim.input, claim.limit)?);
        let pending = with_db(app.state(), |conn| {
            let mut rows = searches::pending_descriptions(conn, id, MAX_SCHEDULED_DETAILS as u32)?;
            searches::reuse_descriptions(conn, &mut rows)?;
            Ok(rows)
        })?;
        let (cached, mut pending): (Vec<_>, Vec<_>) = pending
            .into_iter()
            .partition(|row| !row.description.trim().is_empty());
        detail_attempts = cached;
        // Give one queued card a chance before pagination can hit the limit again.
        let early = usize::from(!pending.is_empty());
        if early != 0 && !stop.is_some_and(Cancellation::requested) {
            let first = pending.drain(..early).collect();
            let (attempts, blocked_until) = linkedin::enrich_scheduled(&mut [], first, early).await;
            detail_attempts.extend(attempts);
            if let Some(until) = blocked_until {
                let until = with_db(app.state(), |conn| searches::block_until(conn, until))?;
                return Err(cooldown_message(until, false));
            }
        }
        if stop.is_some_and(Cancellation::requested) {
            return Ok(None);
        }
        let mut result = fetch(app, url, claim.limit, &claim.checkpoint, &claim.staged).await?;
        if result.retry_at.is_none()
            && !result.access_restricted
            && !stop.is_some_and(Cancellation::requested)
        {
            let (attempts, blocked_until) = linkedin::enrich_scheduled(
                &mut result.rows,
                pending,
                MAX_SCHEDULED_DETAILS - early,
            )
            .await;
            detail_attempts.extend(attempts);
            if let Some(until) = blocked_until {
                with_db(app.state(), |conn| searches::block_until(conn, until))?;
            }
        }
        Ok(Some(result))
    }
    .await;
    let Some(fetched) = fetched.transpose() else {
        return Ok(None);
    };
    with_db(app.state(), |conn| {
        if stop.is_some_and(Cancellation::requested) {
            return Ok(None);
        }
        let checked = now();
        let limited = (searches::blocked_until(conn)? > checked).then_some(RATE_LIMITED);
        let found = fetched.as_ref().ok().map(|result| result.rows.len());
        let (rows, complete, error) = match &fetched {
            Ok(result) => (&result.rows[..], result.complete, result.message.as_deref()),
            Err(error) => (&[][..], false, Some(error.as_str())),
        };
        let saved = searches::finish_scan(
            conn,
            &claim,
            checked,
            searches::Scan {
                rows,
                detail_attempts: &detail_attempts,
                complete,
                error: limited.or(error),
            },
        )?;
        Ok(saved.map(|search| (search, found)))
    })
}

#[tauri::command]
pub(crate) fn linkedin_searches(db: Db<'_>) -> Result<Vec<Search>, String> {
    with_db(db, |conn| searches::list(conn))
}

#[tauri::command]
pub(crate) fn save_linkedin_search(
    db: Db<'_>,
    id: Option<i64>,
    input: String,
    interval_minutes: i64,
    limit: u32,
    enabled: bool,
) -> Result<Search, String> {
    linkedin::search_url(&input, limit)?;
    with_db(db, |conn| {
        searches::save(
            conn,
            id,
            input.trim(),
            interval_minutes,
            limit,
            enabled,
            now(),
        )
    })
}

#[tauri::command]
pub(crate) fn remove_linkedin_search(db: Db<'_>, id: i64) -> Result<(), String> {
    with_db(db, |conn| searches::remove(conn, id))
}

#[tauri::command]
pub(crate) async fn scan_linkedin_search(app: AppHandle, id: i64) -> Result<Search, String> {
    run_saved(&app, id, true, None)
        .await?
        .map(|(search, _)| search)
        .ok_or_else(|| MISSING.into())
}

#[tauri::command]
pub(crate) fn linkedin_search_inbox(
    db: Db<'_>,
    id: i64,
) -> Result<Vec<crate::boards::Listing>, String> {
    with_db(db, |conn| {
        let mut rows = searches::inbox(conn, id)?;
        searches::reuse_descriptions(conn, &mut rows)?;
        Ok(rows)
    })
}

#[tauri::command]
pub(crate) fn dismiss_linkedin_posts(db: Db<'_>, id: i64, urls: Vec<String>) -> Result<(), String> {
    with_db(db, |conn| searches::dismiss(conn, id, &urls))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scheduled_searches_sort_newest_without_losing_filters() {
        let input = "https://www.linkedin.com/jobs/search/?keywords=Rust&f_WT=2&sortBy=R";
        let url = newest_first(linkedin::search_url(input, 10).unwrap());
        assert_eq!(url.query(), Some("keywords=Rust&f_WT=2&sortBy=DD"));
    }
}
