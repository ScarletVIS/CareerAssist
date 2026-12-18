use crate::{
    ai::vacancy::{AutomaticAnalysisError, AutomaticAnalysisOptions, analyze_scheduled_posting},
    diagnostics::background,
    linkedin_searches::{self, now},
    search_limits::Queues,
    source_requests::RequestMode,
    store::{
        self,
        intake::Review,
        scheduled_sources::{
            self as sources, CheckPhase, CheckProgress, Mode, Provider, Settings, Source,
        },
    },
    telegram_channels, vacancy_searches, with_db,
};
use futures_util::{StreamExt, stream::FuturesUnordered};
use serde::Serialize;
use std::{
    collections::{BTreeSet, HashMap, hash_map::Entry},
    sync::{Mutex, MutexGuard},
    time::{Duration, Instant},
};
use tauri::{AppHandle, Manager};
use tokio::sync::watch;

const BUSY: &str = "Источник уже проверяется. / A check is already running for this source.";
const UNAVAILABLE: &str =
    "Перезапустите приложение, чтобы возобновить поиск. / Restart the app to resume searches.";
const ANALYSIS_RETRY_DELAY: Duration = Duration::from_secs(5 * 60);

type Key = (Provider, i64);
// A background download and a saved-post batch may overlap, even for one source.
// A manual check owns both stages and reports one combined result.
type Controls = HashMap<(Key, CheckKind), Control>;

struct Control {
    stop: watch::Sender<bool>,
    progress: watch::Receiver<CheckProgress>,
}

#[derive(Default)]
struct CheckCounts {
    found: Option<usize>,
    imported: usize,
    linkedin_ready: Option<LinkedinReady>,
    linkedin_urls: Vec<String>,
    analysis_failed: bool,
    error: Option<String>,
    cancelled: bool,
}

#[derive(Serialize)]
pub(crate) struct LinkedinReady {
    id: i64,
    name: String,
    count: usize,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SyncResult {
    imported: usize,
    linkedin_ready: Vec<LinkedinReady>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ScanResult {
    source: Option<Source>,
    found: Option<usize>,
    imported: usize,
    linkedin_ready: usize,
    error: Option<String>,
    cancelled: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum CheckKind {
    Manual,
    Scheduled,
    Queued,
}

struct AnalysisRetry {
    deadline: Instant,
    message: String,
}

#[derive(Default)]
struct QueueRetries {
    options: Option<AutomaticAnalysisOptions>,
    telegram_analysis_channels: BTreeSet<i64>,
    retry_after: HashMap<Key, AnalysisRetry>,
}

impl QueueRetries {
    fn configure(
        &mut self,
        options: Option<AutomaticAnalysisOptions>,
        telegram_analysis_channels: Option<BTreeSet<i64>>,
        generation: &watch::Sender<u64>,
    ) -> u64 {
        let options_changed = self.options != options;
        if options_changed {
            self.options = options;
            self.retry_after.clear();
        }
        let channels_changed = telegram_analysis_channels
            .filter(|channels| *channels != self.telegram_analysis_channels)
            .is_some_and(|channels| {
                self.retry_after.retain(|(provider, id), _| {
                    *provider != Provider::Telegram || channels.contains(id)
                });
                self.telegram_analysis_channels = channels;
                true
            });
        if options_changed || channels_changed {
            generation.send_modify(|value| *value += 1);
        }
        self.retry_after
            .retain(|_, retry| retry.deadline > Instant::now());
        *generation.borrow()
    }

    fn defer(&mut self, key: Key, message: &str) {
        self.retry_after.insert(
            key,
            AnalysisRetry {
                deadline: Instant::now() + ANALYSIS_RETRY_DELAY,
                message: message.chars().take(1000).collect(),
            },
        );
    }

    fn can_analyze(&self, key: Key) -> bool {
        let (provider, id) = key;
        !self.retry_after.contains_key(&key)
            && (provider != Provider::Telegram || self.telegram_analysis_channels.contains(&id))
    }
}

#[derive(Default)]
pub(crate) struct Runs {
    controls: Mutex<Controls>,
    sync: tokio::sync::Mutex<()>,
    sync_linkedin: tokio::sync::Mutex<()>,
    scheduled_hh: tokio::sync::Mutex<()>,
    scheduled_linkedin: tokio::sync::Mutex<()>,
    retries: Mutex<QueueRetries>,
    analysis_generation: watch::Sender<u64>,
}

pub(crate) struct Cancellation {
    stop: watch::Receiver<bool>,
    progress: watch::Sender<CheckProgress>,
    settings: Option<(watch::Receiver<u64>, u64)>,
}

impl Cancellation {
    pub(crate) fn requested(&self) -> bool {
        *self.stop.borrow()
    }

    pub(crate) fn uses_current_analysis_settings(&self) -> bool {
        self.settings
            .as_ref()
            .is_none_or(|(current, generation)| *current.borrow() == *generation)
    }

    pub(crate) async fn analysis_slot<'a>(
        &self,
        queues: &'a Queues,
        manual: bool,
    ) -> Option<crate::search_limits::AnalysisSlot<'a>> {
        let Some((current, version)) = &self.settings else {
            return Some(queues.analysis_slot(manual).await);
        };
        let mut current = current.clone();
        tokio::select! {
            biased;
            _ = current.wait_for(|value| value != version) => None,
            permit = queues.analysis_slot(manual) => Some(permit),
        }
    }

    pub(crate) fn phase(&self, phase: CheckPhase) {
        self.progress.send_replace(CheckProgress {
            phase,
            processed: 0,
            total: None,
        });
    }

    pub(crate) fn report_analysis(&self, processed: usize, total: usize) {
        self.report_progress(CheckPhase::Analyzing, processed, total);
    }

    pub(crate) fn report_companies(&self, processed: usize, total: usize) {
        self.report_progress(CheckPhase::Fetching, processed, total);
    }

    fn report_progress(&self, phase: CheckPhase, processed: usize, total: usize) {
        self.progress.send_replace(CheckProgress {
            phase,
            processed,
            total: Some(total),
        });
    }
}

struct Running<'a> {
    runs: &'a Runs,
    key: (Key, CheckKind),
}

