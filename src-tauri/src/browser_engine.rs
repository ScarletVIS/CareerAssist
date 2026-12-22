//! A worker owns one isolated browser profile for the lifetime of a request.
//! Only bundled providers can run. The webview cannot supply a script, driver or URL.
mod bootstrap;
mod diagnostic;

use crate::diagnostics::record;
use diagnostic::Diagnostic;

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
const DEPENDENCY: &str = "Установите браузер в «Настройки → Подключения → Площадки». / Install the browser under Settings → Connections → Job sites.";
const PYTHON: &str = "Не удалось подготовить Python. Проверьте доступ к GitHub и свободное место на диске или выберите установку вручную. / Could not set up Python. Check GitHub access and available disk space or use manual installation.";
const PLAYWRIGHT: &str = "Не удалось установить Playwright. Проверьте доступ к PyPI и повторите установку. / Could not install Playwright. Check PyPI access and retry.";
const CHROMIUM: &str = "Не удалось установить Chromium. Проверьте подключение и свободное место на диске. / Could not install Chromium. Check your connection and available disk space.";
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
#[serde(tag = "action", rename_all = "lowercase")]
pub(crate) enum Action {
    Connect,
    Sync,
    Browse,
    Import { limit: u32 },
    Scheduled { limit: u32 },
    Probe,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Request<'a> {
    pub provider: Provider,
    #[serde(flatten)]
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
    #[serde(default, rename = "rateLimited")]
    pub rate_limited: bool,
    #[serde(rename = "retryAfter")]
    pub retry_after: Option<String>,
    pub diagnostic: Option<Diagnostic>,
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
            return Err(INVALID_PYTHON.into());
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

async fn succeeds(cmd: &mut Command, seconds: u64) -> bool {
    timeout(Duration::from_secs(seconds), cmd.status())
        .await
        .is_ok_and(|result| result.is_ok_and(|status| status.success()))
}

// Avoid launching the Microsoft Store or prompting to install Xcode tools.
fn installed_tool(name: &str) -> Option<OsString> {
    env::split_paths(&env::var_os("PATH")?)
        .filter(|dir| dir.is_absolute())
        .filter(|dir| !cfg!(windows) || !dir.ends_with("WindowsApps"))
        .filter(|dir| !cfg!(target_os = "macos") || dir != Path::new("/usr/bin"))
        .map(|dir| dir.join(format!("{name}{}", env::consts::EXE_SUFFIX)))
        .find(|path| path.is_file())
        .map(PathBuf::into_os_string)
}

fn installed_python() -> Option<OsString> {
    installed_tool(if cfg!(windows) { "python" } else { "python3" })
}

fn retire_venv(dir: &Path, target: &Path) -> Result<(), &'static str> {
    match fs::rename(dir.join("venv"), target) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err(STORAGE),
    }
}

// Browser archives can exceed the per-user quota of a RAM-backed /tmp.
fn setup_command(program: &OsString, scratch: &Path) -> Command {
    let mut cmd = command(program);
    for key in ["TMPDIR", "TEMP", "TMP"] {
        cmd.env(key, scratch);
    }
    cmd
}

async fn install_with_uv(
    dir: &Path,
    uv: &OsString,
    scratch: &Path,
    base: Option<&OsString>,
) -> Result<(), &'static str> {
    let mut create = setup_command(uv, scratch);
    create
        .current_dir(dir)
        .env("UV_PYTHON_INSTALL_DIR", dir.join("python"))
        .env("UV_PYTHON_INSTALL_BIN", "0")
        .env("UV_PYTHON_INSTALL_REGISTRY", "0")
        .args(["venv", "--no-config", "--no-cache"]);
    if let Some(base) = base {
        create.args(["--no-python-downloads", "--python"]).arg(base);
    } else {
        create.args(["--managed-python", "--python", "3.12"]);
    }
    if !succeeds(create.arg(dir.join("venv")), 600).await {
        return Err(PYTHON);
    }
    if !succeeds(
        setup_command(uv, scratch)
            .current_dir(dir)
            .args([
                "pip",
                "install",
                "--no-config",
                "--no-cache",
                "--no-python-downloads",
                "--only-binary",
                ":all:",
                "--python",
            ])
            .arg(managed_python(dir))
            .arg(format!("playwright=={VERSION}")),
        600,
    )
    .await
    {
        return Err(PLAYWRIGHT);
    }
    Ok(())
}

