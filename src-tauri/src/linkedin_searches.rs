use crate::{
    Db,
    browser_engine::Provider,
    diagnostics::background,
    linkedin, linkedin_browser,
    scheduled_sources::Cancellation,
    site_alerts::{self, Action},
    source_requests::RequestMode,
    store::linkedin_searches::{self as searches, LinkedinMode, Search},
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

fn record_captcha(app: &AppHandle, until: Option<i64>) -> Result<(), String> {
    app.state::<Runs>().pause_details(now());
    if let Some(until) = until {
        with_db(app.state(), |conn| searches::block_until(conn, until))?;
    }
    Ok(())
}

fn record_failure(
    app: &AppHandle,
    error: linkedin::SearchError,
    has_rows: bool,
) -> Result<String, String> {
    match error {
        linkedin::SearchError::Storage(message) => Err(message),
        linkedin::SearchError::RateLimited(until) => record_rate_limit(app, until, has_rows),
        linkedin::SearchError::Captcha(until) => {
            record_captcha(app, until)?;
            Ok(linkedin::CAPTCHA.into())
        }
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
    mode: RequestMode,
) -> Result<linkedin::SearchResult, String> {
    let streak = with_db(app.state(), |conn| searches::rate_limit_streak(conn))?;
    let reset = || with_db(app.state(), |conn| searches::reset_rate_limit_streak(conn));
    match linkedin::search(url, limit, checkpoint, staged, streak, mode, reset).await {
        Ok(mut result) => {
            if result.message.as_deref() == Some(linkedin::CAPTCHA) {
                record_captcha(app, result.retry_at)?;
            } else if let Some(until) = result.retry_at {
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

fn captcha_requested(fetched: &Result<linkedin::SearchResult, String>) -> bool {
    match fetched {
        Ok(result) => result.message.as_deref() == Some(linkedin::CAPTCHA),
        Err(message) => message == linkedin::CAPTCHA,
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
    let fetched = fetch(&app, url, limit, &empty, &empty, RequestMode::Manual).await;
    if captcha_requested(&fetched) {
        site_alerts::captcha(&app, Provider::Linkedin, Action::Import);
    }
    if let Ok(result) = &fetched
        && let Some(reason) = linkedin::queue::search_error(result)
    {
        background(&app, "linkedin", "linkedin_vacancies", reason);
    }
    fetched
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

enum Target {
    Public(Url),
    Browser(String),
}

fn target(mode: LinkedinMode, input: &str, limit: u32) -> Result<Target, &'static str> {
    match mode {
        LinkedinMode::Recommendations => Ok(Target::Browser(linkedin_browser::RECOMMENDED.into())),
        LinkedinMode::Account => Ok(Target::Browser(
            newest_first(linkedin::search_url(input, limit)?).into(),
        )),
        LinkedinMode::Public => Ok(Target::Public(newest_first(linkedin::search_url(
            input, limit,
        )?))),
    }
}

// Manual checks of saved sources and inbox previews share the background 429 deadline.
async fn fetch_account(
    app: &AppHandle,
    url: &str,
    limit: u32,
) -> Result<linkedin::SearchResult, String> {
    if with_db(app.state(), |conn| searches::blocked_until(conn))? > now() {
        return Err("LinkedIn ограничил частоту запросов (HTTP 429). Повторите позже. / LinkedIn rate limit reached (HTTP 429). Try again later.".into());
    }
    let mut result = linkedin_browser::scheduled(app, url, limit).await?;
    if let Some(until) = result.retry_at {
        let message = record_rate_limit(app, until, !result.rows.is_empty())?;
        if !matches!(
            result.message.as_deref(),
            Some(linkedin::CAPTCHA | linkedin_browser::LOGIN)
        ) {
            result.message = Some(message);
        }
    } else if result.complete {
        with_db(app.state(), |conn| searches::reset_rate_limit_streak(conn))?;
    }
    Ok(result)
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
    // Leave the source due for the next tick rather than holding the manual
    // request lock for another minute after an intervening download.
    if !manual && !linkedin::background_ready().await {
        return Ok(None);
    }
    if manual && with_db(app.state(), |conn| searches::blocked_until(conn))? <= now() {
        linkedin::wait_for_manual_start().await;
    }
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
    let fetched = match target(claim.linkedin_mode, &claim.input, claim.limit) {
        Ok(Target::Browser(url)) => {
            let result = fetch_account(app, &url, claim.limit).await;
            if result.as_ref().is_err_and(|e| e == linkedin_browser::BUSY) {
                return if manual {
                    Err(linkedin_browser::BUSY.into())
                } else {
                    Ok(None)
                };
            }
            result
        }
        Ok(Target::Public(url)) => {
            fetch(
                app,
                url,
                claim.limit,
                &claim.checkpoint,
                &claim.staged,
                if manual {
                    RequestMode::Manual
                } else {
                    RequestMode::Scheduled
                },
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
        if let Some(reason) = match &fetched {
            Ok(result) => linkedin::queue::search_error(result),
            Err(reason) => Some(reason.as_str()),
        } {
            background(app, "linkedin", "scan_linkedin_search", reason);
        }
        if claim.linkedin_mode == LinkedinMode::Public && captcha_requested(&fetched) {
            site_alerts::captcha(app, Provider::Linkedin, Action::Search);
        }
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
    linkedin_mode: Option<LinkedinMode>,
) -> Result<Search, String> {
    with_db(db, |conn| {
        searches::save_with_mode(
            conn,
            id,
            input.trim(),
            interval_minutes,
            limit,
            enabled,
            now(),
            linkedin_mode,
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

#[derive(serde::Serialize)]
pub(crate) struct InboxRow {
    #[serde(flatten)]
    draft: crate::boards::Listing,
    #[serde(rename = "linkedinMode", skip_serializing_if = "Option::is_none")]
    linkedin_mode: Option<LinkedinMode>,
}

#[tauri::command]
pub(crate) fn linkedin_search_inbox(db: Db<'_>, id: i64) -> Result<Vec<InboxRow>, String> {
    with_db(db, |conn| {
        let mode = searches::mode(conn, id)?;
        let mut rows = searches::inbox(conn, id)?;
        searches::reuse_descriptions(conn, &mut rows)?;
        Ok(rows
            .into_iter()
            .map(|draft| InboxRow {
                draft,
                linkedin_mode: (mode != LinkedinMode::Public).then_some(mode),
            })
            .collect())
    })
}

fn require_account_post(
    conn: &rusqlite::Connection,
    id: i64,
    url: &str,
) -> crate::store::Result<()> {
    if !linkedin::is_canonical_posting(url)
        || searches::mode(conn, id)? == LinkedinMode::Public
        || searches::count_reviewable(conn, id, &[url.to_owned()])? != 1
    {
        return Err(MISSING.into());
    }
    Ok(())
}

#[tauri::command]
pub(crate) async fn linkedin_search_description(
    app: AppHandle,
    id: i64,
    url: String,
) -> Result<linkedin::SearchResult, String> {
    let runs = app.state::<Runs>();
    let _run = runs.request.try_lock().map_err(|_| BUSY)?;
    if with_db(app.state(), |conn| searches::blocked_until(conn))? <= now() {
        linkedin::wait_for_manual_start().await;
    }
    with_db(app.state(), |conn| require_account_post(conn, id, &url))?;
    let result = fetch_account(&app, &url, 1).await;
    if let Ok(fetched) = &result
        && let Some(reason) = linkedin::queue::search_error(fetched)
    {
        background(&app, "linkedin", "linkedin_search_description", reason);
    }
    with_db(app.state(), |conn| {
        require_account_post(conn, id, &url)?;
        let reason = match &result {
            Ok(r) => r.message.as_deref(),
            Err(e) => Some(e.as_str()),
        };
        if let Some(error @ (linkedin_browser::LOGIN | linkedin::CAPTCHA)) = reason {
            searches::pause_for_login(conn, id, error)?;
        }
        Ok(())
    })?;
    result
}

#[tauri::command]
pub(crate) fn dismiss_linkedin_posts(db: Db<'_>, id: i64, urls: Vec<String>) -> Result<(), String> {
    with_db(db, |conn| searches::dismiss(conn, id, &urls))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_public_schedules_use_anonymous_requests() {
        assert!(matches!(
            target(LinkedinMode::Public, "123", 1),
            Ok(Target::Public(_))
        ));
        assert!(
            matches!(target(LinkedinMode::Account, "123", 1), Ok(Target::Browser(url)) if url == "https://www.linkedin.com/jobs/search/?keywords=123&sortBy=DD")
        );
        assert!(
            matches!(target(LinkedinMode::Recommendations, "", 1), Ok(Target::Browser(url)) if url == linkedin_browser::RECOMMENDED)
        );
        assert!(target(LinkedinMode::Account, "https://other.example/jobs/", 1).is_err());
    }

    #[test]
    fn scheduled_searches_sort_newest_without_losing_filters() {
        let input = "https://www.linkedin.com/jobs/search/?keywords=Rust&f_WT=2&sortBy=R";
        let url = newest_first(linkedin::search_url(input, 10).unwrap());
        assert_eq!(url.query(), Some("keywords=Rust&f_WT=2&sortBy=DD"));
    }
}
