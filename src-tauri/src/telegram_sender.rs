//! Private Telegram user session. Only the local setup helper handles login codes.
use serde::Deserialize;
use serde_json::{Value, json};
use std::{env, ffi::OsString, path::Path, process::Stdio, time::Duration};
use tauri::{AppHandle, Manager};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
    sync::Mutex,
    time::timeout,
};

pub(crate) const HELPER: &str = include_str!("../../scripts/telegram-account.py");
const SETUP: &str = "Подключите личный аккаунт через telegram-account.py setup. / Connect a personal account with telegram-account.py setup.";
const PYTHON: &str = "Установите Python 3.9+ и выполните telegram-account.py setup. Для своего интерпретатора укажите CAREERASSIST_TELEGRAM_PYTHON. / Install Python 3.9+ and run telegram-account.py setup. A custom interpreter can be set with CAREERASSIST_TELEGRAM_PYTHON.";
const UNKNOWN: &str = "Telegram не подтвердил отправку. Проверьте переписку перед следующим откликом. / Telegram did not confirm delivery. Check the conversation.";
const CONNECTION: &str = "Проверьте подключение Telegram и состояние сеанса. / Check the Telegram connection and session.";
const MAX_REPLY: u64 = 2048;
static SESSION: Mutex<()> = Mutex::const_new(());

pub(crate) enum Delivery {
    Sent,
    Skipped(String),
    Pause(String),
    Uncertain(String),
}

#[derive(Deserialize)]
struct Reply {
    result: String,
    account: Option<String>,
    seconds: Option<u32>,
}

impl Reply {
    fn reason(&self) -> String {
        match self.result.as_str() {
            "dependency" => PYTHON.into(),
            "login" => SETUP.into(),
            "changed" => "Подключён другой аккаунт. Проверьте аккаунт и заново включите правило. / The account changed. Verify it and enable the rule again.".into(),
            "recipient" => "Telegram не разрешил отправку этому контакту. / This Telegram contact cannot receive the application.".into(),
            "content" => "Проверьте резюме и подпись к документу (до 1024 символов UTF-16). / Check the résumé and caption (up to 1024 UTF-16 units).".into(),
            "limited" => match self.seconds.filter(|s| *s > 0) {
                Some(s) => format!("Telegram ограничил отправку. Подождите {s} с. / Telegram restricted sending. Wait {s} seconds."),
                None => "Telegram ограничил отправку для аккаунта. / Telegram restricted sending for this account.".into(),
            },
            "connection" => CONNECTION.into(),
            _ => UNKNOWN.into(),
        }
    }
}

// Requests that fail before the worker starts are safe to identify separately.
// Once it starts, transport loss can hide a completed Telegram send.
enum Failure {
    Start(String),
    NoReply,
}

fn interpreter(profile: &Path) -> Result<OsString, Failure> {
    if let Some(path) = env::var_os("CAREERASSIST_TELEGRAM_PYTHON") {
        if !Path::new(&path).is_absolute() {
            return Err(Failure::Start(PYTHON.into()));
        }
        #[cfg(windows)]
        if !Path::new(&path)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
        {
            return Err(Failure::Start(PYTHON.into()));
        }
        return Ok(path);
    }
    let managed = profile.join("telegram-venv").join(if cfg!(windows) {
        "Scripts/python.exe"
    } else {
        "bin/python"
    });
    if managed.is_file() {
        Ok(managed.into_os_string())
    } else {
        Ok(if cfg!(windows) {
            "python.exe"
        } else {
            "python3"
        }
        .into())
    }
}

async fn invoke(app: &AppHandle, request: Value) -> Result<Reply, Failure> {
    let _session = SESSION.lock().await;
    let profile = app
        .path()
        .app_local_data_dir()
        .map_err(|_| Failure::Start(SETUP.into()))?;
    if !profile.join("telegram-account").join("api.json").is_file() {
        return Err(Failure::Start(SETUP.into()));
    }
    let mut cmd = Command::new(interpreter(&profile)?);
    cmd.args(["-I", "-X", "utf8", "-c", HELPER, "worker"])
        .arg(&profile)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .env_clear();
    for key in [
        "HOME",
        "USERPROFILE",
        "PATH",
        "SYSTEMROOT",
        "WINDIR",
        "LOCALAPPDATA",
        "APPDATA",
        "TMPDIR",
        "TMP",
        "TEMP",
        "LANG",
        "LC_ALL",
    ] {
        if let Some(value) = env::var_os(key) {
            cmd.env(key, value);
        }
    }
    #[cfg(windows)]
    cmd.creation_flags(0x08000000);
    let mut child = cmd.spawn().map_err(|_| Failure::Start(PYTHON.into()))?;
    let bytes = serde_json::to_vec(&request).map_err(|_| Failure::NoReply)?;
    timeout(Duration::from_secs(90), async {
        let mut stdin = child.stdin.take().ok_or(Failure::NoReply)?;
        stdin
            .write_all(&bytes)
            .await
            .map_err(|_| Failure::NoReply)?;
        drop(stdin);
        let stdout = child.stdout.take().ok_or(Failure::NoReply)?;
        let mut output = Vec::new();
        stdout
            .take(MAX_REPLY + 1)
            .read_to_end(&mut output)
            .await
            .map_err(|_| Failure::NoReply)?;
        if output.len() > MAX_REPLY as usize
            || !child.wait().await.is_ok_and(|status| status.success())
        {
            return Err(Failure::NoReply);
        }
        serde_json::from_slice(&output).map_err(|_| Failure::NoReply)
    })
    .await
    .map_err(|_| Failure::NoReply)?
}

pub(crate) async fn account(app: &AppHandle) -> Result<String, String> {
    let reply = invoke(app, json!({"action":"account"}))
        .await
        .map_err(|e| match e {
            Failure::Start(msg) => msg,
            Failure::NoReply => CONNECTION.into(),
        })?;
    if reply.result == "account"
        && let Some(id) = &reply.account
        && id
            .parse::<i64>()
            .is_ok_and(|v| v > 0 && v.to_string() == *id)
    {
        return Ok(id.clone());
    }
    Err(reply.reason())
}

pub(crate) async fn send(
    app: &AppHandle,
    expected_account: &str,
    username: &str,
    caption: &str,
    resume: &str,
) -> Delivery {
    let request = json!({"action":"send","expected_account":expected_account,"username":username,"caption":caption,"resume":resume});
    match invoke(app, request).await {
        Ok(reply) => match reply.result.as_str() {
            "sent" => Delivery::Sent,
            "recipient" | "content" => Delivery::Skipped(reply.reason()),
            "changed" | "limited" | "dependency" | "login" | "connection" => {
                Delivery::Pause(reply.reason())
            }
            _ => Delivery::Uncertain(reply.reason()),
        },
        Err(Failure::Start(msg)) => Delivery::Pause(msg),
        Err(Failure::NoReply) => Delivery::Uncertain(UNKNOWN.into()),
    }
}
