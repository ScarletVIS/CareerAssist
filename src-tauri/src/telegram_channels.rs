use crate::{
    Db,
    boards::Listing,
    store::telegram_channels::{self as channels, Channel, ScanResult},
    telegram, with_db,
};
use std::{
    collections::HashSet,
    sync::Mutex,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Manager};

const BUSY: &str = "Канал уже проверяется. / This channel is already being checked.";

#[derive(Default)]
pub(crate) struct Scans(Mutex<HashSet<String>>);

struct Running<'a> {
    scans: &'a Scans,
    channel: &'a str,
}

impl Scans {
    fn claim<'a>(&'a self, channel: &'a str) -> Option<Running<'a>> {
        let claimed = self.0.lock().ok()?.insert(channel.to_owned());
        claimed.then(|| Running {
            scans: self,
            channel,
        })
    }
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        if let Ok(mut state) = self.scans.0.lock() {
            state.remove(self.channel);
        }
    }
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

async fn run(app: &AppHandle, channel: &str, force: bool) -> Result<ScanResult, String> {
    let scans = app.state::<Scans>();
    let Some(_running) = scans.claim(channel) else {
        return if force {
            Err(BUSY.into())
        } else {
            Ok(ScanResult::default())
        };
    };
    let Some(check) = with_db(app.state(), |conn| {
        channels::begin(conn, channel, now(), force)
    })?
    else {
        return Ok(ScanResult::default());
    };
    let network = telegram::channel_vacancies(&check.channel).await;
    let stored = with_db(app.state(), |conn| {
        channels::complete(
            conn,
            &check,
            now(),
            network.as_deref().map_err(String::as_str),
        )
    })?;
    network.map(|_| stored)
}

pub(crate) fn start(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        loop {
            if let Ok(due) = with_db(app.state(), |conn| channels::due(conn, now())) {
                for channel in due {
                    // Completion records provider failures. A stale run is skipped.
                    let _ = run(&app, &channel, false).await;
                }
            }
            tokio::time::sleep(Duration::from_secs(30)).await;
        }
    });
}

#[tauri::command]
pub(crate) fn telegram_channels(db: Db<'_>) -> Result<Vec<Channel>, String> {
    with_db(db, |conn| channels::list(conn))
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
) -> Result<ScanResult, String> {
    let channel = telegram::channel_name(&channel)?;
    run(&app, &channel, true).await
}

#[tauri::command]
pub(crate) fn telegram_inbox(db: Db<'_>, channel: String) -> Result<Vec<Listing>, String> {
    with_db(db, |conn| channels::pending(conn, &channel))
}

#[tauri::command]
pub(crate) fn dismiss_telegram_posts(
    db: Db<'_>,
    channel: String,
    urls: Vec<String>,
) -> Result<(), String> {
    with_db(db, |conn| channels::dismiss(conn, &channel, &urls))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_check_per_channel_can_run_at_a_time() {
        let scans = Scans::default();
        let first = scans.claim("engineers").unwrap();
        assert!(scans.claim("engineers").is_none());
        assert!(scans.claim("engineers").is_none());
        assert!(scans.claim("designers").is_some());
        drop(first);
        assert!(scans.claim("engineers").is_some());
    }
}