async fn prepare_python(
    dir: &Path,
    base: Option<OsString>,
    local_uv: Option<OsString>,
) -> Result<(), &'static str> {
    // venv preserves old launchers and package metadata by default. A retry
    // must never mix interpreters or trust an interrupted installation.
    let staging = tempfile::tempdir_in(dir).map_err(|_| STORAGE)?;
    retire_venv(dir, &staging.path().join("previous"))?;
    let mut compatible = None;
    if let Some(base) = base
        && succeeds(
            command(&base).args([
                "-I",
                "-c",
                "import sys; sys.exit(sys.version_info < (3, 10))",
            ]),
            10,
        )
        .await
    {
        if succeeds(
            setup_command(&base, staging.path())
                .args(["-I", "-m", "venv"])
                .arg(dir.join("venv")),
            120,
        )
        .await
        {
            if succeeds(
                setup_command(&managed_python(dir).into_os_string(), staging.path())
                    .args([
                        "-I",
                        "-m",
                        "pip",
                        "--isolated",
                        "install",
                        "--disable-pip-version-check",
                        "--no-cache-dir",
                        "--only-binary=:all:",
                    ])
                    .arg(format!("playwright=={VERSION}")),
                600,
            )
            .await
            {
                return Ok(());
            }
            // This Python may have no compatible binary wheels.
        } else {
            // Some distributions omit ensurepip. uv can use this Python as-is.
            compatible = Some(base);
        }
        retire_venv(dir, &staging.path().join("partial"))?;
    }

    if let Some(uv) = local_uv {
        match install_with_uv(dir, &uv, staging.path(), compatible.as_ref()).await {
            Ok(()) => return Ok(()),
            Err(PLAYWRIGHT) if compatible.is_none() => return Err(PLAYWRIGHT),
            Err(_) => retire_venv(dir, &staging.path().join("local-uv"))?,
        }
    }
    let uv = bootstrap::download(staging.path()).await?;
    if let Some(base) = compatible {
        if install_with_uv(dir, &uv, staging.path(), Some(&base))
            .await
            .is_ok()
        {
            return Ok(());
        }
        retire_venv(dir, &staging.path().join("system-python"))?;
    }
    install_with_uv(dir, &uv, staging.path(), None).await
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Channel {
    Chromium,
    Chrome,
}

impl Channel {
    fn name(self) -> &'static str {
        match self {
            Self::Chromium => "chromium",
            Self::Chrome => "chrome",
        }
    }

    fn installed(dir: &Path) -> Option<Self> {
        let marker = fs::read_to_string(dir.join("ready")).ok()?;
        match marker.as_str() {
            VERSION => Some(Self::Chromium),
            "chrome" if cfg!(target_os = "linux") => Some(Self::Chrome),
            _ => None,
        }
    }
}

async fn probe(root: &Path, dir: &Path, channel: Channel) -> Result<(), Diagnostic> {
    let check = run_worker::<serde_json::Value>(
        root,
        Request {
            provider: Provider::Hh,
            url: None,
            action: Action::Probe,
            profile: dir,
            read_messages: false,
        },
        Some(channel),
        || {},
    )
    .await;
    match check {
        Ok(reply) if reply.result == "ok" => Ok(()),
        Ok(reply) => Err(reply.diagnostic.unwrap_or_default()),
        Err(e) if e == DEPENDENCY => Err(Diagnostic::Dependency),
        Err(e) if e == TIMEOUT => Err(Diagnostic::Timeout),
        Err(_) => Err(Diagnostic::Unknown),
    }
}

async fn download(dir: &Path) -> Result<(), String> {
    let base = configured_python()?.or_else(installed_python);
    prepare_python(dir, base, installed_tool("uv")).await?;
    let scratch = tempfile::tempdir_in(dir).map_err(|_| STORAGE)?;
    if !succeeds(
        setup_command(&managed_python(dir).into_os_string(), scratch.path())
            .env("PLAYWRIGHT_BROWSERS_PATH", dir.join("chromium"))
            .args([
                "-I",
                "-m",
                "playwright",
                "install",
                "--no-shell",
                "chromium",
            ]),
        30 * 60,
    )
    .await
    {
        return Err(CHROMIUM.into());
    }
    Ok(())
}

