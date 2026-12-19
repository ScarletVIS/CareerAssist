use crate::{
    Db,
    boards::{self, Listing},
    diagnostics::background,
    headhunter, job_boards,
    linkedin_searches::now,
    scheduled_sources::Cancellation,
    source_requests::schedule_jitter,
    store::vacancy_searches::{self as searches, Claim, Provider, Search, Settings},
    with_db,
};
use std::{
    collections::HashSet,
    sync::{Mutex, MutexGuard},
};
use tauri::{AppHandle, Manager};

const BUSY: &str = "Этот поиск уже выполняется. / This search is already running.";
const MISSING: &str =
    "Сохранённый поиск не найден или был изменён. / The saved search was removed or changed.";
const STATE_ERROR: &str =
    "Перезапустите приложение, чтобы возобновить поиск. / Restart the app to resume searches.";

#[derive(Default)]
pub(crate) struct Runs(Mutex<HashSet<i64>>);

impl Runs {
    fn lock(&self) -> Result<MutexGuard<'_, HashSet<i64>>, String> {
        self.0.lock().map_err(|_| STATE_ERROR.into())
    }
}

struct Running<'a> {
    state: &'a Runs,
    id: i64,
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        if let Ok(mut running) = self.state.lock() {
            running.remove(&self.id);
        }
    }
}

enum Source {
    Hh,
    Catalog(job_boards::Provider),
    Company(boards::Provider),
}

impl From<Provider> for Source {
    fn from(provider: Provider) -> Self {
        match provider {
            Provider::Hh => Self::Hh,
            Provider::Geekjob => Self::Catalog(job_boards::Provider::Geekjob),
            Provider::Getmatch => Self::Catalog(job_boards::Provider::Getmatch),
            Provider::Talanto => Self::Catalog(job_boards::Provider::Talanto),
            Provider::Himalayas => Self::Catalog(job_boards::Provider::Himalayas),
            Provider::Greenhouse => Self::Company(boards::Provider::Greenhouse),
            Provider::Lever => Self::Company(boards::Provider::Lever),
            Provider::Ashby => Self::Company(boards::Provider::Ashby),
        }
    }
}

async fn collect(
    app: &AppHandle,
    claim: &mut Claim,
    stop: Option<&Cancellation>,
) -> Result<(Vec<Listing>, Option<String>), String> {
    match Source::from(claim.provider) {
        Source::Catalog(provider) => {
            let found = job_boards::scheduled_board_vacancies(
                app,
                provider,
                &claim.input,
                claim.limit,
                &claim.known,
            )
            .await?;
            Ok((found.rows, found.message))
        }
        Source::Hh => {
            let rows = headhunter::scheduled_vacancies(app, &claim.input, claim.limit).await?;
            Ok((rows, None))
        }
        Source::Company(provider) => boards::scheduled_vacancies(app, provider, claim, stop).await,
    }
}

