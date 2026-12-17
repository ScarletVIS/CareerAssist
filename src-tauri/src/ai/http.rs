//! Text-only, user-initiated calls. Endpoints are fixed by the application.
use super::TokenUsage;
use reqwest::{Client, RequestBuilder, Response, StatusCode, header::HeaderValue, redirect};
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::Duration;

const CLAUDE_MESSAGES: &str = "https://api.anthropic.com/v1/messages";
const OLLAMA_CHAT: &str = "http://127.0.0.1:11434/api/chat";
const RESPONSE_LIMIT: usize = 512 * 1024;
const TOO_LARGE: &str = "Ответ слишком большой. Сократите черновик и повторите запрос. / AI response is too large. Shorten the draft and try again.";
const INCOMPLETE: &str = "Модель вернула неполный текст. Сократите черновик и попробуйте снова. / The model returned an incomplete draft. Shorten the input and try again.";

fn client() -> Result<Client, String> {
    Client::builder()
        .no_proxy()
        .redirect(redirect::Policy::none())
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(180))
        .build()
        .map_err(|_| {
            "Не удалось подготовить HTTP-подключение. / Could not initialize the HTTP client."
                .into()
        })
}

#[derive(Clone, Copy)]
enum Service {
    Claude,
    Ollama,
}

impl Service {
    fn connection_error(self, error: reqwest::Error) -> String {
        let message = if error.is_timeout() {
            "Модель не ответила вовремя. Попробуйте ещё раз. / The model timed out. Try again."
        } else {
            match self {
                Self::Ollama => {
                    "Не удалось подключиться к Ollama. Проверьте, что локальный сервер запущен. / Could not reach Ollama. Check that the local server is running."
                }
                Self::Claude => {
                    "Не удалось подключиться к Anthropic. Проверьте интернет-соединение. / Could not reach Anthropic. Check your internet connection."
                }
            }
        };
        message.into()
    }

    fn http_error(self, status: StatusCode) -> String {
        match (self, status) {
            (Self::Claude, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) => "Проверьте API-ключ Anthropic и права его рабочего пространства. / Check your Anthropic API key and its workspace permissions.".into(),
            (Self::Claude, StatusCode::NOT_FOUND | StatusCode::BAD_REQUEST) => "Anthropic отклонил запрос. Проверьте ID модели и доступ к ней. / Anthropic rejected the request. Check the model ID and your access.".into(),
            (Self::Ollama, StatusCode::NOT_FOUND | StatusCode::BAD_REQUEST) => "Проверьте, что модель установлена и сервер Ollama поддерживает суффикс :local. / Check that the Ollama model is installed and the server supports the :local selector.".into(),
            (_, StatusCode::TOO_MANY_REQUESTS) => "Лимит запросов исчерпан. Попробуйте позже. / Rate limit reached. Try again later.".into(),
            _ => format!("Ошибка HTTP {status}. / Provider HTTP error {status}."),
        }
    }
}

