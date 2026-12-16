//! A worker owns one isolated browser profile for the lifetime of a request.
//! Only bundled providers can run. The webview cannot supply a script, driver or URL.
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    env,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
    time::timeout,
};

const ENGINE: &str = include_str!("../../scripts/browser-engine.py");
const HH: &str = include_str!("../../scripts/browser_hh.py");
const LINKEDIN: &str = include_str!("../../scripts/browser_linkedin.py");
const VERSION: &str = "1.64.1";
const MAX_BYTES: u64 = 8 * 1024 * 1024;
const DEPENDENCY: &str = "Нужны Python 3.10+ и venv с pip либо uv. Установите браузер в «Настройки → Площадки». / Install Python 3.10+ and either venv with pip or uv, then set up the browser under Settings → Job sites.";
const INSTALL: &str = "Не удалось установить Playwright и Chromium. Проверьте подключение, окружение Python и системные библиотеки. / Could not install Playwright and Chromium. Check your connection, Python environment and system libraries.";
const WORKER: &str =
    "Нет корректного ответа от браузера. / The browser did not return a valid result.";
pub(crate) const STORAGE: &str =
    "Не удалось открыть локальный каталог браузера. / Could not access local browser storage.";

#[derive(Serialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Provider {
    Hh,
    Linkedin,
}

#[derive(Serialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Action {
    Connect,
    Sync,
    Browse,
    Probe,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Request<'a> {
    pub provider: Provider,
    pub action: Action,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<&'a str>,
    pub profile: &'a Path,
    pub read_messages: bool,
}

#[derive(Deserialize)]
pub(crate) struct Reply<T> {
    pub result: String,
    pub items: Vec<T>,
    pub partial: bool,
}

fn system_python() -> OsString {
    if cfg!(windows) {
        "python.exe"
    } else {
        "python3"
    }
    .into()
}

fn configured_python() -> Result<Option<OsString>, String> {
    let path = env::var_os("CAREERASSIST_BROWSER_PYTHON");
    if let Some(value) = &path {
        let file = Path::new(value);
        if !file.is_absolute()
            || !file.is_file()
            || (cfg!(windows)
                && !file
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("exe")))
        {
            return Err(DEPENDENCY.into());
        }
    }
    Ok(path)
}

fn command(program: &OsString) -> Command {
    let mut cmd = Command::new(program);
    cmd.env_clear()
        .kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    for key in [
        "PATH",
        "HOME",
        "USERPROFILE",
        "SYSTEMROOT",
        "WINDIR",
        "LOCALAPPDATA",
        "APPDATA",
        "TMPDIR",
        "TMP",
        "TEMP",
        "LANG",
        "LC_ALL",
        "DISPLAY",
        "WAYLAND_DISPLAY",
        "XAUTHORITY",
        "XDG_RUNTIME_DIR",
        "XDG_CACHE_HOME",
        "DBUS_SESSION_BUS_ADDRESS",
        "PLAYWRIGHT_BROWSERS_PATH",
        "HTTPS_PROXY",
        "HTTP_PROXY",
        "NO_PROXY",
        "SSL_CERT_FILE",
        "SSL_CERT_DIR",
    ] {
        if let Some(value) = env::var_os(key) {
            cmd.env(key, value);
        }
    }
    #[cfg(windows)]
    cmd.creation_flags(0x08000000);
    cmd
}

fn managed_python(root: &Path) -> PathBuf {
    root.join("venv").join(if cfg!(windows) {
        "Scripts/python.exe"
    } else {
        "bin/python"
    })
}

fn runtime(root: &Path) -> PathBuf {
    root.join("browser-runtime").join(VERSION)
}

async fn install_step(cmd: &mut Command) -> Result<(), String> {
    match timeout(Duration::from_secs(600), cmd.status()).await {
        Ok(Ok(status)) if status.success() => Ok(()),
        Ok(Err(err)) if err.kind() == std::io::ErrorKind::NotFound => Err(DEPENDENCY.into()),
        _ => Err(INSTALL.into()),
    }
}

