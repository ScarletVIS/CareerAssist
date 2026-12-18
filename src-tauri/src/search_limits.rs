//! Admission control for source checks. Waiting jobs hold no database connection
//! or model slot. Only the next eligible waiter and the Telegram timer need waking.
use crate::store::scheduled_sources::Provider;
use serde::{Deserialize, Serialize};
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
    time::Duration,
};
use tokio::{sync::Notify, time::Instant};

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Limits {
    fetch: usize,
    analysis: usize,
    telegram_delay_ms: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            fetch: 3,
            analysis: 1,
            telegram_delay_ms: 1000,
        }
    }
}

impl Limits {
    fn valid(&self) -> bool {
        (1..=8).contains(&self.fetch)
            && (1..=4).contains(&self.analysis)
            && (100..=60_000).contains(&self.telegram_delay_ms)
    }
}

pub(crate) struct AnalysisSlot<'a> {
    _permit: Permit<'a>,
    _request: tokio::sync::RwLockReadGuard<'static, ()>,
}

pub(crate) struct Queues {
    path: PathBuf,
    fetch: Queue,
    analysis: Queue,
    limits: Mutex<Limits>,
}

impl Queues {
    pub(crate) fn load(profile: &Path) -> Self {
        let path = profile.join("search-limits.json");
        let limits = match std::fs::read(&path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Limits::default(),
            data => data.ok()
                .and_then(|bytes| serde_json::from_slice::<Limits>(&bytes).ok())
                .filter(Limits::valid)
                .unwrap_or_else(|| {
                    crate::diagnostics::record(profile, "settings",
                        "Не удалось загрузить ограничения поиска. Применены значения по умолчанию. / Could not load search limits. Using defaults.",
                        "operation=load_search_limits".into());
                    Limits::default()
                }),
        };
        Self {
            path,
            fetch: Queue::new(limits.fetch, limits.telegram_delay_ms),
            analysis: Queue::new(limits.analysis, 0),
            limits: Mutex::new(limits),
        }
    }

    fn save(&self, limits: Limits) -> Result<Limits, String> {
        if !limits.valid() {
            return Err("Проверьте ограничения поиска. / Invalid search limits.".into());
        }
        let mut current = self.limits.lock().unwrap();
        let write = || -> std::io::Result<()> {
            let mut temp = tempfile::NamedTempFile::new_in(self.path.parent().unwrap())?;
            serde_json::to_writer(&mut temp, &limits)?;
            temp.as_file().sync_all()?;
            temp.persist(&self.path)?;
            Ok(())
        };
        write().map_err(
            |_| "Не удалось сохранить ограничения поиска. / Could not save search limits.",
        )?;
        self.fetch.configure(limits.fetch, limits.telegram_delay_ms);
        self.analysis.configure(limits.analysis, 0);
        *current = limits;
        Ok(limits)
    }

    pub(crate) async fn fetch(&self, provider: Provider, manual: bool) -> Permit<'_> {
        self.fetch.acquire(Some(provider), manual).await
    }

    pub(crate) async fn external_fetch(&self, manual: bool) -> Permit<'_> {
        self.fetch.acquire(None, manual).await
    }

    pub(crate) async fn analysis_slot(&self, manual: bool) -> AnalysisSlot<'_> {
        AnalysisSlot {
            _permit: self.analysis.acquire(None, manual).await,
            _request: crate::ai::scheduled_request().await,
        }
    }

    pub(crate) fn block_telegram(&self, until: i64) {
        let mut state = self.fetch.lock();
        state.blocked_until = state.blocked_until.max(until);
        state.wake();
    }

    pub(crate) fn telegram_deadline(&self) -> Option<i64> {
        let until = self.fetch.lock().blocked_until;
        (until > crate::linkedin_searches::now()).then_some(until)
    }
}

#[tauri::command]
pub(crate) fn search_limits(queues: tauri::State<'_, Queues>) -> Limits {
    *queues.limits.lock().unwrap()
}

#[tauri::command]
pub(crate) fn set_search_limits(
    queues: tauri::State<'_, Queues>,
    limits: Limits,
) -> Result<Limits, String> {
    queues.save(limits)
}

struct Waiter {
    provider: Option<Provider>,
    manual: bool,
    ready: Notify,
}

struct Queue(Mutex<State>);

struct State {
    limit: usize,
    active: usize,
    linkedin: bool,
    waiting: VecDeque<Arc<Waiter>>,
    last_telegram: Option<Instant>,
    delay: Duration,
    blocked_until: i64,
}

