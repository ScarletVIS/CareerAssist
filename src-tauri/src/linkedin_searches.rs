use crate::{
    Db, linkedin,
    scheduled_sources::Cancellation,
    store::linkedin_searches::{self as searches, Search},
    with_db,
};
use reqwest::Url;
use std::{
    collections::HashSet,
    sync::atomic::{AtomicI64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Manager};

const BUSY: &str = "Загрузка LinkedIn уже выполняется. / LinkedIn is already loading.";
const MISSING: &str = "Сохранённый поиск LinkedIn не найден или был изменён. / The saved LinkedIn search was removed or changed.";

#[derive(Default)]
pub(crate) struct Runs {
    pub(crate) request: tokio::sync::Mutex<()>,
    pub(crate) wake: tokio::sync::Notify,
    details_after: AtomicI64,
}

impl Runs {
    // An access wall is distinct from a server-provided 429 deadline.
    pub(crate) fn pause_details(&self, at: i64) {
        self.details_after
            .fetch_max(at.saturating_add(5 * 60), Ordering::Relaxed);
    }

    pub(crate) fn details_paused(&self, at: i64) -> bool {
        self.details_after.load(Ordering::Relaxed) > at
    }
}

pub(crate) fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

fn record_rate_limit(app: &AppHandle, until: i64, has_rows: bool) -> Result<String, String> {
    with_db(app.state(), |conn| searches::block_until(conn, until))?;
    let message = if has_rows {
        "LinkedIn ответил HTTP 429. Показаны полученные вакансии. / LinkedIn returned HTTP 429. Showing the vacancies received so far."
    } else {
        "LinkedIn ответил HTTP 429. / LinkedIn returned HTTP 429."
    };
    Ok(message.into())
}

fn record_failure(
    app: &AppHandle,
    error: linkedin::SearchError,
    has_rows: bool,
) -> Result<String, String> {
    match error {
        linkedin::SearchError::Storage(message) => Err(message),
        linkedin::SearchError::RateLimited(until) => record_rate_limit(app, until, has_rows),
        linkedin::SearchError::Failure(message) => {
            if message == linkedin::ACCESS {
                app.state::<Runs>().pause_details(now());
            }
            Ok(message.into())
        }
    }
}

async fn fetch(
    app: &AppHandle,
    url: Url,
    limit: u32,
    checkpoint: &HashSet<String>,
    staged: &HashSet<String>,
) -> Result<linkedin::SearchResult, String> {
    let streak = with_db(app.state(), |conn| searches::rate_limit_streak(conn))?;
    let reset = || with_db(app.state(), |conn| searches::reset_rate_limit_streak(conn));
    match linkedin::search(url, limit, checkpoint, staged, streak, reset).await {
        Ok(mut result) => {
            if let Some(until) = result.retry_at {
                result.message = Some(record_rate_limit(app, until, !result.rows.is_empty())?);
            } else if result.message.as_deref() == Some(linkedin::ACCESS) {
                app.state::<Runs>().pause_details(now());
            }
            with_db(app.state(), |conn| {
                searches::reuse_descriptions(conn, &mut result.rows)
            })?;
            Ok(result)
        }
        Err(error) => Err(record_failure(app, error, false)?),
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
    let _run = runs.request.try_lock().map_err(|_| BUSY)?;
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

pub(crate) struct SavedCheck {
    search: Search,
    pub(crate) found: Option<usize>,
    pub(crate) new_urls: Vec<String>,
}

pub(crate) async fn run_saved(
    app: &AppHandle,
    id: i64,
    manual: bool,
    stop: Option<&Cancellation>,
) -> Result<Option<SavedCheck>, String> {
    let state = app.state::<Runs>();
    let Ok(_run) = state.request.try_lock() else {
        return if manual { Err(BUSY.into()) } else { Ok(None) };
    };
    let Some(claim) = with_db(app.state(), |conn| {
        if stop.is_some_and(Cancellation::requested) {
            return Ok(None);
        }
        let at = now();
        // A repeated 429 on page two must not starve already discovered jobs.
        if !manual && !state.details_paused(at) && searches::resume_details_first(conn, at)? {
            state.wake.notify_one();
            return Ok(None);
        }
        searches::claim(conn, id, at, manual)
    })?
    else {
        return Ok(None);
    };
    let fetched = match linkedin::search_url(&claim.input, claim.limit) {
        Ok(url) => {
            fetch(
                app,
                newest_first(url),
                claim.limit,
                &claim.checkpoint,
                &claim.staged,
            )
            .await
        }
        Err(error) => Err(error.into()),
    };
    // Commit discovery before the first detail request. The worker has its
    // own retry state and never moves the search checkpoint or next run.
    let checked = with_db(app.state(), |conn| {
        if stop.is_some_and(Cancellation::requested) {
            return Ok(None);
        }
        let checked = now();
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
                observed: fetched
                    .as_ref()
                    .map_or(&[], |result| result.observed.as_slice()),
                complete,
                error,
            },
        )?;
        Ok(saved.map(|saved| SavedCheck {
            search: saved.search,
            found,
            new_urls: saved.new_urls,
        }))
    })?;
    drop(_run);
    if checked.is_some() {
        state.wake.notify_one();
    }
    Ok(checked)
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
        .map(|checked| checked.search)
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