impl Runs {
    fn lock(&self) -> Result<MutexGuard<'_, Controls>, String> {
        self.controls.lock().map_err(|_| UNAVAILABLE.into())
    }

    fn retries(&self) -> Result<MutexGuard<'_, QueueRetries>, String> {
        self.retries.lock().map_err(|_| UNAVAILABLE.into())
    }

    // Space out simultaneous schedules for one site. Manual checks bypass
    // this wait and no download slot is held until the start is due.
    async fn scheduled_start(&self, provider: Provider) -> Option<tokio::sync::MutexGuard<'_, ()>> {
        let guard = match provider {
            Provider::Hh => self.scheduled_hh.lock().await,
            Provider::Linkedin => self.scheduled_linkedin.lock().await,
            _ => return None,
        };
        if provider == Provider::Linkedin {
            crate::linkedin::wait_for_background_start().await;
        } else {
            RequestMode::Scheduled.wait(None).await;
        }
        Some(guard)
    }

    fn sync_lock(&self, linkedin_only: bool) -> &tokio::sync::Mutex<()> {
        if linkedin_only {
            &self.sync_linkedin
        } else {
            &self.sync
        }
    }

    fn claim(
        &self,
        key: Key,
        kind: CheckKind,
        generation: Option<u64>,
    ) -> Result<Option<(Running<'_>, Cancellation)>, String> {
        let mut controls = self.lock()?;
        if controls.contains_key(&(key, CheckKind::Manual))
            || (kind == CheckKind::Manual && controls_for(&controls, key).next().is_some())
        {
            return Ok(None);
        }
        let key = (key, kind);
        let Entry::Vacant(entry) = controls.entry(key) else {
            return Ok(None);
        };
        let (stop, receiver) = watch::channel(false);
        let (report, progress) = watch::channel(CheckProgress {
            phase: CheckPhase::WaitingFetch,
            processed: 0,
            total: None,
        });
        entry.insert(Control { stop, progress });
        Ok(Some((
            Running { runs: self, key },
            Cancellation {
                stop: receiver,
                progress: report,
                settings: generation.map(|value| (self.analysis_generation.subscribe(), value)),
            },
        )))
    }
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        if let Ok(mut controls) = self.runs.lock() {
            controls.remove(&self.key);
        }
    }
}

fn with_active_db<T>(
    app: &AppHandle,
    stop: &Cancellation,
    action: impl FnOnce(&mut rusqlite::Connection) -> store::Result<T>,
) -> Result<Option<T>, String> {
    with_db(app.state(), |conn| {
        if stop.requested() {
            return Ok(None);
        }
        action(conn).map(Some)
    })
}