const BUSY: &str = "Перед установкой закройте окна браузера CareerAssist. / Close CareerAssist browser windows before installing.";

pub(crate) async fn install(root: &Path) -> Result<&'static str, String> {
    let setup_error = |error: String| {
        let (stage, code) = match error.as_str() {
            CHROMIUM => ("chromium", "playwright install --no-shell chromium"),
            PLAYWRIGHT => ("playwright", "pip install playwright"),
            STORAGE => ("worker", "browser-runtime"),
            BUSY => ("worker", "profile_locked"),
            _ => ("python", "browser_install"),
        };
        record(root, stage, &error, diagnostic::details(code));
        error
    };
    let storage_error = |_| setup_error(STORAGE.into());
    let _hh = Provider::Hh.lock(root, BUSY).map_err(setup_error)?;
    let _linkedin = Provider::Linkedin.lock(root, BUSY).map_err(setup_error)?;
    let dir = runtime(root);
    fs::create_dir_all(&dir).map_err(storage_error)?;
    let ready = dir.join("ready");

    // Recheck an already selected Chrome offline, even if the Chromium cache is gone.
    if Channel::installed(&dir) == Some(Channel::Chrome)
        && probe(root, &dir, Channel::Chrome).await.is_ok()
    {
        return Ok("chrome_ready");
    }

    // An earlier install may have completed the download but failed the launch check.
    let mut channel = Channel::Chromium;
    let mut check = if managed_python(&dir).is_file() {
        probe(root, &dir, channel).await
    } else {
        Err(Diagnostic::Dependency)
    };
    if check.is_err() && ready.is_file() {
        fs::remove_file(&ready).map_err(storage_error)?;
    }
    if matches!(
        check,
        Err(Diagnostic::Dependency | Diagnostic::MissingExecutable | Diagnostic::Unknown)
    ) {
        download(&dir).await.map_err(setup_error)?;
        check = probe(root, &dir, channel).await;
    }
    // Only a sandbox failure can select the system browser. Never disable sandboxing.
    if cfg!(target_os = "linux") && matches!(check, Err(Diagnostic::Sandbox)) {
        channel = Channel::Chrome;
        check = probe(root, &dir, channel).await;
        if check.is_err() {
            Diagnostic::Sandbox.log(root, "probe", Channel::Chromium, "BrowserType.launch");
        }
    }
    if let Err(error) = check {
        error.log(root, "probe", channel, "BrowserType.launch");
        return Err(error.message(channel).into());
    }
    let marker = if channel == Channel::Chrome {
        "chrome"
    } else {
        VERSION
    };
    fs::write(ready, marker).map_err(storage_error)?;
    if channel == Channel::Chrome {
        Diagnostic::chrome_fallback(root);
    }
    Ok(channel.name())
}

const TIMEOUT: &str = "Истекло время ожидания браузера. / Browser timed out.";

pub(crate) const LAUNCH_FAILED: &str = "Не удалось запустить браузер. Подробности в «Настройки → Логи». / Could not launch the browser. See Settings → Logs for details.";
const INVALID_PYTHON: &str = "Проверьте путь к Python в CAREERASSIST_BROWSER_PYTHON. / Check the Python path in CAREERASSIST_BROWSER_PYTHON.";

pub(crate) fn already_reported(message: &str) -> bool {
    matches!(
        message,
        LAUNCH_FAILED | WORKER | TIMEOUT | DEPENDENCY | INVALID_PYTHON
    )
}

