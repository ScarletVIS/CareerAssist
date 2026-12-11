use crate::{
    Db,
    boards::Listing,
    headhunter, job_boards,
    linkedin_searches::now,
    source_requests::schedule_jitter,
    store::vacancy_searches::{self as searches, Claim, Provider, Search, Settings},
    with_db,
};
use std::{
    collections::{HashMap, HashSet},
    sync::{Mutex, MutexGuard},
    time::Duration,
};
use tauri::{AppHandle, Manager, State};

const BUSY: &str = "Этот поиск уже выполняется. / This search is already running.";
const MISSING: &str =
    "Сохранённый поиск не найден или был изменён. / The saved search was removed or changed.";
const STATE_ERROR: &str =
    "Перезапустите приложение, чтобы возобновить поиск. / Restart the app to resume searches.";

#[derive(Default)]
struct Runtime {
    running: HashSet<i64>,
    tokens: HashMap<i64, String>,
}

#[derive(Default)]
pub(crate) struct Runs(Mutex<Runtime>);

impl Runs {
    fn lock(&self) -> Result<MutexGuard<'_, Runtime>, String> {
        self.0.lock().map_err(|_| STATE_ERROR.into())
    }
}

struct Running<'a> {
    state: &'a Runs,
    id: i64,
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        if let Ok(mut runtime) = self.state.lock() {
            runtime.running.remove(&self.id);
        }
    }
}

fn board_provider(provider: Provider) -> Option<job_boards::Provider> {
    match provider {
        Provider::Hh => None,
        Provider::Geekjob => Some(job_boards::Provider::Geekjob),
        Provider::Getmatch => Some(job_boards::Provider::Getmatch),
    }
}

async fn collect(
    app: &AppHandle,
    claim: &Claim,
    token: &str,
) -> Result<(Vec<Listing>, Option<String>), String> {
    match board_provider(claim.provider) {
        Some(provider) => {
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
        None => {
            let rows = headhunter::scheduled_vacancies(
                app,
                &claim.input,
                claim.contact.as_deref().unwrap_or_default(),
                token,
                claim.limit,
            )
            .await?;
            Ok((rows, None))
        }
    }
}

async fn run(app: &AppHandle, id: i64, manual: bool) -> Result<Option<Search>, String> {
    let state = app.state::<Runs>();
    let (claim, token) = {
        let mut runtime = state.lock()?;
        if runtime.running.contains(&id) {
            return if manual { Err(BUSY.into()) } else { Ok(None) };
        }
        let current = now();
        let Some((claim, blocked_until)) = with_db(app.state(), |conn| {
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
        let token = match claim.provider {
            Provider::Hh => runtime
                .tokens
                .get(&id)
                .cloned()
                .unwrap_or_else(|| std::env::var("CAREERASSIST_HH_TOKEN").unwrap_or_default()),
            _ => String::new(),
        };
        runtime.running.insert(id);
        (claim, token)
    };
    let _running = Running { state: &state, id };
    let (rows, error) = match collect(app, &claim, &token).await {
        Ok(result) => result,
        Err(error) => (Vec::new(), Some(error)),
    };
    let checked = now() + schedule_jitter();
    with_db(app.state(), |conn| {
        match searches::finish(conn, &claim, checked, &rows, error.as_deref()) {
            // The rejected batch has rolled back. Record the failure without fetching again on the next poll.
            Err(error) if !rows.is_empty() => {
                searches::finish(conn, &claim, checked, &[], Some(&error.to_string()))
            }
            result => result,
        }
    })
}

pub(crate) fn start(app: AppHandle) {
    for provider in Provider::ALL {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            loop {
                if let Ok(due) = with_db(app.state(), |conn| searches::due(conn, provider, now())) {
                    for id in due {
                        let _ = run(&app, id, false).await;
                    }
                }
                tokio::time::sleep(Duration::from_secs(30)).await;
            }
        });
    }
}

#[tauri::command]
pub(crate) fn vacancy_searches(db: Db<'_>, provider: Provider) -> Result<Vec<Search>, String> {
    with_db(db, |conn| searches::list(conn, provider))
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub(crate) fn save_vacancy_search(
    db: Db<'_>,
    state: State<'_, Runs>,
    id: Option<i64>,
    provider: Provider,
    input: String,
    interval_minutes: i64,
    limit: u32,
    enabled: bool,
    contact: Option<String>,
    token: Option<String>,
) -> Result<Search, String> {
    let input = input.trim();
    let contact = contact.as_deref().map(str::trim);
    let token = token.as_deref().map(str::trim);
    let contact = match board_provider(provider) {
        Some(board) => {
            job_boards::validate_search(board, input, limit)?;
            None
        }
        None => {
            let contact = contact.unwrap_or_default();
            headhunter::validate_scheduled_search(
                input,
                contact,
                token.unwrap_or_default(),
                limit,
            )?;
            Some(contact)
        }
    };
    let settings = Settings {
        provider,
        input,
        interval_minutes,
        limit,
        enabled,
        contact,
    };
    let mut runtime = state.lock()?;
    let saved = with_db(db, |conn| {
        searches::save(conn, id, &settings, now() + schedule_jitter())
    })?;
    // An omitted token keeps the current in-memory override, and an empty token removes it.
    if provider == Provider::Hh
        && let Some(token) = token
    {
        if token.is_empty() {
            runtime.tokens.remove(&saved.id);
        } else {
            runtime.tokens.insert(saved.id, token.to_owned());
        }
    }
    Ok(saved)
}

#[tauri::command]
pub(crate) fn remove_vacancy_search(
    db: Db<'_>,
    state: State<'_, Runs>,
    id: i64,
) -> Result<(), String> {
    let mut runtime = state.lock()?;
    with_db(db, |conn| searches::remove(conn, id))?;
    runtime.tokens.remove(&id);
    Ok(())
}

#[tauri::command]
pub(crate) async fn scan_vacancy_search(app: AppHandle, id: i64) -> Result<Search, String> {
    run(&app, id, true).await?.ok_or_else(|| MISSING.into())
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
