use crate::{
    store::vacancy_searches::{self as searches, Provider},
    with_db,
};
use reqwest::{Response, StatusCode, header::RETRY_AFTER};
use rusqlite::Connection;
use std::{
    hash::{BuildHasher, RandomState},
    sync::atomic::{AtomicI64, Ordering},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Manager};
use tokio::{
    sync::{Mutex, MutexGuard},
    time::{Instant, sleep_until},
};

pub(crate) static HH: Source = Source::new("hh.ru", Provider::Hh);
pub(crate) static GEEKJOB: Source = Source::new("GeekJob", Provider::Geekjob);
pub(crate) static GETMATCH: Source = Source::new("getmatch", Provider::Getmatch);
pub(crate) static HIMALAYAS: Source = Source::new("Himalayas", Provider::Himalayas);
pub(crate) static TALANTO: Source = Source::new("Talanto", Provider::Talanto);
pub(crate) static GREENHOUSE: Source = Source::new("Greenhouse", Provider::Greenhouse);
pub(crate) static LEVER: Source = Source::new("Lever", Provider::Lever);
pub(crate) static ASHBY: Source = Source::new("Ashby", Provider::Ashby);

const MIN_SPACING: Duration = Duration::from_secs(1);
const DEFAULT_COOLDOWN: i64 = 30 * 60;

#[derive(Clone, Copy)]
pub(crate) enum RequestMode {
    Manual,
    Scheduled,
}

impl RequestMode {
    pub(crate) async fn wait(self, earliest: Option<Instant>) {
        let due = match self {
            Self::Manual => earliest,
            Self::Scheduled => Some(scheduled_start(
                Instant::now(),
                earliest,
                RandomState::new().hash_one(()),
            )),
        };
        if let Some(due) = due {
            sleep_until(due).await;
        }
    }
}

// A fresh request waits 1–3 seconds, even after an idle period. If a longer
// provider minimum is pending, add up to 3 seconds after that deadline.
fn scheduled_start(now: Instant, earliest: Option<Instant>, sample: u64) -> Instant {
    match earliest {
        Some(due) if due > now + MIN_SPACING => due + Duration::from_millis(sample % 3_001),
        _ => now + Duration::from_millis(1_000 + sample % 2_001),
    }
}

pub(crate) struct Source {
    name: &'static str,
    provider: Provider,
    next_request: Mutex<Option<Instant>>,
    blocked_until: AtomicI64,
}

pub(crate) struct Permit<'a> {
    source: &'a Source,
    _request: MutexGuard<'a, Option<Instant>>,
}

pub(crate) fn restore(conn: &Connection) -> crate::store::Result<()> {
    for source in [
        &HH,
        &GEEKJOB,
        &GETMATCH,
        &HIMALAYAS,
        &TALANTO,
        &GREENHOUSE,
        &LEVER,
        &ASHBY,
    ] {
        let until = searches::blocked_until(conn, source.provider)?;
        source.blocked_until.store(until, Ordering::Relaxed);
    }
    Ok(())
}

impl Source {
    const fn new(name: &'static str, provider: Provider) -> Self {
        Self {
            name,
            provider,
            next_request: Mutex::const_new(None),
            blocked_until: AtomicI64::new(0),
        }
    }

    pub(crate) async fn acquire(&self) -> Result<Permit<'_>, String> {
        let mut request = self.next_request.lock().await;
        let now = unix_seconds(SystemTime::now());
        let blocked_until = self.blocked_until.load(Ordering::Relaxed);
        if blocked_until > now {
            return Err(self.cooldown_message(blocked_until, now));
        }
        if let Some(next_request) = *request {
            sleep_until(next_request).await;
        }
        *request = Some(Instant::now() + MIN_SPACING);
        Ok(Permit {
            source: self,
            _request: request,
        })
    }

    fn cooldown_message(&self, until: i64, now: i64) -> String {
        let minutes = (until.saturating_sub(now).max(1) as u64).div_ceil(60);
        let name = self.name;
        format!(
            "{name} ограничил запросы. Следующая попытка через {minutes} мин. / {name} is limiting requests. Retry in {minutes} min."
        )
    }
}

impl Permit<'_> {
    pub(crate) fn check(self, response: &Response, app: &AppHandle) -> Result<(), String> {
        let now = unix_seconds(SystemTime::now());
        let retry_after = response
            .headers()
            .get(RETRY_AFTER)
            .and_then(|value| value.to_str().ok());
        if let Some(until) = cooldown(response.status(), retry_after, now, schedule_jitter()) {
            self.source.blocked_until.store(until, Ordering::Relaxed);
            let until = with_db(app.state(), |conn| {
                searches::block_until(conn, self.source.provider, until)
            })?;
            self.source.blocked_until.store(until, Ordering::Relaxed);
            return Err(self.source.cooldown_message(until, now));
        }
        Ok(())
    }
}

fn unix_seconds(time: SystemTime) -> i64 {
    time.duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
        .try_into()
        .unwrap_or(i64::MAX)
}

pub(crate) fn cooldown(
    status: StatusCode,
    retry_after: Option<&str>,
    now: i64,
    jitter: i64,
) -> Option<i64> {
    let header_until = retry_after.and_then(|value| {
        let value = value.trim();
        value
            .parse::<u64>()
            .map(|seconds| now.saturating_add(seconds.try_into().unwrap_or(i64::MAX)))
            .or_else(|_| httpdate::parse_http_date(value).map(unix_seconds))
            .ok()
    });
    let until = match status {
        StatusCode::TOO_MANY_REQUESTS => {
            header_until.unwrap_or_else(|| now.saturating_add(DEFAULT_COOLDOWN))
        }
        StatusCode::SERVICE_UNAVAILABLE => header_until?,
        _ => return None,
    };
    Some(until.max(now.saturating_add(60)).saturating_add(jitter))
}

pub(crate) fn schedule_jitter() -> i64 {
    (RandomState::new().hash_one(()) % 61) as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scheduled_requests_respect_both_ends_of_each_range() {
        let now = Instant::now();
        for earliest in [None, Some(now - MIN_SPACING), Some(now + MIN_SPACING)] {
            assert_eq!(
                scheduled_start(now, earliest, 0) - now,
                Duration::from_secs(1)
            );
            assert_eq!(
                scheduled_start(now, earliest, 2000) - now,
                Duration::from_secs(3)
            );
        }
        let due = now + Duration::from_secs(60);
        assert_eq!(scheduled_start(now, Some(due), 0), due);
        assert_eq!(
            scheduled_start(now, Some(due), 3000),
            due + Duration::from_secs(3)
        );
        assert_eq!(scheduled_start(now, Some(due), 3001), due);
    }

    #[test]
    fn cooldown_respects_both_retry_after_formats_and_only_delays_further() {
        let now = 1_000;
        let date = httpdate::fmt_http_date(UNIX_EPOCH + Duration::from_secs(4_000));
        let cases = [
            (429, Some("3600"), Some(4_607)),
            (429, Some("invalid"), Some(2_807)),
            (429, Some("0"), Some(1_067)),
            (503, Some(date.as_str()), Some(4_007)),
            (503, None, None),
            (403, Some("3600"), None),
        ];
        for (status, header, expected) in cases {
            assert_eq!(
                cooldown(StatusCode::from_u16(status).unwrap(), header, now, 7),
                expected
            );
        }
    }
}