pub(crate) async fn install(root: &Path) -> Result<(), String> {
    const BUSY: &str = "Перед установкой закройте окна браузера CareerAssist. / Close CareerAssist browser windows before installing.";
    let _hh = Provider::Hh.lock(root, BUSY)?;
    let _linkedin = Provider::Linkedin.lock(root, BUSY)?;
    let dir = runtime(root);
    fs::create_dir_all(&dir).map_err(|_| STORAGE)?;
    let base = configured_python()?.unwrap_or_else(system_python);
    let python = managed_python(&dir).into_os_string();
    let package = format!("playwright=={VERSION}");
    if install_step(
        command(&base)
            .args(["-I", "-m", "venv"])
            .arg(dir.join("venv")),
    )
    .await
    .is_ok()
    {
        install_step(
            command(&python)
                .args([
                    "-I",
                    "-m",
                    "pip",
                    "--isolated",
                    "install",
                    "--disable-pip-version-check",
                    "--only-binary=:all:",
                ])
                .arg(package),
        )
        .await?;
    } else {
        // Some distributions omit ensurepip. Use an existing uv without
        // downloading another Python or reading project-specific settings.
        let uv = OsString::from("uv");
        install_step(
            command(&uv)
                .args([
                    "venv",
                    "--no-config",
                    "--no-python-downloads",
                    "--allow-existing",
                    "--python",
                ])
                .arg(&base)
                .arg(dir.join("venv")),
        )
        .await?;
        install_step(
            command(&uv)
                .args([
                    "pip",
                    "install",
                    "--no-config",
                    "--no-python-downloads",
                    "--only-binary",
                    ":all:",
                    "--python",
                ])
                .arg(&python)
                .arg(package),
        )
        .await?;
    }
    install_step(
        command(&python)
            .env("PLAYWRIGHT_BROWSERS_PATH", dir.join("chromium"))
            .args(["-I", "-m", "playwright", "install", "chromium"]),
    )
    .await?;
    let check = run_worker::<serde_json::Value>(
        root,
        Request {
            provider: Provider::Hh,
            url: None,
            action: Action::Probe,
            profile: &dir,
            read_messages: false,
        },
        Some(python),
    )
    .await?;
    if check.result != "ok" {
        return Err(DEPENDENCY.into());
    }
    fs::write(dir.join("ready"), VERSION).map_err(|_| STORAGE.to_string())
}

pub(crate) async fn run<T: DeserializeOwned>(
    root: &Path,
    request: Request<'_>,
) -> Result<Reply<T>, String> {
    let dir = runtime(root);
    let managed = dir
        .join("ready")
        .is_file()
        .then(|| managed_python(&dir).into_os_string());
    run_worker(root, request, managed).await
}

async fn run_worker<T: DeserializeOwned>(
    root: &Path,
    request: Request<'_>,
    managed: Option<OsString>,
) -> Result<Reply<T>, String> {
    let scripts = tempfile::Builder::new()
        .prefix("worker-")
        .tempdir_in(root)
        .map_err(|_| STORAGE)?;
    let script = scripts.path().join("browser-engine.py");
    fs::write(&script, ENGINE).map_err(|_| STORAGE)?;
    fs::write(scripts.path().join("browser_hh.py"), HH).map_err(|_| STORAGE)?;
    fs::write(scripts.path().join("browser_linkedin.py"), LINKEDIN).map_err(|_| STORAGE)?;
    let mut cmd = if let Some(python) = managed {
        let mut cmd = command(&python);
        cmd.env("PLAYWRIGHT_BROWSERS_PATH", runtime(root).join("chromium"));
        cmd
    } else {
        command(&configured_python()?.unwrap_or_else(system_python))
    };
    let mut child = cmd
        .args(["-I", "-B", "-X", "utf8"])
        .arg(script)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|_| DEPENDENCY)?;
    let seconds = match request.action {
        Action::Probe => 30,
        Action::Connect => 400,
        Action::Sync => 105,
        Action::Browse => 24 * 60 * 60,
    };
    let bytes = serde_json::to_vec(&request).map_err(|_| STORAGE)?;
    timeout(Duration::from_secs(seconds), async {
        let mut input = child.stdin.take().ok_or(WORKER)?;
        input.write_all(&bytes).await.map_err(|_| WORKER)?;
        drop(input);
        let mut data = Vec::new();
        child
            .stdout
            .take()
            .ok_or(WORKER)?
            .take(MAX_BYTES + 1)
            .read_to_end(&mut data)
            .await
            .map_err(|_| WORKER)?;
        if data.len() > MAX_BYTES as usize || !child.wait().await.is_ok_and(|s| s.success()) {
            return Err(WORKER.to_string());
        }
        serde_json::from_slice(&data).map_err(|_| WORKER.to_string())
    })
    .await
    .map_err(|_| "Истекло время ожидания браузера. / Browser timed out.")?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    #[ignore = "downloads Playwright and Chromium into a temporary directory"]
    async fn install_and_launch_managed_chromium() {
        let root = tempfile::tempdir().unwrap();
        install(root.path()).await.unwrap();
        assert!(runtime(root.path()).join("ready").is_file());
    }

    #[test]
    fn only_provider_and_settings_cross_the_boundary() {
        let req = Request {
            provider: Provider::Hh,
            url: None,
            action: Action::Sync,
            profile: Path::new("isolated"),
            read_messages: false,
        };
        assert_eq!(
            serde_json::to_value(req).unwrap(),
            serde_json::json!({
                "provider":"hh","action":"sync","profile":"isolated","readMessages":false
            })
        );
    }
}