pub(crate) async fn run<T: DeserializeOwned>(
    app: &tauri::AppHandle,
    root: &Path,
    request: Request<'_>,
) -> Result<Reply<T>, String> {
    let dir = runtime(root);
    let managed = Channel::installed(&dir);
    use crate::site_alerts;
    let provider = request.provider;
    let action = match request.action {
        Action::Connect => site_alerts::Action::Connect,
        Action::Browse => site_alerts::Action::Browse,
        Action::Import { .. } => site_alerts::Action::Import,
        Action::Scheduled { .. } if request.url.is_some_and(|url| url.contains("/jobs/view/")) => {
            site_alerts::Action::Description
        }
        Action::Scheduled { .. } => site_alerts::Action::Search,
        Action::Sync => site_alerts::Action::Sync,
        Action::Probe => unreachable!("probes use run_worker directly"),
    };
    let result = run_worker::<T>(root, request, managed, || {
        site_alerts::captcha(app, provider, action)
    })
    .await;
    let site = match provider {
        Provider::Hh => "hh.ru",
        Provider::Linkedin => "LinkedIn",
    };
    match &result {
        Ok(reply) if reply.result == "dependency" => {
            reply
                .diagnostic
                .as_ref()
                .unwrap_or(&Diagnostic::Dependency)
                .log(root, "worker", managed.unwrap_or(Channel::Chromium), site);
        }
        // STORAGE can also originate before run_worker. Let the calling operation report it.
        Err(message) if message != STORAGE => {
            record(root, "worker", message, diagnostic::details(site))
        }
        _ => (),
    }
    result
}

async fn run_worker<T: DeserializeOwned>(
    root: &Path,
    request: Request<'_>,
    managed: Option<Channel>,
    on_captcha: impl FnOnce(),
) -> Result<Reply<T>, String> {
    let scripts = tempfile::Builder::new()
        .prefix("worker-")
        .tempdir_in(root)
        .map_err(|_| STORAGE)?;
    let script = scripts.path().join("browser-engine.py");
    fs::write(&script, ENGINE).map_err(|_| STORAGE)?;
    fs::write(scripts.path().join("browser_hh.py"), HH).map_err(|_| STORAGE)?;
    fs::write(scripts.path().join("browser_linkedin.py"), LINKEDIN).map_err(|_| STORAGE)?;
    let mut cmd = if let Some(channel) = managed {
        let mut cmd = command(&managed_python(&runtime(root)).into_os_string());
        cmd.env("CAREERASSIST_BROWSER_CHANNEL", channel.name());
        cmd.env("PLAYWRIGHT_BROWSERS_PATH", runtime(root).join("chromium"));
        cmd
    } else {
        command(
            &configured_python()?
                .or_else(installed_python)
                .ok_or(DEPENDENCY)?,
        )
    };
    // A scheduled worker must be able to run without a desktop session.
    if matches!(request.action, Action::Scheduled { .. }) {
        cmd.env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("XAUTHORITY");
    }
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
        Action::Import { .. } | Action::Scheduled { .. } => 165,
        Action::Browse => 24 * 60 * 60,
    };
    let bytes = serde_json::to_vec(&request).map_err(|_| STORAGE)?;
    timeout(Duration::from_secs(seconds), async {
        let mut input = child.stdin.take().ok_or(WORKER)?;
        input.write_all(&bytes).await.map_err(|_| WORKER)?;
        drop(input);
        let output = child.stdout.take().ok_or(WORKER)?;
        let reply = read_reply(output, on_captcha).await?;
        if !child.wait().await.is_ok_and(|s| s.success()) {
            return Err(WORKER.to_string());
        }
        Ok(reply)
    })
    .await
    .map_err(|_| TIMEOUT)?
}