fn controls_for(controls: &Controls, key: Key) -> impl Iterator<Item = &Control> {
    [CheckKind::Manual, CheckKind::Scheduled, CheckKind::Queued]
        .into_iter()
        .filter_map(move |kind| controls.get(&(key, kind)))
}

fn is_running(controls: &Controls, key: Key) -> bool {
    controls_for(controls, key).any(|control| !*control.stop.borrow())
}

fn apply_progress(source: &mut Source, controls: &Controls) {
    let mut active = controls_for(controls, (source.provider, source.id))
        .filter(|control| !*control.stop.borrow())
        .map(|control| *control.progress.borrow());
    source.progress = active.next();
    source.analysis_progress = active.next();
    source.running = source.progress.is_some();
}

#[tauri::command]
pub(crate) fn scheduled_sources(app: AppHandle) -> Result<Vec<Source>, String> {
    let runs = app.state::<Runs>();
    let controls = runs.lock()?;
    let mut entries = with_db(app.state(), |conn| sources::list(conn))?;
    let telegram_deadline = app.state::<Queues>().telegram_deadline();
    let retries = runs.retries()?;
    for entry in &mut entries {
        // A concurrent successful download can clear last_error before an AI retry.
        if entry.last_error.is_none()
            && entry.pending > 0
            && let Some(retry) = retries.retry_after.get(&(entry.provider, entry.id))
            && retry.deadline > Instant::now()
        {
            entry.last_error = Some(retry.message.clone());
        }
        if entry.provider == Provider::Telegram
            && let Some(until) = telegram_deadline
        {
            entry.blocked_until = Some(until);
            if entry.mode == Mode::Active {
                entry.next_run = entry.next_run.max(Some(until));
            }
        }
        apply_progress(entry, &controls);
    }
    Ok(entries)
}

#[tauri::command]
pub(crate) fn add_telegram_sources(
    db: crate::Db<'_>,
    channels: Vec<sources::TelegramSource>,
    filter: String,
    interval: i64,
    limit: u32,
) -> Result<Vec<Source>, String> {
    with_db(db, |conn| {
        sources::add_telegram_sources(conn, &channels, &filter, interval, limit)
    })
}

#[tauri::command]
pub(crate) fn save_scheduled_source(app: AppHandle, source: Settings) -> Result<Source, String> {
    let runs = app.state::<Runs>();
    let controls = runs.lock()?;
    if source
        .id
        .is_some_and(|id| is_running(&controls, (source.provider, id)))
    {
        return Err(BUSY.into());
    }
    with_db(app.state(), |conn| sources::save(conn, &source, now()))
}

#[tauri::command]
pub(crate) fn set_scheduled_source_mode(
    app: AppHandle,
    provider: Provider,
    id: i64,
    mode: Mode,
) -> Result<Source, String> {
    let runs = app.state::<Runs>();
    let controls = runs.lock()?;
    let key = (provider, id);
    with_db(app.state(), |conn| {
        let mut source = sources::set_mode(conn, provider, id, mode, now())?;
        for control in controls_for(&controls, key) {
            let waiting = matches!(
                control.progress.borrow().phase,
                CheckPhase::WaitingFetch | CheckPhase::WaitingAnalysis
            );
            if mode == Mode::Stopped || (mode == Mode::Paused && waiting) {
                // Set the flag under the DB lock. An import already committed can remain visible.
                control.stop.send_replace(true);
            }
        }
        apply_progress(&mut source, &controls);
        Ok(source)
    })
}

#[tauri::command]
pub(crate) fn remove_scheduled_source(
    app: AppHandle,
    provider: Provider,
    id: i64,
) -> Result<(), String> {
    let runs = app.state::<Runs>();
    let controls = runs.lock()?;
    with_db(app.state(), |conn| {
        sources::remove(conn, provider, id)?;
        for control in controls_for(&controls, (provider, id)) {
            control.stop.send_replace(true);
        }
        Ok(())
    })
}

struct BoardCheck {
    found: Option<usize>,
    new_linkedin_urls: Vec<String>,
}

// Keep only the first failure per import batch, just like the source status.
// One bad response must not fill the diagnostic log with every pending post.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ImportFailure {
    Analysis(String),
    Storage(String),
}

impl ImportFailure {
    pub(crate) fn report(self, app: &AppHandle, provider: Provider) -> String {
        let telegram = provider == Provider::Telegram;
        let (stage, operation, reason) = match (self, telegram) {
            (Self::Analysis(error), true) => ("ai", "analyze_telegram", error),
            (Self::Analysis(error), false) => ("ai", "analyze_scheduled_posting", error),
            (Self::Storage(error), true) => ("storage", "save_telegram_post", error),
            (Self::Storage(error), false) => ("storage", "save_scheduled_post", error),
        };
        background(app, stage, operation, &reason);
        reason
    }
}

