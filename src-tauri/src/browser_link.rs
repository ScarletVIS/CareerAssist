//! Callers construct a canonical URL before opening the system browser.
use std::process::Stdio;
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
