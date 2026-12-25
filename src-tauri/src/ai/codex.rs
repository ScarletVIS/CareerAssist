//! Text-only sessions in the official Codex CLI's stdio app-server.
use super::{TokenUsage, cli};
use serde::Serialize;
use serde_json::{Value, json};
use std::{collections::HashSet, io, path::Path, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, ChildStdout, Command},
    time::timeout,
};

const SETUP: &str = "Установите Codex CLI 0.170.0 или новее. Для нестандартного пути задайте CAREERASSIST_CODEX_BIN. / Install Codex CLI 0.170.0 or later, or set CAREERASSIST_CODEX_BIN to its executable.";
const LOGIN: &str = "Войдите в ChatGPT в разделе «Настройки» → «Подключение ИИ». / Sign in to ChatGPT under Settings → AI connection.";
const START: &str = "Не удалось запустить Codex. / Could not start Codex.";
const ISOLATION: &str = "Codex не подтвердил изоляцию текстового сеанса. Обновите CLI и проверьте его настройки. / Codex could not confirm a text-only session. Update the CLI and check its configuration.";
const RESPONSE: &str = "Не удалось получить текст из Codex. Проверьте подключение и доступ к модели. / Could not obtain a response from Codex. Check your connection and model access.";
const ACCOUNT: &str = "Не удалось проверить аккаунт Codex. / Could not check the Codex account.";
const MODELS: &str =
    "Не удалось загрузить список моделей Codex. / Could not load the Codex model list.";
const MODEL_MISMATCH: &str = "Codex не подтвердил выбранную модель. Выберите другую модель или автоматический выбор в настройках. / Codex did not confirm the selected model. Choose a different model or automatic selection in Settings.";
const LIMIT: &str = "Время ожидания Codex истекло. / Codex timed out.";
const MAX_LINE: u64 = 2 * 1024 * 1024;
const MAX_TEXT: usize = 128 * 1024;
const MODEL_PAGE_SIZE: usize = 20;

fn start_command(state_dir: &Path, cwd: &Path) -> Result<Command, String> {
    let binary = cli::find("codex", "CAREERASSIST_CODEX_BIN").ok_or(SETUP)?;
    cli::command(&binary, "CODEX_HOME", state_dir, cwd).map_err(|_| START.into())
}

async fn auth_command(
    state_dir: &Path,
    args: &[&str],
    seconds: u64,
    failure: &str,
) -> Result<(), String> {
    let cwd = tempfile::tempdir().map_err(|_| START)?;
    let mut cmd = start_command(state_dir, cwd.path())?;
    let status = timeout(
        Duration::from_secs(seconds),
        cmd.args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .status(),
    )
    .await
    .map_err(|_| LIMIT)?
    .map_err(|_| START)?;
    if status.success() {
        Ok(())
    } else {
        Err(failure.into())
    }
}

pub(super) async fn login(state_dir: &Path) -> Result<(), String> {
    auth_command(
        state_dir,
        &["login", "-c", "forced_login_method=\"chatgpt\""],
        300,
        LOGIN,
    )
    .await
}

pub(super) async fn logout(state_dir: &Path) -> Result<(), String> {
    auth_command(
        state_dir,
        &["logout"],
        30,
        "Не удалось завершить сеанс Codex. / Could not sign out of Codex.",
    )
    .await
}

