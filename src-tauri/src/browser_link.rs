//! Callers construct a canonical URL before opening the system browser.
use reqwest::Url;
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

// All hh.ru links share the same delay and lock across views.
// Reject repeated clicks while opening instead of queueing unwanted windows.
pub(crate) async fn open_hh(url: &str) -> Result<(), String> {
    static OPENING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _guard = OPENING
        .try_lock()
        .map_err(|_| "Страница hh.ru уже открывается. / An hh.ru page is already opening.")?;
    tokio::time::sleep(hh_open_delay(RandomState::new().hash_one(()))).await;
    open(url).await
}

fn vacancy_link(input: &str) -> Option<Url> {
    if input
        .chars()
        .any(|ch| ch.is_control() || ch.is_whitespace() || ch == '\\')
    {
        return None;
    }
    // URL parsing can repair missing slashes and discard empty credentials.
    let (scheme, rest) = input.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    if !(scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http"))
        || authority.is_empty()
        || authority.contains('@')
    {
        return None;
    }
    let url = Url::parse(input).ok()?;
    url.host_str()?;
    Some(url)
}

#[tauri::command]
pub(crate) async fn open_vacancy_link(url: String) -> Result<(), String> {
    let url = vacancy_link(&url).ok_or("Некорректная ссылка. / Invalid web link.")?;
    if url
        .domain()
        .is_some_and(|host| host == "hh.ru" || host.ends_with(".hh.ru"))
    {
        open_hh(url.as_str()).await
    } else {
        open(url.as_str()).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vacancy_links_keep_the_full_destination() {
        for link in [
            "https://hh.ru/vacancy/42?from=search&area=1#apply",
            "http://jobs.example.org:8080/@team/jobs?q=rust%20sql",
        ] {
            assert_eq!(vacancy_link(link).unwrap().as_str(), link);
        }
    }

    #[test]
    fn vacancy_links_reject_non_web_or_ambiguous_inputs() {
        for link in [
            "jobs.example.org",
            "file:///etc/hosts",
            "javascript:alert(1)",
            "ftp://example.org",
            "https:example.org",
            "https:///example.org",
            "https://example.org:abc",
            "https://user:pass@example.org",
            "https://@example.org",
            "https://example.org\\job",
            "https://example.org/a b",
            "https://example.org/\njob",
            "https://example.org/\0",
        ] {
            assert!(vacancy_link(link).is_none(), "{link:?}");
        }
    }

    #[test]
    fn hh_open_delay_includes_both_endpoints() {
        assert_eq!(hh_open_delay(0), Duration::from_secs(1));
        assert_eq!(hh_open_delay(2_000), Duration::from_secs(3));
        assert_eq!(hh_open_delay(2_001), Duration::from_secs(1));
    }
}