pub(crate) async fn run(
    app: &AppHandle,
    id: i64,
    manual: bool,
    stop: Option<&Cancellation>,
) -> Result<Option<(Search, Option<usize>)>, String> {
    let state = app.state::<Runs>();
    let mut claim = {
        let mut running = state.lock()?;
        if running.contains(&id) {
            return if manual { Err(BUSY.into()) } else { Ok(None) };
        }
        let current = now();
        let Some((claim, blocked_until)) = with_db(app.state(), |conn| {
            if stop.is_some_and(Cancellation::requested) {
                return Ok(None);
            }
            searches::claim(conn, id, current, manual)?
                .map(|claim| {
                    let blocked_until = searches::blocked_until(conn, claim.provider)?;
                    Ok((claim, blocked_until))
                })
                .transpose()
        })?
        else {
            return Ok(None);
        };
        if blocked_until > current {
            let minutes = (blocked_until.saturating_sub(current) as u64).div_ceil(60);
            return Err(format!(
                "Источник ограничил запросы. Следующая попытка через {minutes} мин. / The source is limiting requests. Retry in {minutes} min."
            ));
        }
        running.insert(id);
        claim
    };
    let _running = Running { state: &state, id };
    let previous_cursor = claim.catalog_cursor.clone();
    let (rows, error, found) = match collect(app, &mut claim, stop).await {
        Ok((rows, message)) => {
            let found = Some(
                rows.iter()
                    .filter(|row| !claim.known.contains(&row.url))
                    .count(),
            );
            (rows, message, found)
        }
        Err(error) => (Vec::new(), Some(error), None),
    };
    let checked = now() + schedule_jitter();
    let mut rejected_batch = None;
    let result = with_db(app.state(), |conn| {
        if stop.is_some_and(Cancellation::requested) {
            return Ok(None);
        }
        let saved = match searches::finish(conn, &claim, checked, &rows, error.as_deref()) {
            // The rejected batch has rolled back. Record the failure without fetching again on the next poll.
            Err(error) if !rows.is_empty() => {
                claim.catalog_cursor = previous_cursor;
                rejected_batch = Some(error.to_string());
                searches::finish(conn, &claim, checked, &[], rejected_batch.as_deref())
            }
            result => result,
        }?;
        Ok(saved.map(|search| (search, found)))
    })?;
    if result.is_some() {
        if let Some(reason) = rejected_batch {
            background(app, "storage", "save_scheduled_post", &reason);
        }
        if let Some(reason) = error {
            let stage = if claim.provider == Provider::Hh {
                "hh"
            } else {
                "search"
            };
            background(app, stage, "scan_vacancy_search", &reason);
            if claim.provider == Provider::Hh && reason == headhunter::CAPTCHA {
                crate::site_alerts::captcha(
                    app,
                    crate::browser_engine::Provider::Hh,
                    crate::site_alerts::Action::Search,
                );
            }
        }
    }
    Ok(result)
}

pub(crate) fn validate(provider: Provider, input: &str, limit: u32) -> Result<(), String> {
    match Source::from(provider) {
        Source::Catalog(board) => job_boards::validate_search(board, input, limit),
        Source::Hh => headhunter::validate_scheduled_search(input, limit),
        Source::Company(board) => boards::validate_search(board, input, limit),
    }
}

#[tauri::command]
pub(crate) fn vacancy_searches(db: Db<'_>, provider: Provider) -> Result<Vec<Search>, String> {
    with_db(db, |conn| searches::list(conn, provider))
}

#[tauri::command]
pub(crate) fn save_vacancy_search(
    db: Db<'_>,
    id: Option<i64>,
    provider: Provider,
    input: String,
    interval_minutes: i64,
    limit: u32,
    enabled: bool,
) -> Result<Search, String> {
    let input = input.trim();
    validate(provider, input, limit)?;
    let settings = Settings {
        provider,
        input,
        interval_minutes,
        limit,
        enabled,
    };
    with_db(db, |conn| {
        searches::save(conn, id, &settings, now() + schedule_jitter())
    })
}

#[tauri::command]
pub(crate) fn remove_vacancy_search(db: Db<'_>, id: i64) -> Result<(), String> {
    with_db(db, |conn| searches::remove(conn, id))
}

#[tauri::command]
pub(crate) async fn scan_vacancy_search(app: AppHandle, id: i64) -> Result<Search, String> {
    run(&app, id, true, None)
        .await?
        .map(|(search, _)| search)
        .ok_or_else(|| MISSING.into())
}

#[tauri::command]
pub(crate) fn vacancy_search_inbox(db: Db<'_>, id: i64) -> Result<Vec<Listing>, String> {
    with_db(db, |conn| searches::inbox(conn, id))
}

#[tauri::command]
pub(crate) fn dismiss_vacancy_search_posts(
    db: Db<'_>,
    id: i64,
    urls: Vec<String>,
) -> Result<(), String> {
    with_db(db, |conn| searches::dismiss(conn, id, &urls))
}