struct Protocol<R, W> {
    input: W,
    output: BufReader<R>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CodexAccount {
    signed_in: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    email: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CodexModel {
    id: String,
    display_name: String,
}

#[derive(Serialize)]
pub(crate) struct CodexModelPage {
    items: Vec<CodexModel>,
    before: Option<String>,
}

fn valid_cursor(cursor: &str) -> bool {
    !cursor.is_empty() && cursor.len() <= 4096
}

fn model_for_picker(value: &Value) -> Option<CodexModel> {
    if value["hidden"] == true
        || value["inputModalities"]
            .as_array()
            .is_some_and(|modalities| !modalities.iter().any(|mode| mode == "text"))
    {
        return None;
    }
    // The protocol's `model` slug is accepted by `thread/start`; `id` is catalog metadata.
    let id = value["model"].as_str()?;
    if id.is_empty() || id.len() > 200 || id.chars().any(|ch| ch.is_control() || ch.is_whitespace())
    {
        return None;
    }
    let display_name = value["displayName"]
        .as_str()
        .map(str::trim)
        .filter(|label| {
            !label.is_empty() && label.len() <= 200 && !label.chars().any(char::is_control)
        })
        .unwrap_or(id);
    Some(CodexModel {
        id: id.into(),
        display_name: display_name.into(),
    })
}

fn chatgpt_account(result: &Value) -> CodexAccount {
    let account = &result["account"];
    let signed_in = account["type"] == "chatgpt";
    let email = if signed_in {
        account["email"].as_str().map(str::trim).filter(|email| {
            email.len() <= 254
                && !email
                    .chars()
                    .any(|ch| ch.is_control() || ch.is_whitespace())
                && email.split_once('@').is_some_and(|(local, domain)| {
                    !local.is_empty() && !domain.is_empty() && !domain.contains('@')
                })
        })
    } else {
        None
    };
    CodexAccount {
        signed_in,
        email: email.map(str::to_owned),
    }
}

impl<R: AsyncRead + Unpin, W: AsyncWrite + Unpin> Protocol<R, W> {
    async fn send(&mut self, value: Value) -> Result<(), String> {
        let mut bytes = serde_json::to_vec(&value).map_err(|_| RESPONSE)?;
        bytes.push(b'\n');
        self.input.write_all(&bytes).await.map_err(|_| RESPONSE)?;
        self.input.flush().await.map_err(|_| RESPONSE.into())
    }

    async fn next(&mut self) -> Result<Value, String> {
        let mut line = Vec::new();
        let read = (&mut self.output)
            .take(MAX_LINE + 1)
            .read_until(b'\n', &mut line)
            .await
            .map_err(|_| RESPONSE)?;
        if read == 0 || read as u64 > MAX_LINE {
            return Err(RESPONSE.into());
        }
        let msg: Value = serde_json::from_slice(&line).map_err(|_| RESPONSE)?;
        if msg.get("method").is_some() && msg.get("id").is_some() {
            // No authorization callbacks, interactive tools or client-side execution.
            return Err(ISOLATION.into());
        }
        Ok(msg)
    }

    async fn request(&mut self, id: u32, method: &str, params: Value) -> Result<Value, String> {
        self.send(json!({"id":id,"method":method,"params":params}))
            .await?;
        loop {
            let msg = self.next().await?;
            if msg["id"] == id {
                return msg.get("result").cloned().ok_or_else(|| RESPONSE.into());
            }
        }
    }

    async fn initialize(&mut self) -> Result<(), String> {
        self.request(
            1,
            "initialize",
            json!({
                "clientInfo":{"name":"careerassist","version":env!("CARGO_PKG_VERSION")},
                "capabilities":{"experimentalApi":true}
            }),
        )
        .await?;
        self.send(json!({"method":"initialized"})).await
    }

    async fn read_account(&mut self) -> Result<CodexAccount, String> {
        let result = self
            .request(2, "account/read", json!({"refreshToken":false}))
            .await?;
        Ok(chatgpt_account(&result))
    }

    async fn initialize_signed_in(&mut self) -> Result<(), String> {
        self.initialize().await?;
        if !self.read_account().await?.signed_in {
            return Err(LOGIN.into());
        }
        Ok(())
    }

    async fn list_models(&mut self, cursor: Option<&str>) -> Result<CodexModelPage, String> {
        if cursor.is_some_and(|value| !valid_cursor(value)) {
            return Err(MODELS.into());
        }
        self.initialize_signed_in().await?;
        let page = self
            .request(
                3,
                "model/list",
                json!({"modelProvider":"openai","limit":MODEL_PAGE_SIZE,"cursor":cursor,"includeHidden":false}),
            )
            .await
            .map_err(|_| MODELS)?;
        let rows = page["data"]
            .as_array()
            .filter(|rows| rows.len() <= MODEL_PAGE_SIZE)
            .ok_or(MODELS)?;
        let before = match &page["nextCursor"] {
            Value::Null => None,
            Value::String(next) if valid_cursor(next) && Some(next.as_str()) != cursor => {
                Some(next.clone())
            }
            _ => return Err(MODELS.into()),
        };
        let mut model_ids = HashSet::new();
        let items = rows
            .iter()
            .filter_map(model_for_picker)
            .filter(|model| model_ids.insert(model.id.clone()))
            .collect();
        Ok(CodexModelPage { items, before })
    }

    async fn run(
        &mut self,
        prompt: String,
        cwd: &Path,
        model: Option<&str>,
        usage: &mut Option<TokenUsage>,
    ) -> Result<String, String> {
        self.initialize_signed_in().await?;
        let servers = self
            .request(3, "mcpServerStatus/list", json!({"limit":1}))
            .await?;
        if servers["data"] != json!([]) || !servers["nextCursor"].is_null() {
            return Err(ISOLATION.into());
        }
        let mut thread = json!({
            "cwd":cwd,"modelProvider":"openai","sandbox":"read-only","approvalPolicy":"never",
            "ephemeral":true,"environments":[],"selectedCapabilityRoots":[],"dynamicTools":[],
            "baseInstructions":cli::INSTRUCTIONS,
        });
        if let Some(model) = model {
            thread["model"] = json!(model);
        }
        let session = self.request(4, "thread/start", thread).await?;
        let thread_id = isolated_thread(&session)?;
        if model.is_some_and(|selected| session["model"].as_str() != Some(selected)) {
            return Err(MODEL_MISMATCH.into());
        }
        self.send(json!({"id":5,"method":"turn/start","params":{
            "threadId":thread_id,"environments":[],
            "input":[{"type":"text","text":prompt}]
        }}))
        .await?;
        let mut last_answer = None;
        loop {
            let msg = self.next().await?;
            if msg["id"] == 5 && msg.get("error").is_some() {
                return Err(RESPONSE.into());
            }
            let params = &msg["params"];
            if params["threadId"] != thread_id {
                continue;
            }
            match msg["method"].as_str() {
                Some("thread/tokenUsage/updated") => {
                    // Each request starts a fresh ephemeral thread. Its cumulative
                    // counts already include cached input and reasoning output.
                    let total = &params["tokenUsage"]["total"];
                    if let (Some(input), Some(output)) = (
                        total["inputTokens"].as_u64(),
                        total["outputTokens"].as_u64(),
                    ) {
                        *usage = Some(TokenUsage { input, output });
                    }
                }
                Some("hook/started" | "hook/completed") => return Err(ISOLATION.into()),
                Some("item/started" | "item/completed") => {
                    let item = &params["item"];
                    // A tool notification can arrive without an approval request.
                    // Never use a reply from a turn that left text-only mode.
                    if !matches!(
                        item["type"].as_str(),
                        Some(
                            "userMessage"
                                | "agentMessage"
                                | "reasoning"
                                | "plan"
                                | "contextCompaction"
                        )
                    ) {
                        return Err(ISOLATION.into());
                    }
                    if msg["method"] == "item/completed"
                        && item["type"] == "agentMessage"
                        && (item["phase"].is_null() || item["phase"] == "final_answer")
                    {
                        let answer = item["text"]
                            .as_str()
                            .filter(|s| !s.trim().is_empty() && s.len() <= MAX_TEXT)
                            .ok_or(RESPONSE)?;
                        last_answer = Some(answer.trim().to_owned());
                    }
                }
                Some("turn/completed") => {
                    if params["turn"]["status"] == "completed" {
                        return last_answer.ok_or_else(|| RESPONSE.into());
                    }
                    return Err(RESPONSE.into());
                }
                _ => {}
            }
        }
    }
}

fn isolated_thread(response: &Value) -> Result<&str, String> {
    let thread = &response["thread"];
    if thread["ephemeral"] != true
        || thread["environments"] != json!([])
        || !thread["forkedFromId"].is_null()
        || thread.get("turns").is_some_and(|turns| turns != &json!([]))
        || response["modelProvider"] != "openai"
        || response["approvalPolicy"] != "never"
        || response["sandbox"]["type"] != "readOnly"
        || response["sandbox"]["networkAccess"] != false
        || response["instructionSources"] != json!([])
    {
        return Err(ISOLATION.into());
    }
    thread["id"]
        .as_str()
        .filter(|id| !id.trim().is_empty())
        .ok_or_else(|| ISOLATION.into())
}

fn start_app_server(
    state_dir: &Path,
    cwd: &Path,
) -> Result<(Child, Protocol<ChildStdout, ChildStdin>), String> {
    let mut cmd = start_command(state_dir, cwd)?;
    cmd.args(["app-server", "--stdio", "--strict-config"]);
    for setting in [
        "chatgpt_base_url=\"https://chatgpt.com/backend-api/\"",
        "approval_policy=\"never\"",
        "web_search=\"disabled\"",
        "forced_login_method=\"chatgpt\"",
        "project_doc_max_bytes=0",
        "skills.include_instructions=false",
        "skills.bundled.enabled=false",
        "features.skip_host_skill_discovery=true",
        "features.shell_tool=false",
        "features.view_image=false",
        "features.plugins=false",
        "features.apps=false",
        "features.hooks=false",
        "features.memories=false",
        "features.skill_search=false",
        "features.multi_agent_v2=false",
        "agents.enabled=false",
        "analytics.enabled=false",
        "feedback.enabled=false",
    ] {
        cmd.args(["-c", setting]);
    }
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| {
            if e.kind() == io::ErrorKind::NotFound {
                SETUP
            } else {
                START
            }
        })?;
    let protocol = Protocol {
        input: child.stdin.take().ok_or(START)?,
        output: BufReader::new(child.stdout.take().ok_or(START)?),
    };
    Ok((child, protocol))
}

pub(super) async fn account(state_dir: &Path) -> Result<CodexAccount, String> {
    let cwd = tempfile::tempdir().map_err(|_| START)?;
    let (mut child, mut protocol) = start_app_server(state_dir, cwd.path())?;
    let result = timeout(Duration::from_secs(15), async {
        protocol.initialize().await?;
        protocol.read_account().await
    })
    .await;
    drop(protocol);
    let _ = child.kill().await;
    result
        .map_err(|_| LIMIT.to_owned())?
        .map_err(|_| ACCOUNT.into())
}

pub(super) async fn models(
    state_dir: &Path,
    before: Option<&str>,
) -> Result<CodexModelPage, String> {
    let cwd = tempfile::tempdir().map_err(|_| START)?;
    let (mut child, mut protocol) = start_app_server(state_dir, cwd.path())?;
    let result = timeout(Duration::from_secs(15), protocol.list_models(before)).await;
    drop(protocol);
    let _ = child.kill().await;
    result.map_err(|_| LIMIT.to_owned())?
}

pub(super) async fn generate(
    prompt: String,
    state_dir: &Path,
    model: Option<&str>,
    usage: &mut Option<TokenUsage>,
) -> Result<String, String> {
    let cwd = tempfile::tempdir().map_err(|_| START)?;
    let (mut child, mut protocol) = start_app_server(state_dir, cwd.path())?;
    let result = timeout(
        Duration::from_secs(120),
        protocol.run(prompt, cwd.path(), model, usage),
    )
    .await;
    drop(protocol);
    let _ = child.kill().await;
    result.map_err(|_| LIMIT.to_owned())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unverified_thread_never_receives_the_draft() {
        let session = json!({"thread":{"id":"demo","ephemeral":true,"environments":[],"turns":[],"forkedFromId":null},
            "modelProvider":"openai","approvalPolicy":"never","sandbox":{"type":"readOnly","networkAccess":false},
            "instructionSources":[]});
        assert_eq!(isolated_thread(&session).unwrap(), "demo");
        for (field, wrong) in [
            ("/thread/id", json!("")),
            ("/thread/turns", json!([{"id":"older-turn"}])),
            ("/thread/forkedFromId", json!("parent")),
            ("/thread/environments", Value::Null),
            ("/thread/environments", json!(["local"])),
            ("/thread/ephemeral", json!(false)),
            ("/sandbox/networkAccess", json!(true)),
            ("/sandbox/networkAccess", Value::Null),
            ("/instructionSources", json!(["personal.md"])),
            ("/modelProvider", json!("other")),
            ("/approvalPolicy", json!("on-request")),
        ] {
            let mut unsafe_session = session.clone();
            *unsafe_session.pointer_mut(field).unwrap() = wrong;
            assert!(isolated_thread(&unsafe_session).is_err(), "{field}");
        }
    }

    #[tokio::test]
    async fn tool_events_in_the_current_thread_invalidate_the_answer() {
        for (method, kind) in [
            ("item/started", "mcpToolCall"),
            ("item/completed", "commandExecution"),
            ("item/completed", "webSearch"),
            ("hook/started", "hook"),
        ] {
            let messages = [
                json!({"id":1,"result":{}}),
                json!({"id":2,"result":{"account":{"type":"chatgpt"}}}),
                json!({"id":3,"result":{"data":[],"nextCursor":null}}),
                json!({"id":4,"result":{"thread":{"id":"t","ephemeral":true,"environments":[]},
                    "modelProvider":"openai","approvalPolicy":"never","sandbox":{"type":"readOnly","networkAccess":false},
                    "instructionSources":[]}}),
                json!({"id":5,"result":{"turn":{"id":"one"}}}),
                json!({"method":method,"params":{"threadId":"t","item":{"type":kind}}}),
                json!({"method":"item/completed","params":{"threadId":"t","item":{"type":"agentMessage","text":"Ignored"}}}),
                json!({"method":"turn/completed","params":{"threadId":"t","turn":{"status":"completed"}}}),
            ];
            let wire = messages
                .iter()
                .map(Value::to_string)
                .collect::<Vec<_>>()
                .join("\n");
            let mut protocol = Protocol {
                input: Vec::new(),
                output: BufReader::new(wire.as_bytes()),
            };
            let result = protocol
                .run("Example".into(), Path::new("empty"), None, &mut None)
                .await;
            assert_eq!(result.unwrap_err(), ISOLATION, "{kind}");
        }
    }

    #[tokio::test]
    async fn stdio_protocol_releases_only_the_final_answer_after_isolated_handshake() {
        let session = json!({"thread":{"id":"t","ephemeral":true,"environments":[]},"model":"demo-model",
            "modelProvider":"openai","approvalPolicy":"never","sandbox":{"type":"readOnly","networkAccess":false},
            "instructionSources":[]});
        let messages = [
            json!({"id":1,"result":{}}),
            json!({"id":2,"result":{"account":{"type":"chatgpt"}}}),
            json!({"id":3,"result":{"data":[],"nextCursor":null}}),
            json!({"id":4,"result":session}),
            json!({"id":5,"result":{"turn":{"id":"one"}}}),
            json!({"method":"item/started","params":{"threadId":"other","item":{"type":"mcpToolCall"}}}),
            json!({"method":"item/started","params":{"threadId":"t","item":{"type":"agentMessage","text":""}}}),
            json!({"method":"thread/tokenUsage/updated","params":{"threadId":"t",
                "tokenUsage":{"total":{"inputTokens":5,"outputTokens":1}}}}),
            json!({"method":"thread/tokenUsage/updated","params":{"threadId":"t",
                "tokenUsage":{"total":{"inputTokens":30,"cachedInputTokens":8,"outputTokens":9,"reasoningOutputTokens":4},
                              "last":{"inputTokens":25,"outputTokens":8}}}}),
            json!({"method":"thread/tokenUsage/updated","params":{"threadId":"other",
                "tokenUsage":{"total":{"inputTokens":900,"outputTokens":900}}}}),
            json!({"method":"thread/tokenUsage/updated","params":{"threadId":"t",
                "tokenUsage":{"total":{"inputTokens":-2,"outputTokens":12}}}}),
            json!({"method":"item/completed","params":{"threadId":"t","item":{"type":"agentMessage","phase":"commentary","text":"Working"}}}),
            json!({"method":"item/completed","params":{"threadId":"other","item":{"type":"agentMessage","text":"Other session"}}}),
            json!({"method":"item/completed","params":{"threadId":"t","item":{"type":"agentMessage","phase":"final_answer","text":"Revised résumé"}}}),
            json!({"method":"turn/completed","params":{"threadId":"t","turn":{"status":"completed"}}}),
        ];
        let wire = messages
            .iter()
            .map(Value::to_string)
            .collect::<Vec<_>>()
            .join("\n");
        for model in [None, Some("demo-model"), Some("unavailable-model")] {
            let mut requests = Vec::new();
            let mut protocol = Protocol {
                input: &mut requests,
                output: BufReader::new(wire.as_bytes()),
            };
            let mut usage = None;
            let answer = protocol
                .run(
                    "Synthetic application".into(),
                    Path::new("empty"),
                    model,
                    &mut usage,
                )
                .await;
            let lines: Vec<Value> = String::from_utf8(requests)
                .unwrap()
                .lines()
                .map(|l| serde_json::from_str(l).unwrap())
                .collect();
            let start = lines
                .iter()
                .find(|line| line["method"] == "thread/start")
                .unwrap();
            assert_eq!(start["params"].get("model").and_then(Value::as_str), model);
            if model == Some("unavailable-model") {
                assert_eq!(usage, None);
                assert_eq!(answer.unwrap_err(), MODEL_MISMATCH);
                assert!(lines.iter().all(|line| line["method"] != "turn/start"));
                assert!(
                    lines
                        .iter()
                        .all(|line| !line.to_string().contains("Synthetic application"))
                );
                continue;
            }
            assert_eq!(answer.unwrap(), "Revised résumé");
            assert_eq!(
                usage,
                Some(TokenUsage {
                    input: 30,
                    output: 9
                })
            );
            assert_eq!(
                lines.last().unwrap()["params"]["input"][0]["text"],
                "Synthetic application"
            );
            assert!(
                lines[..lines.len() - 1]
                    .iter()
                    .all(|m| !m.to_string().contains("Synthetic application"))
            );
        }
    }

    async fn model_page(
        cursor: Option<&str>,
        result: Value,
    ) -> (Result<CodexModelPage, String>, Vec<Value>) {
        let wire = [
            json!({"id":1,"result":{}}),
            json!({"id":2,"result":{"account":{"type":"chatgpt"}}}),
            json!({"id":3,"result":result}),
        ]
        .iter()
        .map(Value::to_string)
        .collect::<Vec<_>>()
        .join("\n");
        let mut requests = Vec::new();
        let mut protocol = Protocol {
            input: &mut requests,
            output: BufReader::new(wire.as_bytes()),
        };
        let models = protocol.list_models(cursor).await;
        let requests = String::from_utf8(requests)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        (models, requests)
    }

    #[tokio::test]
    async fn the_model_picker_reads_public_catalog_slugs_one_page_at_a_time() {
        let first = json!({"data":[
            {"id":"catalog-first", "model":"first", "displayName":"First"},
            {"id":"catalog-first-duplicate", "model":"first", "displayName":"Duplicate"},
            {"id":"catalog-hidden", "model":"hidden", "displayName":"Hidden", "hidden":true},
            {"id":"catalog-image", "model":"image-only", "displayName":"Image only", "inputModalities":["image"]},
            {"id":"malformed", "model":"bad value", "displayName":"Malformed"}
        ],"nextCursor":"next-page"});
        let (models, requests) = model_page(None, first).await;
        assert_eq!(
            serde_json::to_value(models.unwrap()).unwrap(),
            json!({"items":[{"id":"first","displayName":"First"}],"before":"next-page"})
        );
        assert_eq!(requests.len(), 4);
        assert_eq!(requests[3]["method"], "model/list");
        assert_eq!(
            requests[3]["params"],
            json!({
                "modelProvider":"openai","limit":20,"cursor":null,"includeHidden":false
            })
        );

        let second = json!({"data":[
            {"id":"catalog-second", "model":"second", "displayName":" "}
        ],"nextCursor":null});
        let (models, requests) = model_page(Some("next-page"), second).await;
        assert_eq!(requests.len(), 4);
        assert_eq!(requests[3]["params"]["cursor"], "next-page");
        assert_eq!(
            serde_json::to_value(models.unwrap()).unwrap(),
            json!({"items":[{"id":"second","displayName":"second"}],"before":null})
        );
    }

    #[tokio::test]
    async fn the_model_picker_rejects_oversized_pages_and_invalid_cursors() {
        let rows = vec![json!({"model":"model"}); 21];
        for result in [
            json!({"data":rows}),
            json!({"data":[],"nextCursor":""}),
            json!({"data":[],"nextCursor":"page"}),
            json!({"data":[],"nextCursor":"x".repeat(4097)}),
        ] {
            let (page, _) = model_page(Some("page"), result).await;
            assert_eq!(page.err().as_deref(), Some(MODELS));
        }
        let (page, requests) = model_page(Some(""), json!({})).await;
        assert_eq!(page.err().as_deref(), Some(MODELS));
        assert!(requests.is_empty());
    }

    #[tokio::test]
    async fn the_model_picker_needs_a_chatgpt_account() {
        let wire =
            "{\"id\":1,\"result\":{}}\n{\"id\":2,\"result\":{\"account\":{\"type\":\"apiKey\"}}}\n";
        let mut requests = Vec::new();
        let mut protocol = Protocol {
            input: &mut requests,
            output: BufReader::new(wire.as_bytes()),
        };
        assert_eq!(
            protocol.list_models(None).await.err().as_deref(),
            Some(LOGIN)
        );
        assert!(!String::from_utf8(requests).unwrap().contains("model/list"));
    }

    #[tokio::test]
    async fn account_probe_exposes_only_the_chatgpt_email_without_a_model_turn() {
        let wire = [
            json!({"id":1,"result":{}}),
            json!({"id":2,"result":{"userId":"other-data","account":{
                "type":"chatgpt","email":"demo@example.test","planType":"plus"
            }}}),
        ]
        .iter()
        .map(Value::to_string)
        .collect::<Vec<_>>()
        .join("\n");
        let mut requests = Vec::new();
        let mut protocol = Protocol {
            input: &mut requests,
            output: BufReader::new(wire.as_bytes()),
        };
        protocol.initialize().await.unwrap();
        let account = protocol.read_account().await.unwrap();
        assert_eq!(
            serde_json::to_value(account).unwrap(),
            json!({"signedIn":true,"email":"demo@example.test"})
        );
        let lines: Vec<Value> = String::from_utf8(requests)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(lines.len(), 3);
        assert_eq!(
            lines.last().unwrap(),
            &json!({"id":2,"method":"account/read","params":{"refreshToken":false}})
        );
        for (response, signed_in) in [
            (json!({"account":null}), false),
            (
                json!({"account":{"type":"apiKey","email":"demo@example.test"}}),
                false,
            ),
            (json!({"account":{"type":"chatgpt","email":null}}), true),
            (
                json!({"account":{"type":"chatgpt","email":"bad\naddress@example.test"}}),
                true,
            ),
        ] {
            assert_eq!(
                serde_json::to_value(chatgpt_account(&response)).unwrap(),
                json!({"signedIn":signed_in})
            );
        }
    }
}
