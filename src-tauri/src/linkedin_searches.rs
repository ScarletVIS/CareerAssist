use crate::{
    Db, linkedin,
    store::linkedin_searches::{self as searches, Search},
    with_db,
};
use reqwest::Url;
use std::{
    collections::HashSet,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Manager};

const BUSY: &str = "Поиск LinkedIn уже выполняется. / A LinkedIn search is already running.";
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
    let url = linkedin::search_url(&input, limit)?;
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

async fn run_saved(app: &AppHandle, id: i64, manual: bool) -> Result<Option<Search>, String> {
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
    let Some(claim) = with_db(app.state(), |conn| searches::claim(conn, id, now(), manual))? else {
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
        Err(message) => Err(message.into()),
    };
    with_db(app.state(), |conn| {
        let checked = now();
        let limited = (searches::blocked_until(conn)? > checked).then_some(RATE_LIMITED);
        match &fetched {
            Ok(result) => searches::finish(
                conn,
                &claim,
                checked,
                &result.rows,
                result.complete,
                limited.or(result.message.as_deref()),
            ),
            Err(error) => {
                searches::finish(conn, &claim, checked, &[], false, limited.or(Some(error)))
            }
        }
    })
}

pub(crate) fn start(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        loop {
            if let Ok(due) = with_db(app.state(), |conn| searches::due(conn, now())) {
                for id in due {
                    let _ = run_saved(&app, id, false).await;
                }
            }
            tokio::time::sleep(Duration::from_secs(30)).await;
        }
    });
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
    run_saved(&app, id, true)
        .await?
        .ok_or_else(|| MISSING.into())
}

#[tauri::command]
pub(crate) fn linkedin_search_inbox(
    db: Db<'_>,
    id: i64,
) -> Result<Vec<crate::boards::Listing>, String> {
    with_db(db, |conn| searches::inbox(conn, id))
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
