use crate::{
    Db,
    ai::vacancy::{AutomaticAnalysisError, AutomaticAnalysisOptions, analyze_telegram},
    scheduled_sources::{Cancellation, CheckKind, Runs},
    store::{
        intake::{Draft, Review},
        scheduled_sources::Source,
        telegram_channels::{self as channels, Channel, PostResult, ScanResult},
    },
    telegram, with_db,
};
use serde::Serialize;
use std::{
    collections::{HashMap, hash_map::Entry},
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Manager};

const STATUS_UNAVAILABLE: &str =
    "Не удалось прочитать состояние проверки Telegram. / Telegram check status is unavailable.";

#[derive(Default)]
pub(crate) struct Scans {
    progress: Mutex<HashMap<String, Progress>>,
    finished: tokio::sync::Notify,
}

#[derive(Clone, Copy, Default, Serialize)]
struct Progress {
    processed: usize,
    total: Option<usize>,
}

#[derive(Serialize)]
pub(crate) struct ChannelStatus {
    #[serde(flatten)]
    channel: Channel,
    #[serde(skip_serializing_if = "Option::is_none")]
    progress: Option<Progress>,
}

#[derive(Default, Serialize)]
pub(crate) struct ImportResult {
    #[serde(flatten)]
    scan: ScanResult,
    imported: usize,
    skipped: usize,
    #[serde(skip)]
    pub(crate) found: Option<usize>,
    #[serde(skip)]
    pub(crate) analysis_failed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) error: Option<String>,
}

struct Running<'a> {
    scans: &'a Scans,
    channel: &'a str,
}

enum ScanMode<'a> {
    Manual,
    Scheduled(&'a [i64]),
    Source {
        id: i64,
        kind: CheckKind,
        limit: usize,
        stop: &'a Cancellation,
    },
}

impl ScanMode<'_> {
    fn allows_analysis(&self, id: i64) -> bool {
        match self {
            Self::Manual | Self::Source { .. } => true,
            Self::Scheduled(ids) => ids.contains(&id),
        }
    }

    fn cancelled(&self) -> bool {
        match self {
            Self::Source { stop, .. } => stop.requested(),
            _ => false,
        }
    }
}

enum PostError {
    Retry(String),
    Stop(String),
    Cancelled,
}

impl Scans {
    fn try_claim<'a>(&'a self, channel: &'a str) -> Result<Option<Running<'a>>, String> {
        let mut state = self.progress.lock().map_err(|_| STATUS_UNAVAILABLE)?;
        let Entry::Vacant(slot) = state.entry(channel.to_owned()) else {
            return Ok(None);
        };
        slot.insert(Progress::default());
        Ok(Some(Running {
            scans: self,
            channel,
        }))
    }

    async fn claim<'a>(
        &'a self,
        channel: &'a str,
        wait: bool,
    ) -> Result<Option<Running<'a>>, String> {
        loop {
            // Subscribe before checking progress so a scan finishing here cannot be missed.
            let finished = self.finished.notified();
            let claim = self.try_claim(channel)?;
            if !wait || claim.is_some() {
                return Ok(claim);
            }
            finished.await;
        }
    }
}

impl Running<'_> {
    fn update(&self, processed: usize, total: usize) {
        if let Ok(mut state) = self.scans.progress.lock()
            && let Some(progress) = state.get_mut(self.channel)
        {
            *progress = Progress {
                processed,
                total: Some(total),
            };
        }
    }
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        if let Ok(mut state) = self.scans.progress.lock() {
            state.remove(self.channel);
        }
        self.scans.finished.notify_waiters();
    }
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

