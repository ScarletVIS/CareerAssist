use crate::{
    ai::vacancy::{AutomaticAnalysisError, AutomaticAnalysisOptions, analyze_scheduled_posting},
    linkedin_searches::{self, now},
    store::{
        self,
        intake::Review,
        scheduled_sources::{
            self as sources, CheckPhase, CheckProgress, Mode, Provider, Settings, Source,
        },
    },
    telegram_channels, vacancy_searches, with_db,
};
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
type Controls = HashMap<Key, Control>;

struct Control {
    stop: watch::Sender<bool>,
    progress: watch::Receiver<CheckProgress>,
}

#[derive(Default)]
struct CheckCounts {
    found: Option<usize>,
    imported: usize,
    linkedin_ready: Option<LinkedinReady>,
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

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum CheckKind {
    Manual,
    Scheduled,
    Queued,
}

#[derive(Default)]
struct QueueRetries {
    options: Option<AutomaticAnalysisOptions>,
    telegram_analysis_channels: BTreeSet<i64>,
    retry_after: HashMap<Key, Instant>,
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
            .retain(|_, deadline| *deadline > Instant::now());
        *generation.borrow()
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
    pub(crate) analysis: tokio::sync::Mutex<()>,
    sync: tokio::sync::Mutex<()>,
    sync_linkedin: tokio::sync::Mutex<()>,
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
    key: Key,
}

impl Runs {
    fn lock(&self) -> Result<MutexGuard<'_, Controls>, String> {
        self.controls.lock().map_err(|_| UNAVAILABLE.into())
    }