// Interactive sign-in can signal a CAPTCHA before the user finishes. Consume
// the callback once, even when the final reply also reports the same CAPTCHA.
async fn read_reply<T: DeserializeOwned>(
    mut output: impl tokio::io::AsyncRead + Unpin,
    notify: impl FnOnce(),
) -> Result<Reply<T>, String> {
    let mut data = Vec::new();
    let first = output.read_u8().await.map_err(|_| WORKER)?;
    let mut notify = Some(notify);
    if first == b'!' {
        if let Some(callback) = notify.take() {
            callback();
        }
    } else {
        data.push(first);
    }
    output
        .take(MAX_BYTES + 1)
        .read_to_end(&mut data)
        .await
        .map_err(|_| WORKER)?;
    if data.len() > MAX_BYTES as usize {
        return Err(WORKER.into());
    }
    let reply: Reply<T> = serde_json::from_slice(&data).map_err(|_| WORKER.to_string())?;
    if reply.result == "captcha"
        && let Some(callback) = notify
    {
        callback();
    }
    Ok(reply)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn captcha_progress_is_delivered_once_even_if_sign_in_times_out() {
        for (prefix, result, expected) in [
            ("!", "ok", 1),
            ("!", "captcha", 1),
            ("", "captcha", 1),
            ("", "challenge", 0),
        ] {
            let payload = format!(r#"{prefix}{{"result":"{result}","items":[],"partial":false}}"#);
            let mut alerts = 0;
            let reply = read_reply::<serde_json::Value>(payload.as_bytes(), || alerts += 1)
                .await
                .unwrap();
            assert_eq!(reply.result, result);
            assert_eq!(alerts, expected);
        }
    }

    #[tokio::test]
    #[ignore = "downloads Playwright and Chromium into a temporary directory"]
    async fn install_and_launch_managed_chromium() {
        let root = tempfile::tempdir().unwrap();
        install(root.path()).await.unwrap();
        assert!(runtime(root.path()).join("ready").is_file());
    }

    #[cfg(unix)]
    fn executable(path: &Path, script: &str) -> OsString {
        use std::os::unix::fs::PermissionsExt;
        fs::write(path, format!("#!/bin/sh\nset -eu\n{script}\n")).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
        path.as_os_str().to_owned()
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn missing_or_old_python_uses_private_python_and_binary_packages() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let old = executable(&dir.join("old"), "exit 1");
        let broken_pip = executable(
            &dir.join("broken-pip"),
            r#"
            if [ "$2" = "-c" ]; then exit 0; fi
            mkdir -p "$4/bin"
            ln -s /bin/false "$4/bin/python"
        "#,
        );
        let uv = executable(
            &dir.join("uv"),
            r#"
            if [ "$1" = venv ]; then
                if [ -e venv ]; then touch stale; fi
                echo "$UV_PYTHON_INSTALL_DIR:$UV_PYTHON_INSTALL_REGISTRY:$UV_PYTHON_INSTALL_BIN" > isolation
                printf '%s\n' "$TMPDIR" "$TEMP" "$TMP" > scratch
                echo "$@" > create
                mkdir -p venv
            else
                echo "$@" > packages
            fi
        "#,
        );
        for base in [None, Some(old), Some(broken_pip)] {
            prepare_python(dir, base, Some(uv.clone())).await.unwrap();
            assert!(!dir.join("stale").exists());
            let scratch = fs::read_to_string(dir.join("scratch")).unwrap();
            let paths = scratch.lines().map(Path::new).collect::<Vec<_>>();
            assert_eq!(paths, [paths[0]; 3]);
            assert_eq!(paths[0].parent(), Some(dir));
            assert!(!paths[0].exists());
            assert_eq!(
                fs::read_to_string(dir.join("isolation")).unwrap().trim(),
                format!("{}:0:0", dir.join("python").display())
            );
            let create = fs::read_to_string(dir.join("create")).unwrap();
            assert!(create.contains("--managed-python --python 3.12"));
            assert!(!create.contains("--no-python-downloads"));
            let packages = fs::read_to_string(dir.join("packages")).unwrap();
            assert!(packages.contains("--only-binary :all: --python"));
            assert!(packages.contains(managed_python(dir).to_str().unwrap()));
            assert!(packages.contains(&format!("playwright=={VERSION}")));
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn uv_can_reuse_python_when_ensurepip_is_missing() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let base = executable(
            &dir.join("python3"),
            r#"
            if [ "$2" = "-c" ]; then exit 0; fi
            mkdir "$4"
            exit 1
        "#,
        );
        let uv = executable(
            &dir.join("uv"),
            r#"
            if [ "$1" = venv ]; then
                if [ -e venv ]; then touch stale; fi
                echo "$@" > create
            fi
        "#,
        );
        prepare_python(dir, Some(base.clone()), Some(uv))
            .await
            .unwrap();
        assert!(!dir.join("stale").exists());
        let create = fs::read_to_string(dir.join("create")).unwrap();
        assert!(create.contains(&format!(
            "--no-python-downloads --python {}",
            base.to_string_lossy()
        )));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn ready_browser_is_probed_again_without_replacing_the_environment() {
        let root = tempfile::tempdir().unwrap();
        let dir = runtime(root.path());
        let python = managed_python(&dir);
        fs::create_dir_all(python.parent().unwrap()).unwrap();
        executable(
            &python,
            r#"cat >/dev/null
            echo '{"result":"ok","items":[],"partial":false}'"#,
        );
        fs::write(dir.join("ready"), VERSION).unwrap();
        install(root.path()).await.unwrap();
        assert!(python.is_file());
        assert_eq!(fs::read_to_string(dir.join("ready")).unwrap(), VERSION);
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn sandbox_failure_reuses_download_and_saves_tested_channel_for_workers() {
        let root = tempfile::tempdir().unwrap();
        let dir = runtime(root.path());
        let python = managed_python(&dir);
        fs::create_dir_all(python.parent().unwrap()).unwrap();
        executable(
            &python,
            r#"cat >/dev/null
        if [ "$CAREERASSIST_BROWSER_CHANNEL" = chromium ]; then
            echo '{"result":"dependency","items":[],"partial":false,"diagnostic":{"code":"sandbox","stderr":"private"}}'
        else
            echo '{"result":"ok","items":[],"partial":false}'
        fi"#,
        );
        assert_eq!(install(root.path()).await.unwrap(), "chrome");
        assert_eq!(Channel::installed(&dir), Some(Channel::Chrome));
        let log = fs::read_to_string(root.path().join("diagnostics.json")).unwrap();
        let entries: Vec<serde_json::Value> = serde_json::from_str(&log).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0]["level"], "warning");
        assert_eq!(entries[0]["stage"], "probe");
        assert!(
            entries[0]["message"]
                .as_str()
                .unwrap()
                .contains("Google Chrome")
        );
        assert!(log.contains("fallback=chrome"));
        assert!(log.contains("Chromium sandboxing failed!"));
        assert!(!log.contains("private"));
        assert_eq!(install(root.path()).await.unwrap(), "chrome_ready");
        assert_eq!(
            fs::read_to_string(root.path().join("diagnostics.json")).unwrap(),
            log
        );
        assert!(
            probe(root.path(), &dir, Channel::installed(&dir).unwrap())
                .await
                .is_ok()
        );
        executable(
            &python,
            r#"cat >/dev/null
        if [ "$CAREERASSIST_BROWSER_CHANNEL" = chromium ]; then
            echo '{"result":"dependency","items":[],"partial":false,"diagnostic":{"code":"sandbox"}}'
        else
            echo '{"result":"dependency","items":[],"partial":false,"diagnostic":{"code":"missing_executable"}}'
        fi"#,
        );
        assert!(
            install(root.path())
                .await
                .unwrap_err()
                .contains("Google Chrome")
        );
        assert!(Channel::installed(&dir).is_none());
        let entries: Vec<serde_json::Value> =
            serde_json::from_slice(&fs::read(root.path().join("diagnostics.json")).unwrap())
                .unwrap();
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0]["level"], "error");
        assert_eq!(entries[1]["level"], "error");
        assert_eq!(entries[2]["level"], "warning");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn library_failure_never_switches_channels_or_leaks_worker_output() {
        let root = tempfile::tempdir().unwrap();
        let dir = runtime(root.path());
        let python = managed_python(&dir);
        fs::create_dir_all(python.parent().unwrap()).unwrap();
        for name in ["libX11.so.6", "libX.so?token=private"] {
            executable(
                &python,
                &format!(
                    r#"cat >/dev/null
            test "$CAREERASSIST_BROWSER_CHANNEL" = chromium
            echo '{{"result":"dependency","items":[],"partial":false,"diagnostic":{{"code":"missing_library","library":"{name}"}}}}'"#
                ),
            );
            let message = install(root.path()).await.unwrap_err();
            let log = fs::read_to_string(root.path().join("diagnostics.json")).unwrap();
            assert!(log.contains(&message));
            assert!(log.contains("libX11.so.6"));
            assert!(!log.contains("private"));
            assert!(Channel::installed(&dir).is_none());
        }
    }

    #[test]
    fn scheduled_linkedin_requests_use_a_distinct_headless_action() {
        let request = Request {
            provider: Provider::Linkedin,
            action: Action::Scheduled { limit: 7 },
            profile: Path::new("isolated"),
            url: Some("https://www.linkedin.com/jobs/collections/recommended/"),
            read_messages: false,
        };
        assert_eq!(
            serde_json::to_value(request).unwrap(),
            serde_json::json!({
                "provider":"linkedin", "action":"scheduled", "limit":7, "profile":"isolated",
                "url":"https://www.linkedin.com/jobs/collections/recommended/", "readMessages":false
            })
        );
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