async fn process_pending<F>(
    pending: Vec<Draft>,
    mut report_progress: impl FnMut(usize, usize),
    result: &mut ImportResult,
    mut on_import: impl FnMut(),
    mut process: impl FnMut(Draft) -> F,
) -> Option<String>
where
    F: Future<Output = Result<PostResult, PostError>>,
{
    let total = pending.len();
    let mut processed = 0;
    let mut first_error = None;
    report_progress(processed, total);
    for original in pending {
        match process(original).await {
            Ok(PostResult::Imported) => {
                result.imported += 1;
                on_import();
            }
            Ok(PostResult::Skipped) => result.skipped += 1,
            Ok(PostResult::Existing) => (),
            Err(PostError::Retry(error)) => {
                first_error.get_or_insert(error);
            }
            Err(PostError::Stop(error)) => {
                first_error.get_or_insert(error);
                break;
            }
            Err(PostError::Cancelled) => break,
        }
        processed += 1;
        report_progress(processed, total);
    }
    first_error
}

fn defer_post(
    app: &AppHandle,
    mode: &ScanMode<'_>,
    check: &channels::Check,
    url: &str,
) -> Result<(), PostError> {
    if matches!(mode, ScanMode::Source { .. }) {
        with_db(app.state(), |conn| {
            if mode.cancelled() {
                return Ok(());
            }
            channels::mark_schedule_attempt(conn, check, url, now())
        })
        .map_err(PostError::Stop)?;
    }
    Ok(())
}

async fn run(
    app: &AppHandle,
    channel: &str,
    mode: ScanMode<'_>,
    options: Option<&AutomaticAnalysisOptions>,
    language: &str,
    mut imported: Option<&mut usize>,
) -> Result<Option<ImportResult>, String> {
    let force = matches!(
        mode,
        ScanMode::Manual
            | ScanMode::Source {
                kind: CheckKind::Manual,
                ..
            }
    );
    let fetch = !matches!(
        mode,
        ScanMode::Source {
            kind: CheckKind::Queued,
            ..
        }
    );
    let scans = app.state::<Scans>();
    let Some(running) = scans.claim(channel, force).await? else {
        return Ok(None);
    };
    let Some(check) = with_db(app.state(), |conn| {
        if mode.cancelled() {
            return Ok(None);
        }
        let check = channels::begin(conn, channel, now(), force || !fetch)?;
        if let ScanMode::Source { id, .. } = mode {
            Ok(check.filter(|check| check.id == id))
        } else {
            Ok(check)
        }
    })?
    else {
        return Ok(None);
    };
    let mut result = ImportResult::default();
    if fetch {
        let network = telegram::channel_vacancies(&check.channel).await;
        let Some(scan) = with_db(app.state(), |conn| {
            if mode.cancelled() {
                return Ok(None);
            }
            channels::complete(
                conn,
                &check,
                now(),
                network.as_deref().map_err(String::as_str),
            )
            .map(Some)
        })?
        else {
            return Ok(None);
        };
        result.found = network.is_ok().then_some(scan.added + scan.existing);
        result.scan = scan;
        result.error = network.err();
    }
    let Some(options) = options.filter(|_| mode.allows_analysis(check.id)) else {
        return Ok(Some(result));
    };
    let pending = with_db(app.state(), |conn| match mode {
        ScanMode::Source { limit, .. } => channels::pending_for_source(conn, &check, limit),
        _ => channels::pending(conn, channel),
    })?;
    let check = &check;
    let runs = app.state::<Runs>();
    let analysis = &runs.analysis;
    let mode = &mode;
    let error = process_pending(
        pending,
        |processed, total| {
            running.update(processed, total);
            if let ScanMode::Source { stop, .. } = mode {
                stop.report_analysis(processed, total);
            }
        },
        &mut result,
        || {
            if let Some(total) = &mut imported {
                **total += 1;
            }
        },
        |original| async move {
            let request = analysis.lock().await;
            if let ScanMode::Source { stop, .. } = mode
                && !stop.uses_current_analysis_settings()
            {
                return Err(PostError::Cancelled);
            }
            if !with_db(app.state(), |conn| {
                if mode.cancelled() {
                    return Ok(false);
                }
                channels::is_pending(conn, check, &original.url)
            })
            .map_err(PostError::Stop)?
            {
                return if mode.cancelled() {
                    Err(PostError::Cancelled)
                } else {
                    Ok(PostResult::Existing)
                };
            }
            let analysis = analyze_telegram(app, options, &original, language).await;
            drop(request);
            let analysis = match analysis {
                Ok(result) => result,
                Err(AutomaticAnalysisError::Provider(error)) => return Err(PostError::Stop(error)),
                Err(AutomaticAnalysisError::Post(error)) => {
                    defer_post(app, mode, check, &original.url)?;
                    return Err(PostError::Retry(error));
                }
            };
            let reviewed = analysis.as_ref().map(|vacancy| {
                (
                    &vacancy.draft,
                    Review {
                        analysis: Some(&vacancy.analysis),
                        requirements: vacancy.requirements.as_ref(),
                        ..Review::default()
                    },
                )
            });
            match with_db(app.state(), |conn| {
                if mode.cancelled() {
                    return Ok(None);
                }
                channels::finish_post(conn, check, &original, reviewed).map(Some)
            }) {
                Ok(stored) => stored.ok_or(PostError::Cancelled),
                Err(error) if matches!(mode, ScanMode::Source { .. }) => {
                    defer_post(app, mode, check, &original.url)?;
                    Err(PostError::Retry(error))
                }
                Err(error) => Err(PostError::Stop(error)),
            }
        },
    )
    .await;
    if let Some(error) = error {
        if !matches!(mode, ScanMode::Source { .. }) {
            let _ = with_db(app.state(), |conn| {
                channels::record_check(conn, check, now(), Some(&error))
            });
        }
        result.analysis_failed = true;
        result.error = Some(error);
    }
    Ok(Some(result))
}