async fn check_boards(
    app: &AppHandle,
    entry: &Source,
    manual: bool,
    stop: &Cancellation,
) -> Result<Option<BoardCheck>, String> {
    match entry.provider {
        Provider::Linkedin => Ok(
            linkedin_searches::run_saved(app, entry.id, manual, Some(stop))
                .await?
                .map(|result| BoardCheck {
                    found: result.found,
                    new_linkedin_urls: result.new_urls,
                }),
        ),
        Provider::Telegram => unreachable!("Telegram uses the channel checker"),
        _ => Ok(vacancy_searches::run(app, entry.id, manual, Some(stop))
            .await?
            .map(|(_, found)| BoardCheck {
                found,
                new_linkedin_urls: Vec::new(),
            })),
    }
}

async fn import_queue(
    app: &AppHandle,
    entry: &Source,
    options: Option<&AutomaticAnalysisOptions>,
    language: &str,
    stop: &Cancellation,
    manual: bool,
    imported: &mut usize,
) -> Result<Option<String>, String> {
    let Some(pending) = with_active_db(app, stop, |conn| {
        sources::pending_board_urls(conn, entry.provider, entry.id, entry.limit)
    })?
    else {
        return Ok(None);
    };
    let mut error = None;
    let total = pending.len();
    let queues = app.state::<Queues>();
    for (processed, url) in pending.into_iter().enumerate() {
        let _analysis = if options.is_some() {
            stop.report_progress(CheckPhase::WaitingAnalysis, processed, total);
            let Some(slot) = stop.analysis_slot(&queues, manual).await else {
                break;
            };
            stop.report_analysis(processed, total);
            Some(slot)
        } else {
            stop.report_progress(CheckPhase::Saving, processed, total);
            None
        };
        if !stop.uses_current_analysis_settings() {
            break;
        }
        let original = match with_active_db(app, stop, |conn| {
            sources::pending_board_draft(conn, entry.provider, entry.id, &url)
        })? {
            Some(Some(draft)) => draft,
            Some(None) => continue,
            None => break,
        };
        let defer = || {
            with_active_db(app, stop, |conn| {
                sources::mark_attempt(conn, entry.provider, entry.id, &original.url, now())
            })
        };
        let analyzed = if let Some(options) = options {
            match analyze_scheduled_posting(app, options, &original, language).await {
                Ok(value) => Some(value),
                Err(AutomaticAnalysisError::Provider(message)) => {
                    error.get_or_insert(ImportFailure::Analysis(message));
                    break;
                }
                Err(AutomaticAnalysisError::Post(message)) => {
                    defer()?;
                    error.get_or_insert(ImportFailure::Analysis(message));
                    continue;
                }
            }
        } else {
            None
        };
        let result = with_active_db(app, stop, |conn| {
            let (draft, review) =
                analyzed
                    .as_ref()
                    .map_or((&original, Review::default()), |analysis| {
                        (
                            &analysis.draft,
                            Review {
                                original: Some(&original),
                                analysis: Some(&analysis.analysis),
                                requirements: analysis.requirements.as_ref(),
                            },
                        )
                    });
            sources::save_board_post(conn, entry.provider, entry.id, &original, draft, review)
        });
        match result {
            Ok(Some(true)) => *imported += 1,
            Ok(Some(false)) => (),
            Ok(None) => break,
            Err(message) => {
                defer()?;
                error.get_or_insert(ImportFailure::Storage(message));
            }
        }
    }
    Ok(error.map(|failure| failure.report(app, entry.provider)))
}