impl State {
    fn telegram_ready(&self) -> Option<Instant> {
        let now = Instant::now();
        let remaining = self
            .blocked_until
            .saturating_sub(crate::linkedin_searches::now());
        if remaining > 0 {
            // Recheck wall time periodically, including after sleep or clock changes.
            return Some(now + Duration::from_secs(remaining.min(60) as u64));
        }
        self.last_telegram
            .map(|last| last + self.delay)
            .filter(|at| *at > now)
    }

    fn next(&self, delayed: bool) -> Option<&Arc<Waiter>> {
        if self.active >= self.limit {
            return None;
        }
        self.waiting.iter().find(|job| match job.provider {
            Some(Provider::Telegram) => !delayed,
            Some(Provider::Linkedin) => !self.linkedin,
            _ => true,
        })
    }

    fn first_telegram(&self) -> Option<&Arc<Waiter>> {
        self.waiting
            .iter()
            .find(|job| job.provider == Some(Provider::Telegram))
    }

    fn wake(&self) {
        if self.active >= self.limit || self.waiting.is_empty() {
            return;
        }
        let delayed = self.telegram_ready().is_some();
        if let Some(job) = self.next(delayed) {
            job.ready.notify_one();
        }
        if delayed && let Some(timer) = self.first_telegram() {
            timer.ready.notify_one();
        }
    }
}

impl Queue {
    fn new(limit: usize, delay: u64) -> Self {
        Self(Mutex::new(State {
            limit,
            active: 0,
            linkedin: false,
            waiting: VecDeque::new(),
            last_telegram: None,
            delay: Duration::from_millis(delay),
            blocked_until: 0,
        }))
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap()
    }

    fn configure(&self, limit: usize, delay: u64) {
        let mut state = self.lock();
        state.limit = limit;
        state.delay = Duration::from_millis(delay);
        state.wake();
    }

    async fn acquire(&self, provider: Option<Provider>, manual: bool) -> Permit<'_> {
        let job = Arc::new(Waiter {
            provider,
            manual,
            ready: Notify::new(),
        });
        let mut permit = Permit {
            queue: self,
            job: job.clone(),
            active: false,
        };
        {
            let mut state = self.lock();
            if manual {
                let index = state.waiting.partition_point(|other| other.manual);
                state.waiting.insert(index, job.clone());
            } else {
                state.waiting.push_back(job.clone());
            }
        }
        loop {
            let timer = {
                let mut state = self.lock();
                let at = state.telegram_ready();
                if state
                    .next(at.is_some())
                    .is_some_and(|next| Arc::ptr_eq(next, &job))
                {
                    state.waiting.retain(|item| !Arc::ptr_eq(item, &job));
                    state.active += 1;
                    permit.active = true;
                    match provider {
                        Some(Provider::Telegram) => state.last_telegram = Some(Instant::now()),
                        Some(Provider::Linkedin) => state.linkedin = true,
                        _ => (),
                    }
                    state.wake();
                    return permit;
                }
                at.filter(|_| {
                    state.active < state.limit
                        && state
                            .first_telegram()
                            .is_some_and(|first| Arc::ptr_eq(first, &job))
                })
            };
            if let Some(at) = timer {
                tokio::select! {
                    _ = job.ready.notified() => (),
                    _ = tokio::time::sleep_until(at) => (),
                }
            } else {
                job.ready.notified().await;
            }
        }
    }
}

// Dropping a queued or running check (including via Stop) releases its place.
pub(crate) struct Permit<'a> {
    queue: &'a Queue,
    job: Arc<Waiter>,
    active: bool,
}