pub(crate) async fn run_source(
    app: &AppHandle,
    source: &Source,
    kind: CheckKind,
    options: Option<&AutomaticAnalysisOptions>,
    language: &str,
    stop: &Cancellation,
    imported: &mut usize,
) -> Result<Option<ImportResult>, String> {
    let channel = telegram::channel_name(&source.query)?;
    run(
        app,
        &channel,
        ScanMode::Source {
            id: source.id,
            kind,
            limit: source.limit as usize,
            stop,
        },
        options,
        language,
        Some(imported),
    )
    .await
}

#[tauri::command]
pub(crate) fn telegram_channels(app: AppHandle) -> Result<Vec<ChannelStatus>, String> {
    let channels = with_db(app.state(), |conn| channels::list(conn))?;
    let scans = app.state::<Scans>();
    let progress = scans.progress.lock().map_err(|_| STATUS_UNAVAILABLE)?;
    Ok(channels
        .into_iter()
        .map(|channel| ChannelStatus {
            progress: progress.get(&channel.channel).copied(),
            channel,
        })
        .collect())
}

#[tauri::command]
pub(crate) fn save_telegram_channel(
    db: Db<'_>,
    input: String,
    interval_minutes: i64,
    filter: String,
    enabled: bool,
) -> Result<Channel, String> {
    with_db(db, |conn| {
        channels::save(conn, &input, interval_minutes, &filter, enabled)
    })
}

#[tauri::command]
pub(crate) fn remove_telegram_channel(db: Db<'_>, channel: String) -> Result<(), String> {
    with_db(db, |conn| channels::remove(conn, &channel))
}

#[tauri::command]
pub(crate) async fn scan_telegram_channel(
    app: AppHandle,
    channel: String,
    options: Option<AutomaticAnalysisOptions>,
    language: String,
) -> Result<ImportResult, String> {
    let channel = telegram::channel_name(&channel)?;
    run(
        &app,
        &channel,
        ScanMode::Manual,
        options.as_ref(),
        &language,
        None,
    )
    .await
    .map(Option::unwrap_or_default)
}

