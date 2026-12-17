//! Run the installed Claude Code binary. Only the CLI performs sign-in and handles credentials.
use super::{TokenUsage, cli, http::claude_usage};
use serde::{Deserialize, Serialize};
use std::{path::Path, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
    time::timeout,
};

const SETUP: &str = "Установите актуальную нативную версию Claude Code. Для нестандартного пути задайте CAREERASSIST_CLAUDE_BIN. / Install the current native Claude Code release or set CAREERASSIST_CLAUDE_BIN to its executable.";
const START: &str = "Не удалось запустить Claude Code. / Could not start Claude Code.";
const LOGIN: &str = "Войдите в Claude Code в разделе «Настройки» → «Подключение ИИ». / Sign in to Claude Code under Settings → AI connection.";
const ACCOUNT: &str = "Не удалось проверить профиль Claude Code. Обновите Claude Code и повторите попытку. / Could not verify the Claude Code profile. Update Claude Code and try again.";
const RESPONSE: &str = "Не удалось получить ответ Claude Code. Проверьте версию CLI, подключение и доступ к модели. / Could not get a Claude Code response. Check the CLI version, connection and model access.";
const LIMIT: &str = "Время ожидания Claude Code истекло. / Claude Code timed out.";
const MAX_OUTPUT: u64 = 512 * 1024;

fn command(state_dir: &Path, cwd: &Path) -> Result<Command, String> {
    let binary = cli::find("claude", "CAREERASSIST_CLAUDE_BIN").ok_or(SETUP)?;
    let mut cmd = cli::command(&binary, "CLAUDE_CONFIG_DIR", state_dir, cwd).map_err(|_| START)?;
    cmd.env("CLAUDE_CODE_SAFE_MODE", "1")
        .env("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1");
    Ok(cmd)
}

async fn authenticate(
    state_dir: &Path,
    action: &str,
    seconds: u64,
    failure: &str,
) -> Result<(), String> {
    // Verify that this CLI honours CLAUDE_CONFIG_DIR before changing any login.
    account(state_dir).await?;
    let cwd = tempfile::tempdir().map_err(|_| START)?;
    let mut cmd = command(state_dir, cwd.path())?;
    let status = timeout(
        Duration::from_secs(seconds),
        cmd.args(["auth", action])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .status(),
    )
    .await
    .map_err(|_| LIMIT)?
    .map_err(|_| START)?;
    if !status.success() {
        return Err(failure.into());
    }
    Ok(())
}

pub(super) async fn login(state_dir: &Path) -> Result<(), String> {
    authenticate(state_dir, "login", 300, "Не удалось войти в Claude Code. Повторите вход через браузер. / Claude Code sign-in failed. Try signing in again through the browser.").await
}

pub(super) async fn logout(state_dir: &Path) -> Result<(), String> {
    authenticate(
        state_dir,
        "logout",
        30,
        "Не удалось выйти из Claude Code. / Could not sign out of Claude Code.",
    )
    .await
}

// Never expose process diagnostics, echoed input or arbitrary fields from CLI output.
async fn run(
    cmd: &mut Command,
    input: Option<&str>,
    seconds: u64,
    failure: &str,
) -> Result<(Option<i32>, Vec<u8>), String> {
    let mut child = cmd
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|_| START)?;
    timeout(Duration::from_secs(seconds), async {
        if let Some(text) = input {
            let mut stdin = child.stdin.take().ok_or(START)?;
            stdin
                .write_all(text.as_bytes())
                .await
                .map_err(|_| failure)?;
        }
        let mut bytes = Vec::new();
        let read = child
            .stdout
            .take()
            .ok_or(START)?
            .take(MAX_OUTPUT + 1)
            .read_to_end(&mut bytes)
            .await
            .map_err(|_| failure)?;
        if read as u64 > MAX_OUTPUT {
            return Err(failure.to_owned());
        }
        let status = child.wait().await.map_err(|_| failure)?;
        Ok((status.code(), bytes))
    })
    .await
    .map_err(|_| LIMIT)?
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ClaudeAccount {
    signed_in: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    email: Option<String>,
}

fn parse_account(
    state_dir: &Path,
    code: Option<i32>,
    bytes: &[u8],
) -> Result<ClaudeAccount, String> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Status {
        logged_in: bool,
        config_directory: std::path::PathBuf,
        email: Option<String>,
    }
    let status: Status = serde_json::from_slice(bytes).map_err(|_| ACCOUNT)?;
    if code != Some(i32::from(!status.logged_in))
        || status
            .config_directory
            .canonicalize()
            .map_err(|_| ACCOUNT)?
            != state_dir.canonicalize().map_err(|_| ACCOUNT)?
    {
        return Err(ACCOUNT.into());
    }
    Ok(ClaudeAccount {
        signed_in: status.logged_in,
        email: status.email.filter(|email| {
            status.logged_in && email.len() <= 320 && !email.chars().any(char::is_control)
        }),
    })
}

pub(super) async fn account(state_dir: &Path) -> Result<ClaudeAccount, String> {
    let cwd = tempfile::tempdir().map_err(|_| START)?;
    let mut cmd = command(state_dir, cwd.path())?;
    let (code, bytes) = run(cmd.args(["auth", "status", "--json"]), None, 15, ACCOUNT).await?;
    parse_account(state_dir, code, &bytes)
}