async fn run_check(
    app: &AppHandle,
    key: Key,
    kind: CheckKind,
    options: Option<&AutomaticAnalysisOptions>,
    language: &str,
    stop: &Cancellation,
    counts: &mut CheckCounts,
) -> Result<(), String> {
    let (provider, id) = key;
    let Some(entry) = with_active_db(app, stop, |conn| sources::get(conn, provider, id))? else {
        return Ok(());
    };
    let manual = kind == CheckKind::Manual;
    if (!manual && entry.mode != Mode::Active) || (kind == CheckKind::Queued && entry.pending == 0)
    {
        return Ok(());
    }
    let mut new_linkedin_urls = Vec::new();
    counts.error = if provider == Provider::Telegram {
        let Some(result) = telegram_channels::run_source(
            app,
            &entry,
            kind,
            options,
            language,
            stop,
            &mut counts.imported,
        )
        .await?
        else {
            return Ok(());
        };
        counts.found = result.found;
        counts.analysis_failed = result.analysis_failed;
        result.error
    } else {
        let fetch_error = if kind == CheckKind::Queued {
            None
        } else {
            let runs = app.state::<Runs>();
            let _scheduled = if manual {
                None
            } else {
                runs.scheduled_start(provider).await
            };
            let queues = app.state::<Queues>();
            let _fetch = queues.fetch(provider, manual).await;
            stop.phase(CheckPhase::Fetching);
            match check_boards(app, &entry, manual, stop).await {
                Ok(Some(checked)) => {
                    counts.found = checked.found;
                    new_linkedin_urls = checked.new_linkedin_urls;
                    let Some(fetched) =
                        with_active_db(app, stop, |conn| sources::get(conn, provider, id))?
                    else {
                        return Ok(());
                    };
                    fetched.last_error
                }
                Ok(None) if !manual => return Ok(()),
                Ok(None) => None,
                Err(error) if manual => {
                    background(app, "search", "scan_scheduled_source", &error);
                    Some(error)
                }
                Err(error) => return Err(error),
            }
        };
        let import_without_ai =
            provider.can_import_without_ai() && app.state::<Runs>().retries()?.options.is_none();
        let verification = matches!(
            fetch_error.as_deref(),
            Some(
                crate::linkedin::CAPTCHA
                    | crate::linkedin_browser::LOGIN
                    | crate::headhunter::CAPTCHA
            )
        );
        let analysis_error = if !verification && (options.is_some() || import_without_ai) {
            import_queue(
                app,
                &entry,
                options,
                language,
                stop,
                manual,
                &mut counts.imported,
            )
            .await?
        } else {
            None
        };
        counts.analysis_failed = analysis_error.is_some();
        analysis_error.or(fetch_error)
    };
    with_active_db(app, stop, |conn| {
        if !new_linkedin_urls.is_empty() {
            let count = store::linkedin_searches::count_reviewable(conn, id, &new_linkedin_urls)?;
            if count > 0 {
                counts.linkedin_urls = new_linkedin_urls;
                counts.linkedin_ready = Some(LinkedinReady {
                    id,
                    name: if entry.name.is_empty() {
                        entry.query
                    } else {
                        entry.name
                    },
                    count,
                });
            }
        }
        if kind == CheckKind::Queued {
            sources::record_queue_result(
                conn,
                provider,
                id,
                counts.imported,
                counts.error.as_deref(),
            )
        } else {
            sources::record(
                conn,
                provider,
                id,
                now(),
                counts.found,
                counts.imported,
                counts.error.as_deref(),
            )
        }
    })?;
    Ok(())
}

async fn run(
    app: &AppHandle,
    key: Key,
    kind: CheckKind,
    options: Option<&AutomaticAnalysisOptions>,
    language: &str,
    generation: Option<u64>,
) -> Result<CheckCounts, String> {
    let runs = app.state::<Runs>();
    let Some((_running, stop)) = runs.claim(key, kind, generation)? else {
        return if kind == CheckKind::Manual {
            Err(BUSY.into())
        } else {
            Ok(CheckCounts::default())
        };
    };
    if kind == CheckKind::Queued {
        stop.phase(if options.is_some() {
            CheckPhase::WaitingAnalysis
        } else {
            CheckPhase::Saving
        });
    }
    let mut signal = stop.stop.clone();
    let mut counts = CheckCounts::default();
    let result = tokio::select! {
        biased;
        _ = signal.wait_for(|stopped| *stopped) => Ok(()),
        result = run_check(app, key, kind, options, language, &stop, &mut counts) => result,
    };
    counts.cancelled = stop.requested();
    if counts.cancelled {
        return Ok(counts);
    }
    match result {
        Err(error)
            if kind != CheckKind::Queued && counts.imported == 0 && counts.found.is_none() =>
        {
            Err(error)
        }
        result => {
            if let Err(error) = result {
                counts.analysis_failed = true;
                let (provider, id) = key;
                with_active_db(app, &stop, |conn| {
                    if kind == CheckKind::Queued {
                        return sources::record_queue_result(
                            conn,
                            provider,
                            id,
                            counts.imported,
                            Some(&error),
                        );
                    }
                    sources::record(
                        conn,
                        provider,
                        id,
                        now(),
                        counts.found,
                        counts.imported,
                        Some(&error),
                    )
                })?;
                counts.error = Some(ImportFailure::Storage(error).report(app, provider));
            }
            Ok(counts)
        }
    }
}

