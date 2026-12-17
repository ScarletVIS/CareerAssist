//! Callers construct a canonical URL before opening the system browser.
use std::{
    hash::{BuildHasher, RandomState},
    process::Stdio,
    time::Duration,
};
use tokio::process::Command;

pub(crate) async fn open(url: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    let mut open = {
        let mut cmd = Command::new("rundll32.exe");
        cmd.arg("url.dll,FileProtocolHandler");
        cmd
    };
    #[cfg(target_os = "macos")]
    let mut open = Command::new("open");
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let mut open = Command::new("xdg-open");
    let error = "Не удалось открыть системный браузер. / Could not open the system browser.";
    let status = open
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .await
        .map_err(|_| error)?;
    if status.success() {
        Ok(())
    } else {
        Err(error.into())
    }
}

fn hh_open_delay(sample: u64) -> Duration {
    Duration::from_millis(1_000 + sample % 2_001)
}

// Tracker and application history both launch hh.ru via the system browser.
// Reject repeated clicks while opening instead of queueing unwanted windows.
pub(crate) async fn open_hh(url: &str) -> Result<(), String> {
    static OPENING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _guard = OPENING
        .try_lock()
        .map_err(|_| "Страница hh.ru уже открывается. / An hh.ru page is already opening.")?;
    tokio::time::sleep(hh_open_delay(RandomState::new().hash_one(()))).await;
    open(url).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hh_open_delay_includes_both_endpoints() {
        assert_eq!(hh_open_delay(0), Duration::from_secs(1));
        assert_eq!(hh_open_delay(2_000), Duration::from_secs(3));
        assert_eq!(hh_open_delay(2_001), Duration::from_secs(1));
    }
}