fn configure_text(cmd: &mut Command, model: Option<&str>) {
    // --bare would also disable Claude Code's own sign-in. Safe mode keeps auth
    // while skipping CLAUDE.md, user plugins, settings, hooks and custom commands.
    cmd.args([
        "--print",
        "--output-format",
        "json",
        "--safe-mode",
        "--no-session-persistence",
        "--disable-slash-commands",
        "--strict-mcp-config",
        "--tools",
        "",
        "--permission-mode",
        "dontAsk",
        "--no-chrome",
        "--system-prompt",
        cli::INSTRUCTIONS,
    ]);
    if let Some(model) = model {
        cmd.arg(format!("--model={model}"));
    }
}

fn parse_answer(
    code: Option<i32>,
    bytes: &[u8],
    usage: &mut Option<TokenUsage>,
) -> Result<String, String> {
    #[derive(Deserialize)]
    struct Response {
        subtype: String,
        is_error: bool,
        result: Option<String>,
        #[serde(default)]
        usage: serde_json::Value,
    }
    let answer: Response = serde_json::from_slice(bytes).map_err(|_| RESPONSE)?;
    *usage = claude_usage(&answer.usage);
    if code != Some(0) || answer.is_error || answer.subtype != "success" {
        return Err(RESPONSE.into());
    }
    answer
        .result
        .filter(|text| !text.trim().is_empty())
        .ok_or_else(|| RESPONSE.into())
}

pub(super) async fn generate(
    prompt: String,
    state_dir: &Path,
    model: Option<&str>,
    usage: &mut Option<TokenUsage>,
) -> Result<String, String> {
    if !account(state_dir).await?.signed_in {
        return Err(LOGIN.into());
    }
    let cwd = tempfile::tempdir().map_err(|_| START)?;
    let mut cmd = command(state_dir, cwd.path())?;
    configure_text(&mut cmd, model);
    let (code, bytes) = run(&mut cmd, Some(&prompt), 120, RESPONSE).await?;
    parse_answer(code, &bytes, usage)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn status_checks_the_isolated_directory_and_exposes_only_account_identity() {
        let state = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let status = |logged_in| {
            json!({
                "loggedIn": logged_in, "configDirectory": state.path(),
                "email": "user@example.org", "extra": "private"
            })
            .to_string()
        };
        let logged_in = status(true);
        let info = parse_account(state.path(), Some(0), logged_in.as_bytes()).unwrap();
        assert_eq!(
            serde_json::to_value(info).unwrap(),
            json!({"signedIn":true,"email":"user@example.org"})
        );
        let info = parse_account(state.path(), Some(1), status(false).as_bytes()).unwrap();
        assert_eq!(
            serde_json::to_value(info).unwrap(),
            json!({"signedIn":false})
        );
        assert!(parse_account(other.path(), Some(0), logged_in.as_bytes()).is_err());
        assert!(parse_account(state.path(), Some(1), logged_in.as_bytes()).is_err());
        assert!(parse_account(state.path(), Some(0), b"{}").is_err());
    }

    #[test]
    fn text_only_command_has_no_tools_or_stored_conversation() {
        for model in [None, Some("sonnet")] {
            let mut cmd = Command::new("claude");
            configure_text(&mut cmd, model);
            let args: Vec<_> = cmd
                .as_std()
                .get_args()
                .map(|s| s.to_str().unwrap())
                .collect();
            for flag in [
                "--print",
                "--safe-mode",
                "--no-session-persistence",
                "--disable-slash-commands",
                "--strict-mcp-config",
            ] {
                assert!(args.contains(&flag));
            }
            assert!(args.windows(2).any(|a| a == ["--tools", ""]));
            assert_eq!(args.contains(&"--model=sonnet"), model.is_some());
        }
    }

    #[test]
    fn accepts_only_a_successful_text_reply_and_discards_diagnostics() {
        let success = br#"{"subtype":"success","is_error":false,"result":"Example"}"#;
        let mut usage = None;
        assert_eq!(
            parse_answer(Some(0), success, &mut usage).unwrap(),
            "Example"
        );
        assert_eq!(usage, None);
        assert_eq!(
            parse_answer(Some(1), success, &mut usage).unwrap_err(),
            RESPONSE
        );
        let error = br#"{"subtype":"success","is_error":true,"result":"Private details"}"#;
        assert_eq!(
            parse_answer(Some(0), error, &mut usage).unwrap_err(),
            RESPONSE
        );
        assert_eq!(
            parse_answer(Some(0), b"Private details", &mut usage).unwrap_err(),
            RESPONSE
        );
    }

    #[test]
    fn uses_result_usage_once_including_when_the_cli_returns_an_error() {
        let mut usage = None;
        let success = br#"{"subtype":"success","is_error":false,"result":"Example",
            "usage":{"input_tokens":3,"cache_read_input_tokens":7,"output_tokens":5},
            "modelUsage":{"test":{"inputTokens":3,"outputTokens":5}}}"#;
        assert_eq!(
            parse_answer(Some(0), success, &mut usage).unwrap(),
            "Example"
        );
        assert_eq!(
            usage,
            Some(TokenUsage {
                input: 10,
                output: 5
            })
        );
        let error = br#"{"subtype":"error_max_turns","is_error":true,
            "usage":{"input_tokens":2,"output_tokens":4}}"#;
        assert_eq!(
            parse_answer(Some(1), error, &mut usage).unwrap_err(),
            RESPONSE
        );
        assert_eq!(
            usage,
            Some(TokenUsage {
                input: 2,
                output: 4
            })
        );
    }
}