#[tauri::command]
pub(crate) async fn scan_scheduled_source(
    app: AppHandle,
    provider: Provider,
    id: i64,
    options: Option<AutomaticAnalysisOptions>,
    language: String,
    analyze_telegram: Option<bool>,
) -> Result<ScanResult, String> {
    let runs = app.state::<Runs>();
    let generation = runs
        .retries()?
        .configure(options.clone(), None, &runs.analysis_generation);
    let options = options
        .as_ref()
        .filter(|_| provider != Provider::Telegram || analyze_telegram == Some(true));
    let counts = run(
        &app,
        (provider, id),
        CheckKind::Manual,
        options,
        &language,
        Some(generation),
    )
    .await?;
    if options.is_some() && !counts.cancelled && !counts.analysis_failed && counts.imported > 0 {
        runs.retries()?.retry_after.remove(&(provider, id));
    }
    let source = (!counts.cancelled)
        .then(|| with_db(app.state(), |conn| sources::get(conn, provider, id)))
        .transpose()?;
    Ok(ScanResult {
        source,
        found: counts.found,
        imported: counts.imported,
        linkedin_ready: counts.linkedin_ready.map_or(0, |ready| ready.count),
        error: counts.error,
        cancelled: counts.cancelled,
    })
}

// A model name or key may still be mid-edit. Revoke queued requests immediately
// without starting a new analysis from an incomplete setting on each keystroke.
#[tauri::command]
pub(crate) fn invalidate_search_analysis(runs: tauri::State<'_, Runs>) {
    crate::apply_letter::invalidate_settings();
    runs.analysis_generation
        .send_modify(|generation| *generation += 1);
}

#[tauri::command]
pub(crate) async fn sync_scheduled_sources(
    app: AppHandle,
    options: Option<AutomaticAnalysisOptions>,
    language: String,
    linkedin_only: Option<bool>,
    telegram_analysis_channels: Option<BTreeSet<i64>>,
) -> Result<SyncResult, String> {
    let runs = app.state::<Runs>();
    let generation = runs.retries()?.configure(
        options.clone(),
        Some(telegram_analysis_channels.unwrap_or_default()),
        &runs.analysis_generation,
    );
    let sync =
        |linkedin_only| sync_sources(&app, options.as_ref(), &language, generation, linkedin_only);
    if let Some(linkedin_only) = linkedin_only {
        return sync(linkedin_only).await;
    }
    let (linkedin, other) = tokio::join!(sync(true), sync(false));
    let linkedin = linkedin?;
    let other = other?;
    Ok(SyncResult {
        imported: linkedin.imported + other.imported,
        linkedin_ready: linkedin.linkedin_ready,
    })
}