#[tauri::command]
pub(crate) async fn sync_telegram_channels(
    app: AppHandle,
    options: Option<AutomaticAnalysisOptions>,
    language: String,
    analysis_channel_ids: Option<Vec<i64>>,
) -> Result<usize, String> {
    let due = with_db(app.state(), |conn| channels::due(conn, now()))?;
    let mut imported = 0;
    for channel in due {
        if let Ok(Some(result)) = run(
            &app,
            &channel,
            ScanMode::Scheduled(analysis_channel_ids.as_deref().unwrap_or_default()),
            options.as_ref(),
            &language,
            None,
        )
        .await
        {
            imported += result.imported;
        }
    }
    Ok(imported)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{future::ready, path::Path};

    #[test]
    fn one_check_per_channel_can_run_at_a_time() {
        let scans = Scans::default();
        let first = scans.try_claim("engineers").unwrap().unwrap();
        assert!(scans.try_claim("engineers").unwrap().is_none());
        assert!(scans.try_claim("designers").unwrap().is_some());
        assert!(scans.progress.lock().unwrap()["engineers"].total.is_none());
        first.update(2, 3);
        assert_eq!(scans.progress.lock().unwrap()["engineers"].processed, 2);
        drop(first);
        assert!(scans.try_claim("engineers").unwrap().is_some());
    }

    #[tokio::test]
    async fn manual_check_waits_for_a_scheduled_check_to_release_the_channel() {
        let scans = Scans::default();
        let scheduled = scans.claim("engineers", false).await.unwrap().unwrap();
        let manual = scans.claim("engineers", true);
        tokio::pin!(manual);
        assert!(
            std::future::poll_fn(|context| {
                std::task::Poll::Ready(manual.as_mut().poll(context).is_pending())
            })
            .await
        );
        drop(scheduled);
        let claimed = tokio::time::timeout(std::time::Duration::from_secs(1), manual)
            .await
            .unwrap()
            .unwrap();
        assert!(claimed.is_some());
    }

    #[tokio::test]
    async fn malformed_posts_allow_later_imports_but_provider_failure_stops_the_batch() {
        let scans = Scans::default();
        let running = scans.try_claim("engineers").unwrap().unwrap();
        let mut result = ImportResult::default();
        let mut attempted = Vec::new();
        let drafts =
            ["malformed", "vacancy", "announcement", "offline", "later"].map(|title| Draft {
                title: title.into(),
                company: String::new(),
                skills: Vec::new(),
                description: String::new(),
                url: String::new(),
                application_url: None,
                published_at: None,
                metadata: None,
            });

        let error = process_pending(
            Vec::from(drafts),
            |processed, total| running.update(processed, total),
            &mut result,
            || {},
            |draft| {
                let outcome = match draft.title.as_str() {
                    "malformed" => Err(PostError::Retry("Malformed result".into())),
                    "vacancy" => Ok(PostResult::Imported),
                    "announcement" => Ok(PostResult::Skipped),
                    "offline" => Err(PostError::Stop("Unavailable provider".into())),
                    _ => panic!("The provider should receive no more posts"),
                };
                attempted.push(draft.title);
                ready(outcome)
            },
        )
        .await;

        assert_eq!(
            attempted,
            ["malformed", "vacancy", "announcement", "offline"]
        );
        assert_eq!(error.as_deref(), Some("Malformed result"));
        assert_eq!((result.imported, result.skipped), (1, 1));
        let progress = scans.progress.lock().unwrap()["engineers"];
        assert_eq!((progress.processed, progress.total), (3, Some(5)));
    }

    #[test]
    fn scheduled_analysis_requires_the_current_channel_identity() {
        let db = crate::store::open(Path::new(":memory:")).unwrap();
        let first = channels::save(&db, "@engineers", 5, "", true).unwrap();
        let selected_id = serde_json::to_value(first).unwrap()["id"].as_i64().unwrap();
        let mode = ScanMode::Scheduled(&[selected_id]);

        channels::save(&db, "@engineers", 10, "", true).unwrap();
        let edited = channels::begin(&db, "engineers", 0, false)
            .unwrap()
            .unwrap();
        assert!(mode.allows_analysis(edited.id));

        channels::remove(&db, "@engineers").unwrap();
        channels::save(&db, "@engineers", 5, "", true).unwrap();
        let replacement = channels::begin(&db, "engineers", 0, false)
            .unwrap()
            .unwrap();
        assert!(!mode.allows_analysis(replacement.id));
        assert!(ScanMode::Manual.allows_analysis(replacement.id));
    }
}