    fn retries(&self) -> Result<MutexGuard<'_, QueueRetries>, String> {
        self.retries.lock().map_err(|_| UNAVAILABLE.into())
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
        generation: Option<u64>,
    ) -> Result<Option<(Running<'_>, Cancellation)>, String> {
        let mut controls = self.lock()?;
        let Entry::Vacant(entry) = controls.entry(key) else {
            return Ok(None);
        };
        let (stop, receiver) = watch::channel(false);
        let (report, progress) = watch::channel(CheckProgress {
            phase: CheckPhase::Fetching,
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

fn is_running(controls: &Controls, key: Key) -> bool {
    controls
        .get(&key)
        .is_some_and(|control| !*control.stop.borrow())
}

fn apply_progress(source: &mut Source, controls: &Controls) {
    let key = (source.provider, source.id);
    source.running = is_running(controls, key);
    if source.running {
        source.progress = controls.get(&key).map(|control| *control.progress.borrow());
    }
}

#[tauri::command]
pub(crate) fn scheduled_sources(app: AppHandle) -> Result<Vec<Source>, String> {
    let runs = app.state::<Runs>();
    let controls = runs.lock()?;
    let mut entries = with_db(app.state(), |conn| sources::list(conn))?;
    for entry in &mut entries {
        apply_progress(entry, &controls);
    }
    Ok(entries)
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
        if mode == Mode::Stopped
            && let Some(control) = controls.get(&key)
        {
            // Set the flag under the DB lock. An import already committed can remain visible.
            control.stop.send_replace(true);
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
        if let Some(control) = controls.get(&(provider, id)) {
            control.stop.send_replace(true);
        }
        Ok(())
    })
}

struct BoardCheck {
    found: Option<usize>,
    new_linkedin_urls: Vec<String>,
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
    imported: &mut usize,
) -> Result<Option<String>, String> {
    let runs = app.state::<Runs>();
    let Some(pending) = with_active_db(app, stop, |conn| {
        sources::pending_board(conn, entry.provider, entry.id, entry.limit)
    })?
    else {
        return Ok(None);
    };
    let mut error = None;
    let total = pending.len();
    for (processed, original) in pending.into_iter().enumerate() {
        let _analysis = if options.is_some() {
            stop.report_analysis(processed, total);
            Some(runs.analysis.lock().await)
        } else {
            stop.report_progress(CheckPhase::Saving, processed, total);
            None
        };
        if !stop.uses_current_analysis_settings() {
            break;
        }
        match with_active_db(app, stop, |conn| {
            sources::board_post_pending(conn, entry.provider, entry.id, &original.url)
        })? {
            Some(true) => (),
            Some(false) => continue,
            None => break,
        }
        let defer = || {
            with_active_db(app, stop, |conn| {
                sources::mark_attempt(conn, entry.provider, entry.id, &original.url, now())
            })
        };
        let analyzed = if let Some(options) = options {
            match analyze_scheduled_posting(app, options, &original, language).await {
                Ok(value) => Some(value),
                Err(AutomaticAnalysisError::Provider(message)) => {
                    error.get_or_insert(message);
                    break;
                }
                Err(AutomaticAnalysisError::Post(message)) => {
                    defer()?;
                    error.get_or_insert(message);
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
                error.get_or_insert(message);
            }
        }
    }
    Ok(error)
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
    if kind == CheckKind::Queued {
        if options.is_some() {
            stop.report_analysis(0, 0);
        } else {
            stop.report_progress(CheckPhase::Saving, 0, 0);
        }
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
                Err(error) if manual => Some(error),
                Err(error) => return Err(error),
            }
        };
        let import_without_ai =
            provider.can_import_without_ai() && app.state::<Runs>().retries()?.options.is_none();
        let analysis_error = if options.is_some() || import_without_ai {
            import_queue(app, &entry, options, language, stop, &mut counts.imported).await?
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
    let Some((_running, stop)) = runs.claim(key, generation)? else {
        return if kind == CheckKind::Manual {
            Err(BUSY.into())
        } else {
            Ok(CheckCounts::default())
        };
    };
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
                counts.error = Some(error);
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
    let (due, queued) = with_db(app.state(), |conn| {
        let due = sources::due(conn, now())?;
        let queued = sources::queued(conn, options.is_none())?;
        Ok((due, queued))
    })?;
    let checks = queued
        .into_iter()
        .filter(|key| !due.contains(key))
        .map(|key| (key, CheckKind::Queued))
        .chain(due.iter().copied().map(|key| (key, CheckKind::Scheduled)))
        .filter(|((provider, _), _)| (*provider == Provider::Linkedin) == linkedin_only);
    let mut summary = SyncResult::default();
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
        let Ok(counts) = run(app, key, kind, options, language, Some(generation)).await else {
            continue;
        };
        summary.imported += counts.imported;
        summary.linkedin_ready.extend(counts.linkedin_ready);
        if counts.analysis_failed && counts.imported == 0 {
            let mut retries = runs.retries()?;
            if *runs.analysis_generation.borrow() == generation {
                retries
                    .retry_after
                    .insert(key, Instant::now() + ANALYSIS_RETRY_DELAY);
            }
        }
    }
    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let (_running, stop) = runs.claim(key, Some(generation)).unwrap().unwrap();
        retries
            .retry_after
            .insert(key, Instant::now() + ANALYSIS_RETRY_DELAY);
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
        let (_running, stop) = runs.claim(telegram, Some(generation)).unwrap().unwrap();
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
    async fn stop_wakes_the_runner_and_blocks_another_check_until_the_first_releases() {
        let runs = Runs::default();
        let key = (Provider::Linkedin, 1);
        let (running, stop) = runs.claim(key, None).unwrap().unwrap();
        assert!(runs.claim(key, None).unwrap().is_none());
        assert!(runs.lock().unwrap()[&key].progress.borrow().total.is_none());
        stop.report_analysis(2, 5);
        {
            let controls = runs.lock().unwrap();
            let progress = controls[&key].progress.borrow();
            assert!(matches!(progress.phase, CheckPhase::Analyzing));
            assert_eq!((progress.processed, progress.total), (2, Some(5)));
        }
        let mut signal = stop.stop.clone();
        runs.lock().unwrap()[&key].stop.send_replace(true);
        tokio::time::timeout(
            std::time::Duration::from_secs(1),
            signal.wait_for(|stopped| *stopped),
        )
        .await
        .unwrap()
        .unwrap();
        assert!(stop.requested());
        assert!(!is_running(&runs.lock().unwrap(), key));
        assert!(runs.claim(key, None).unwrap().is_none());
        drop(running);
        assert!(runs.claim(key, None).unwrap().is_some());
    }
}