async fn sync_sources(
    app: &AppHandle,
    options: Option<&AutomaticAnalysisOptions>,
    language: &str,
    generation: u64,
    linkedin_only: bool,
) -> Result<SyncResult, String> {
    let runs = app.state::<Runs>();
    let Ok(_sync) = runs.sync_lock(linkedin_only).try_lock() else {
        return Ok(SyncResult::default());
    };
    let (mut due, queued) = with_db(app.state(), |conn| {
        let due = sources::due(conn, now())?;
        let queued = sources::queued(conn, options.is_none())?;
        Ok((due, queued))
    })?;
    if app.state::<Queues>().telegram_deadline().is_some() {
        due.retain(|(provider, _)| *provider != Provider::Telegram);
    }
    // Existing batches can proceed even while a new fetch is waiting for its turn.
    // For a first fetch, pick up its newly persisted posts without waiting for a tick.
    let checks = queued
        .iter()
        .copied()
        .filter(|key| options.is_some() || !due.contains(key))
        .map(|key| (key, CheckKind::Queued))
        .chain(due.iter().copied().map(|key| (key, CheckKind::Scheduled)))
        .filter(|((provider, _), _)| (*provider == Provider::Linkedin) == linkedin_only);
    let mut pending = FuturesUnordered::new();
    for (key, kind) in checks {
        let can_analyze = {
            let retries = runs.retries()?;
            if *runs.analysis_generation.borrow() != generation {
                break;
            }
            retries.can_analyze(key)
        };
        if !can_analyze && kind == CheckKind::Queued {
            continue;
        }
        let options = options.filter(|_| can_analyze);
        let follow_up = kind == CheckKind::Scheduled && options.is_some() && !queued.contains(&key);
        pending.push(async move {
            let analysis = if kind == CheckKind::Queued {
                options
            } else {
                None
            };
            let mut result = run(app, key, kind, analysis, language, Some(generation))
                .await
                .inspect_err(|error| background(app, "search", "sync_scheduled_sources", error));
            if follow_up
                && let Ok(counts) = &mut result
                && counts.found.is_some()
                && !counts.cancelled
                && let Ok(batch) = run(
                    app,
                    key,
                    CheckKind::Queued,
                    options,
                    language,
                    Some(generation),
                )
                .await
                .inspect_err(|error| background(app, "search", "sync_scheduled_sources", error))
            {
                counts.imported += batch.imported;
                counts.analysis_failed = batch.analysis_failed;
                if batch.analysis_failed {
                    counts.error = batch.error;
                }
                if let Some(ready) = &mut counts.linkedin_ready {
                    ready.count = with_db(app.state(), |conn| {
                        store::linkedin_searches::count_reviewable(
                            conn,
                            key.1,
                            &counts.linkedin_urls,
                        )
                    })
                    .inspect_err(|error| background(app, "storage", "count_linkedin_posts", error))
                    .unwrap_or(ready.count);
                    if ready.count == 0 {
                        counts.linkedin_ready = None;
                    }
                }
            }
            (key, result)
        });
    }
    drop(_sync);
    let mut summary = SyncResult::default();
    while let Some((key, result)) = pending.next().await {
        let Ok(counts) = result else { continue };
        summary.imported += counts.imported;
        summary.linkedin_ready.extend(counts.linkedin_ready);
        if counts.analysis_failed && counts.imported == 0 {
            let mut retries = runs.retries()?;
            if *runs.analysis_generation.borrow() == generation
                && let Some(error) = counts.error
            {
                retries.defer(key, &error);
            }
        }
    }
    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn hh_schedules_wait_separately_and_cancellation_releases_the_next_check() {
        let runs = Runs::default();
        let before = tokio::time::Instant::now();
        {
            let mut waiting = Box::pin(runs.scheduled_start(Provider::Hh));
            assert!(futures_util::poll!(&mut waiting).is_pending());
            assert!(runs.scheduled_hh.try_lock().is_err());
            assert!(runs.scheduled_linkedin.try_lock().is_ok());
            assert!(runs.scheduled_start(Provider::Geekjob).await.is_none());
            assert_eq!(before.elapsed(), Duration::ZERO);
        }
        for _ in 0..2 {
            let start = tokio::time::Instant::now();
            let _guard = runs.scheduled_start(Provider::Hh).await.unwrap();
            assert!(
                (Duration::from_secs(1)..Duration::from_millis(3002)).contains(&start.elapsed())
            );
        }
    }

    #[test]
    fn linkedin_wait_does_not_lock_sync_for_other_sources() {
        let runs = Runs::default();
        let _linkedin = runs.sync_lock(true).try_lock().unwrap();
        let _other = runs.sync_lock(false).try_lock().unwrap();
        assert!(runs.sync_lock(true).try_lock().is_err());
        assert!(runs.sync_lock(false).try_lock().is_err());
    }

    #[test]
    fn changing_ai_settings_resets_backoff_and_prevents_more_requests_with_old_options() {
        let runs = Runs::default();
        let key = (Provider::Linkedin, 1);
        let codex: AutomaticAnalysisOptions =
            serde_json::from_str(r#"{"provider":"codex"}"#).unwrap();
        let ollama = serde_json::from_str(r#"{"provider":"ollama","model":"test"}"#).unwrap();
        let mut retries = runs.retries().unwrap();
        let generation = retries.configure(Some(codex.clone()), None, &runs.analysis_generation);
        let (_running, stop) = runs
            .claim(key, CheckKind::Scheduled, Some(generation))
            .unwrap()
            .unwrap();
        retries.defer(key, "Offline");
        assert_eq!(
            retries.configure(Some(codex), None, &runs.analysis_generation),
            generation
        );
        assert!(retries.retry_after.contains_key(&key));
        assert!(stop.uses_current_analysis_settings());

        assert_ne!(
            retries.configure(Some(ollama), None, &runs.analysis_generation),
            generation
        );
        assert!(retries.retry_after.is_empty());
        assert!(!stop.uses_current_analysis_settings());
        assert!(!stop.requested());
    }

    #[test]
    fn background_analysis_respects_telegram_opt_in_and_revocation() {
        let runs = Runs::default();
        let telegram = (Provider::Telegram, 4);
        let mut retries = runs.retries().unwrap();
        assert!(!retries.can_analyze(telegram));
        assert!(retries.can_analyze((Provider::Hh, 4)));

        let generation =
            retries.configure(None, Some(BTreeSet::from([4])), &runs.analysis_generation);
        assert!(retries.can_analyze(telegram));
        assert!(!retries.can_analyze((Provider::Telegram, 5)));
        let (_running, stop) = runs
            .claim(telegram, CheckKind::Scheduled, Some(generation))
            .unwrap()
            .unwrap();
        assert_eq!(
            retries.configure(None, None, &runs.analysis_generation),
            generation
        );
        assert!(stop.uses_current_analysis_settings());

        retries.configure(None, Some(BTreeSet::new()), &runs.analysis_generation);
        assert!(!retries.can_analyze(telegram));
        assert!(!stop.uses_current_analysis_settings());
    }

    #[tokio::test]
    async fn same_channel_can_fetch_again_during_analysis_without_duplicate_jobs() {
        let runs = Runs::default();
        let key = (Provider::Telegram, 9);
        let (_batch, analysis) = runs
            .claim(key, CheckKind::Queued, Some(0))
            .unwrap()
            .unwrap();
        let (_fetch, fetch) = runs
            .claim(key, CheckKind::Scheduled, Some(0))
            .unwrap()
            .unwrap();
        analysis.report_analysis(1, 3);
        fetch.phase(CheckPhase::Fetching);
        for kind in [CheckKind::Manual, CheckKind::Scheduled, CheckKind::Queued] {
            assert!(runs.claim(key, kind, None).unwrap().is_none());
        }
        let controls = runs.lock().unwrap();
        assert_eq!(controls_for(&controls, key).count(), 2);
        for control in controls_for(&controls, key) {
            control.stop.send_replace(true);
        }
        assert!(analysis.requested() && fetch.requested());
        assert!(!is_running(&controls, key));
    }

    #[tokio::test]
    async fn changing_consent_cancels_a_waiter_without_sending_to_the_old_model() {
        let profile = tempfile::tempdir().unwrap();
        let queues = Queues::load(profile.path());
        let _busy = queues.analysis_slot(false).await;
        let runs = Runs::default();
        let key = (Provider::Telegram, 1);
        let (_batch, stop) = runs
            .claim(key, CheckKind::Queued, Some(0))
            .unwrap()
            .unwrap();
        let mut waiting = Box::pin(stop.analysis_slot(&queues, false));
        assert!(futures_util::poll!(&mut waiting).is_pending());
        runs.analysis_generation.send_replace(1);
        assert!(waiting.await.is_none());
    }

    #[tokio::test]
    async fn stop_wakes_the_runner_and_blocks_another_check_until_the_first_releases() {
        let runs = Runs::default();
        let key = (Provider::Linkedin, 1);
        let (running, stop) = runs
            .claim(key, CheckKind::Scheduled, None)
            .unwrap()
            .unwrap();
        assert!(
            runs.claim(key, CheckKind::Scheduled, None)
                .unwrap()
                .is_none()
        );
        assert!(
            runs.lock().unwrap()[&(key, CheckKind::Scheduled)]
                .progress
                .borrow()
                .total
                .is_none()
        );
        stop.report_analysis(2, 5);
        {
            let controls = runs.lock().unwrap();
            let progress = controls[&(key, CheckKind::Scheduled)].progress.borrow();
            assert!(matches!(progress.phase, CheckPhase::Analyzing));
            assert_eq!((progress.processed, progress.total), (2, Some(5)));
        }
        let mut signal = stop.stop.clone();
        runs.lock().unwrap()[&(key, CheckKind::Scheduled)]
            .stop
            .send_replace(true);
        tokio::time::timeout(
            std::time::Duration::from_secs(1),
            signal.wait_for(|stopped| *stopped),
        )
        .await
        .unwrap()
        .unwrap();
        assert!(stop.requested());
        assert!(!is_running(&runs.lock().unwrap(), key));
        assert!(
            runs.claim(key, CheckKind::Scheduled, None)
                .unwrap()
                .is_none()
        );
        drop(running);
        assert!(
            runs.claim(key, CheckKind::Scheduled, None)
                .unwrap()
                .is_some()
        );
    }
}