impl Drop for Permit<'_> {
    fn drop(&mut self) {
        let mut state = self.queue.lock();
        if self.active {
            state.active -= 1;
            if self.job.provider == Some(Provider::Linkedin) {
                state.linkedin = false;
            }
        } else {
            state.waiting.retain(|item| !Arc::ptr_eq(item, &self.job));
        }
        state.wake();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::{StreamExt, poll, stream::FuturesUnordered};
    use std::cell::Cell;
    use tokio::time::{advance, sleep};

    #[tokio::test(start_paused = true)]
    async fn three_hundred_channels_finish_fetching_while_ai_is_busy() {
        let profile = tempfile::tempdir().unwrap();
        let queues = Queues::load(profile.path());
        let busy = queues.analysis_slot(false).await;
        let fetched = Cell::new(0);
        let peak = Cell::new(0);
        let start = Instant::now();
        let mut jobs = (0..300)
            .map(|_| async {
                {
                    let _fetch = queues.fetch(Provider::Telegram, false).await;
                    peak.set(peak.get().max(queues.fetch.lock().active));
                    sleep(Duration::from_millis(3500)).await;
                    fetched.set(fetched.get() + 1);
                }
                let _slot = queues.analysis_slot(false).await;
                sleep(Duration::from_millis(1)).await;
            })
            .collect::<FuturesUnordered<_>>();
        assert!(
            tokio::time::timeout(Duration::from_secs(400), jobs.next())
                .await
                .is_err()
        );
        assert_eq!(fetched.get(), 300);
        assert_eq!(peak.get(), 3);
        assert_eq!(queues.analysis.lock().waiting.len(), 300);
        assert_eq!(queues.fetch.lock().active, 0);
        drop(busy);
        while jobs.next().await.is_some() {}
        assert!(start.elapsed() < Duration::from_secs(402));
        assert_eq!(queues.analysis.lock().active, 0);
    }

    #[tokio::test(start_paused = true)]
    async fn manual_priority_fifo_cancellation_and_live_resize() {
        let queue = Queue::new(1, 0);
        let active = queue.acquire(None, false).await;
        let mut first = Box::pin(queue.acquire(None, false));
        let mut second = Box::pin(queue.acquire(None, false));
        let mut manual = Box::pin(queue.acquire(None, true));
        assert!(poll!(&mut first).is_pending());
        assert!(poll!(&mut second).is_pending());
        assert!(poll!(&mut manual).is_pending());
        queue.configure(2, 0);
        assert!(poll!(&mut first).is_pending());
        let priority = manual.await;
        queue.configure(1, 0);
        drop(active);
        assert!(poll!(&mut first).is_pending());
        drop(priority);
        assert!(poll!(&mut second).is_pending());
        drop(first);
        let _next = second.await;
        assert!(queue.lock().waiting.is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn telegram_spacing_and_cooldown_leave_other_sources_free() {
        let profile = tempfile::tempdir().unwrap();
        let queues = Queues::load(profile.path());
        let _first = queues.fetch(Provider::Telegram, false).await;
        let mut next = Box::pin(queues.fetch(Provider::Telegram, false));
        assert!(poll!(&mut next).is_pending());
        advance(Duration::from_millis(999)).await;
        assert!(poll!(&mut next).is_pending());
        let _board = queues.fetch(Provider::Hh, false).await;
        advance(Duration::from_millis(1)).await;
        let second = next.await;
        drop(second);
        queues.block_telegram(crate::linkedin_searches::now() + 300);
        let mut blocked = Box::pin(queues.fetch(Provider::Telegram, true));
        advance(Duration::from_secs(2)).await;
        assert!(poll!(&mut blocked).is_pending());
        let _other = queues.fetch(Provider::Linkedin, false).await;
        drop(blocked);
        assert!(queues.fetch.lock().waiting.is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn valid_settings_survive_restart_and_reconfigure_waiting_jobs() {
        let profile = tempfile::tempdir().unwrap();
        let queues = Queues::load(profile.path());
        let _first = queues.analysis_slot(false).await;
        let mut next = Box::pin(queues.analysis_slot(false));
        assert!(poll!(&mut next).is_pending());
        let changed = Limits {
            fetch: 2,
            analysis: 2,
            telegram_delay_ms: 500,
        };
        queues.save(changed).unwrap();
        let _second = next.await;
        assert_eq!(queues.analysis.lock().active, 2);
        for invalid in [
            Limits {
                analysis: 0,
                ..changed
            },
            Limits {
                analysis: 5,
                ..changed
            },
            Limits {
                fetch: 0,
                ..changed
            },
            Limits {
                fetch: 9,
                ..changed
            },
            Limits {
                telegram_delay_ms: 99,
                ..changed
            },
            Limits {
                telegram_delay_ms: 60_001,
                ..changed
            },
        ] {
            assert!(queues.save(invalid).is_err());
        }
        let reopened = Queues::load(profile.path());
        assert_eq!(*reopened.limits.lock().unwrap(), changed);
        std::fs::write(&queues.path, b"{}").unwrap();
        assert_eq!(
            *Queues::load(profile.path()).limits.lock().unwrap(),
            Limits::default()
        );
    }
}