async fn read_response(mut response: Response, service: Service) -> Result<Vec<u8>, String> {
    let status = response.status();
    if !status.is_success() {
        return Err(service.http_error(status));
    }
    if response
        .content_length()
        .is_some_and(|len| len > RESPONSE_LIMIT as u64)
    {
        return Err(TOO_LARGE.into());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| service.connection_error(e))?
    {
        if chunk.len() > RESPONSE_LIMIT - bytes.len() {
            return Err(TOO_LARGE.into());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

async fn send(request: RequestBuilder, service: Service) -> Result<Vec<u8>, String> {
    let response = request
        .send()
        .await
        .map_err(|e| service.connection_error(e))?;
    read_response(response, service).await
}

fn claude_request(
    client: &Client,
    prompt: &str,
    model: &str,
    api_key: &str,
    output_tokens: u32,
) -> Result<RequestBuilder, String> {
    let mut key = HeaderValue::from_str(api_key.trim()).map_err(|_| {
        "Введите корректный API-ключ Anthropic. / Enter a valid Claude API key.".to_string()
    })?;
    if key.is_empty() {
        return Err("Введите API-ключ Anthropic. / Enter your Claude API key.".into());
    }
    key.set_sensitive(true);
    Ok(client
        .post(CLAUDE_MESSAGES)
        .header("x-api-key", key)
        .header("anthropic-version", "2023-06-01")
        .json(&json!({
            "model": model, "max_tokens": output_tokens,
            "messages": [{"role": "user", "content": prompt}]
        })))
}

#[derive(Deserialize)]
struct ClaudeReply {
    content: Vec<Value>,
    stop_reason: String,
    #[serde(default)]
    usage: Value,
}

// Claude API and Claude Code both report cache reads and writes separately
// from ordinary input. Ignore malformed counters without losing a valid reply.
pub(super) fn claude_usage(usage: &Value) -> Option<TokenUsage> {
    let mut input = usage["input_tokens"].as_u64()?;
    for field in ["cache_creation_input_tokens", "cache_read_input_tokens"] {
        if !usage[field].is_null() {
            input = input.checked_add(usage[field].as_u64()?)?;
        }
    }
    Some(TokenUsage {
        input,
        output: usage["output_tokens"].as_u64()?,
    })
}

fn claude_text(bytes: &[u8], usage: &mut Option<TokenUsage>) -> Result<String, String> {
    let reply: ClaudeReply = serde_json::from_slice(bytes)
        .map_err(|_| "Некорректный ответ Claude. / Invalid response from Claude.".to_string())?;
    *usage = claude_usage(&reply.usage);
    if reply.stop_reason == "refusal" {
        return Err("Claude отклонил запрос. / Claude declined the request.".into());
    }
    if !matches!(reply.stop_reason.as_str(), "end_turn" | "stop_sequence") {
        return Err(INCOMPLETE.into());
    }
    let parts: Vec<&str> = reply
        .content
        .iter()
        .filter(|block| block["type"] == "text")
        .filter_map(|block| block["text"].as_str())
        .collect();
    nonempty(parts.join("\n"))
}

pub(super) async fn claude(
    prompt: &str,
    model: &str,
    api_key: &str,
    output_tokens: u32,
    usage: &mut Option<TokenUsage>,
) -> Result<String, String> {
    let request = claude_request(&client()?, prompt, model, api_key, output_tokens)?;
    claude_text(&send(request, Service::Claude).await?, usage)
}

/// Ollama resolves an explicit source suffix locally and rejects remote model aliases.
/// Use an explicit tag too: older servers cannot mistake the selector for a model tag.
fn local_model(input: &str) -> Result<String, String> {
    let raw = input.trim();
    let name = raw.strip_suffix(":local").unwrap_or(raw);
    let (repository, tag) = name.split_once(':').unwrap_or((name, "latest"));
    fn valid_part(part: &str) -> bool {
        !part.is_empty()
            && part != "."
            && part != ".."
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_'))
    }
    if name.len() > 256 || !repository.split('/').all(valid_part) || !valid_part(tag) {
        return Err("Введите имя локальной модели Ollama, например llama3.2:3b. / Enter a local Ollama model name, such as llama3.2:3b.".into());
    }
    let lower = tag.to_ascii_lowercase();
    if lower == "local" || lower == "cloud" || lower.ends_with("-cloud") {
        return Err("Выберите установленную локальную модель Ollama. / Choose a downloaded local model in Ollama.".into());
    }
    Ok(format!("{repository}:{tag}:local"))
}

fn ollama_request(
    client: &Client,
    prompt: &str,
    model: &str,
    output_tokens: u32,
) -> Result<RequestBuilder, String> {
    let model = local_model(model)?;
    Ok(client.post(OLLAMA_CHAT).json(&json!({
        "model": model, "messages": [{"role": "user", "content": prompt}],
        "stream": false, "options": {"num_predict": output_tokens}
    })))
}

#[derive(Deserialize)]
struct OllamaReply {
    message: OllamaMessage,
    done: bool,
    done_reason: Option<String>,
    #[serde(default)]
    prompt_eval_count: Value,
    #[serde(default)]
    eval_count: Value,
}

#[derive(Deserialize)]
struct OllamaMessage {
    role: String,
    content: String,
}

fn ollama_text(bytes: &[u8], usage: &mut Option<TokenUsage>) -> Result<String, String> {
    let reply: OllamaReply = serde_json::from_slice(bytes)
        .map_err(|_| "Некорректный ответ Ollama. / Invalid response from Ollama.".to_string())?;
    *usage = reply
        .prompt_eval_count
        .as_u64()
        .zip(reply.eval_count.as_u64())
        .map(|(input, output)| TokenUsage { input, output });
    if !reply.done
        || reply.message.role != "assistant"
        || reply
            .done_reason
            .as_deref()
            .is_some_and(|reason| reason != "stop")
    {
        return Err(INCOMPLETE.into());
    }
    nonempty(reply.message.content)
}

fn nonempty(text: String) -> Result<String, String> {
    if text.trim().is_empty() {
        Err("Провайдер вернул пустой текст. / The provider returned an empty draft.".into())
    } else {
        Ok(text)
    }
}

pub(super) async fn ollama(
    prompt: &str,
    model: &str,
    output_tokens: u32,
    usage: &mut Option<TokenUsage>,
) -> Result<String, String> {
    let request = ollama_request(&client()?, prompt, model, output_tokens)?;
    ollama_text(&send(request, Service::Ollama).await?, usage)
}

#[cfg(test)]
mod tests;
