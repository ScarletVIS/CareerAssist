//! The browser sends a short-lived ticket to a random loopback port. Only this
//! process holds the PKCE verifier, and only the fixed API can redeem it.
use super::session::{self, Account, Store};
use super::{INVALID_DATA, checked_email, client, endpoint, send, valid_token};
use base64::prelude::{BASE64_URL_SAFE_NO_PAD, Engine};
use reqwest::Url;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{sync::Mutex, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
    sync::watch,
    time::timeout,
};

const LOGIN: &str = "https://homeassistjob.com/login";
pub(crate) const SITE: &str = "https://api.homeassistjob.com/api/v2";
pub(crate) const CANCELLED: &str = "Вход в jobAssist отменён. / Sign-in to jobAssist cancelled.";
const FAILED: &str = "Не удалось войти через сайт jobAssist. Попробуйте ещё раз. / Could not sign in via jobAssist. Please try again.";
pub(crate) const TIMEOUT: &str =
    "Время ожидания истекло. Начните вход заново. / Sign-in timed out. Start again.";

#[derive(Default)]
pub(crate) struct Pending(Mutex<Attempt>);

#[derive(Default)]
struct Attempt {
    latest: u64,
    active: Option<watch::Sender<()>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Session {
    pub(super) email: String,
    #[serde(flatten)]
    pub(super) credentials: Credentials,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Credentials {
    pub(super) access_token: String,
    pub(super) refresh_token: Option<String>,
    pub(super) access_expires_at: Option<i64>,
}

impl Credentials {
    pub(super) fn valid(&self) -> bool {
        valid_token(&self.access_token)
            && match &self.refresh_token {
                None => true, // Compatibility with the original desktop exchange endpoint.
                Some(token) => valid_token(token) && self.access_expires_at.is_some_and(|t| t > 0),
            }
    }

    pub(crate) async fn revoke(&self) -> Result<(), String> {
        let Some(refresh) = &self.refresh_token else {
            return super::logout(SITE, &self.access_token).await;
        };
        let url = endpoint(SITE, "auth/desktop/logout")?;
        match send(
            client()?
                .post(url)
                .json(&serde_json::json!({"refreshToken": refresh})),
        )
        .await
        {
            Err(error) if error != super::AUTH => Err(error),
            _ => Ok(()),
        }
    }
}

pub(super) fn random_value() -> Result<String, String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|_| FAILED)?;
    Ok(BASE64_URL_SAFE_NO_PAD.encode(bytes))
}

fn login_url(destination: &str, port: u16, state: &str, verifier: &str) -> Result<Url, String> {
    let challenge = BASE64_URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let mut url = Url::parse(destination).map_err(|_| FAILED)?;
    url.query_pairs_mut().extend_pairs([
        ("desktop_port", port.to_string().as_str()),
        ("desktop_state", state),
        ("desktop_challenge", &challenge),
    ]);
    Ok(url)
}

fn callback(line: &str, state: &str) -> Option<String> {
    let query = line
        .strip_prefix("GET /careerassist/callback?")?
        .split_once(" HTTP/1.")?
        .0;
    let url = Url::parse(&format!("http://127.0.0.1/?{query}")).ok()?;
    let mut code = None;
    let mut matched = false;
    for (key, value) in url.query_pairs() {
        match key.as_ref() {
            "state" if !matched && value == state => matched = true,
            "code"
                if code.is_none()
                    && (32..=128).contains(&value.len())
                    && value
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')) =>
            {
                code = Some(value.into_owned());
            }
            _ => return None,
        }
    }
    code.filter(|_| matched)
}

async fn wait_for_browser(
    listener: &TcpListener,
    state: &str,
    english: bool,
) -> Result<String, String> {
    loop {
        let (mut stream, _) = listener.accept().await.map_err(|_| FAILED)?;
        let mut line = String::new();
        let mut reader = BufReader::new((&mut stream).take(8192));
        let request = async {
            reader.read_line(&mut line).await.ok()?;
            let code = callback(&line, state)?;
            // Drain the headers before closing the socket so the browser receives the reply.
            loop {
                line.clear();
                if reader.read_line(&mut line).await.ok()? == 0 {
                    return None;
                }
                if line == "\r\n" {
                    return Some(code);
                }
            }
        };
        let Ok(Some(code)) = timeout(Duration::from_secs(2), request).await else {
            continue;
        };
        let message = if english {
            "Return to CareerAssist to check your sign-in. You can close this tab."
        } else {
            "Вернитесь в CareerAssist, чтобы проверить вход. Эту вкладку можно закрыть."
        };
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/plain; charset=utf-8\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n{message}"
        );
        let _ = stream.write_all(response.as_bytes()).await;
        return Ok(code);
    }
}

async fn redeem(site: &str, code: &str, verifier: &str) -> Result<Session, String> {
    let url = endpoint(site, "auth/desktop/exchange")?;
    let bytes = send(
        client()?
            .post(url)
            .json(&serde_json::json!({ "code":code, "verifier":verifier, "remember":true })),
    )
    .await?;
    parse_session(&bytes)
}

pub(super) async fn refresh(site: &str, token: &str) -> Result<Session, String> {
    let url = endpoint(site, "auth/desktop/refresh")?;
    let bytes = send(
        client()?
            .post(url)
            .json(&serde_json::json!({"refreshToken":token})),
    )
    .await?;
    let session = parse_session(&bytes)?;
    if session.credentials.refresh_token.is_none() {
        return Err(INVALID_DATA.into());
    }
    Ok(session)
}

fn parse_session(bytes: &[u8]) -> Result<Session, String> {
    let session: Session = serde_json::from_slice(bytes).map_err(|_| INVALID_DATA)?;
    if !session.credentials.valid()
        || (!session.email.is_empty() && checked_email(&session.email).is_err())
    {
        return Err(INVALID_DATA.into());
    }
    Ok(session)
}

// All destinations and extra parameters are selected in Rust. The webview
// receives neither the browser URL nor the callback ticket or PKCE verifier.
pub(crate) async fn browser_ticket_at(
    english: bool,
    destination: &str,
    extra: &[(&str, &str)],
    launch: impl AsyncFnOnce(&str) -> Result<(), String>,
) -> Result<(String, String), String> {
    let listener = TcpListener::bind("127.0.0.1:0").await.map_err(|_| FAILED)?;
    let state = random_value()?;
    let verifier = random_value()?;
    let mut url = login_url(
        destination,
        listener.local_addr().map_err(|_| FAILED)?.port(),
        &state,
        &verifier,
    )?;
    url.query_pairs_mut().extend_pairs(extra.iter().copied());
    let code = timeout(Duration::from_secs(300), async {
        let callback = wait_for_browser(&listener, &state, english);
        tokio::pin!(callback);
        tokio::select! {
            result = &mut callback => result,
            launched = launch(url.as_str()) => {
                launched?;
                callback.await
            }
        }
    })
    .await
    .map_err(|_| TIMEOUT)??;
    Ok((code, verifier))
}

impl Pending {
    fn begin(&self, attempt: u64) -> Result<watch::Receiver<()>, String> {
        let mut slot = self.0.lock().map_err(|_| FAILED)?;
        if attempt <= slot.latest {
            return Err(CANCELLED.into());
        }
        let (stop, cancelled) = watch::channel(());
        *slot = Attempt {
            latest: attempt,
            active: Some(stop),
        };
        Ok(cancelled)
    }

    fn commit<T>(
        &self,
        attempt: u64,
        save: impl FnOnce() -> Result<T, String>,
    ) -> Result<T, String> {
        let slot = self.0.lock().map_err(|_| FAILED)?;
        if slot.latest != attempt || slot.active.is_none() {
            return Err(CANCELLED.into());
        }
        save()
    }

    fn finish(&self, attempt: u64) {
        if let Ok(mut slot) = self.0.lock()
            && slot.latest <= attempt
        {
            // An IPC cancellation can arrive before its async sign-in starts.
            *slot = Attempt {
                latest: attempt,
                active: None,
            };
        }
    }
}

#[tauri::command]
pub(crate) fn catalog_cancel_login(pending: tauri::State<'_, Pending>, attempt: u64) {
    pending.finish(attempt);
}

#[tauri::command]
pub(crate) async fn catalog_open_login(
    app: tauri::AppHandle,
    pending: tauri::State<'_, Pending>,
    attempt: u64,
    lang: String,
) -> Result<Account, String> {
    let mut cancelled = pending.begin(attempt)?;
    let result = async {
        let collection = session::revision(&app)?;
        let (code, verifier) = tokio::select! {
            biased;
            _ = cancelled.changed() => return Err(CANCELLED.into()),
            result = browser_ticket_at(lang == "en",LOGIN,&[],crate::browser_link::open) => result?,
        };
        let session = redeem(SITE, &code, &verifier).await?;
        let saved = pending.commit(attempt, || {
            Store::open(&app)?.connect(&collection, &session)
        });
        if saved.is_err() {
            let _ = session.credentials.revoke().await;
        }
        saved
    }
    .await;
    pending.finish(attempt);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_legacy_logins_and_requires_complete_renewable_credentials() {
        let legacy = parse_session(br#"{"email":"","accessToken":"legacy"}"#).unwrap();
        assert!(legacy.credentials.refresh_token.is_none());
        let data = br#"{"email":"user@example.test","accessToken":"access","refreshToken":"renew","accessExpiresAt":1234567890}"#;
        let session = parse_session(data).unwrap();
        assert_eq!(session.credentials.refresh_token.as_deref(), Some("renew"));
        assert_eq!(session.credentials.access_expires_at, Some(1234567890));
        assert!(
            parse_session(br#"{"email":"","accessToken":"access","refreshToken":"renew"}"#)
                .is_err()
        );
        assert!(
            parse_session(
                br#"{"email":"","accessToken":"access","refreshToken":"","accessExpiresAt":12}"#
            )
            .is_err()
        );
    }

    #[test]
    fn login_uses_s256_without_exposing_the_verifier() {
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let state = random_value().unwrap();
        assert_eq!(state.len(), 43);
        let url = login_url(LOGIN, 49201, &state, verifier).unwrap();
        assert_eq!(
            url.as_str(),
            format!(
                "https://homeassistjob.com/login?desktop_port=49201&desktop_state={state}&desktop_challenge=E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
            )
        );
    }

    #[test]
    fn callback_is_bound_to_one_request_and_rejects_ambiguous_values() {
        let ticket = "A".repeat(64);
        let request =
            format!("GET /careerassist/callback?state=expected&code={ticket} HTTP/1.1\r\n");
        assert_eq!(callback(&request, "expected"), Some(ticket.clone()));
        assert!(callback(&request, "stale").is_none());
        for bad in [
            request.replace("/careerassist/callback", "/"),
            request.replace("GET ", "POST "),
            request.replace("state=", "state=expected&state="),
            request.replace("code=", &format!("code={ticket}&code=")),
            request.replace(&ticket, "123456"),
            request.replace(&ticket, &"a".repeat(129)),
            request.replace(&ticket, &format!("{ticket}%0A")),
            request.replace("code=", "accessToken="),
        ] {
            assert!(callback(&bad, "expected").is_none());
        }
    }

    #[tokio::test]
    async fn only_cancelling_the_current_attempt_stops_its_listener() {
        let pending = Pending::default();
        pending.finish(1);
        assert_eq!(pending.begin(1).unwrap_err(), CANCELLED);
        let mut cancelled = pending.begin(2).unwrap();
        pending.finish(1);
        assert!(
            pending
                .commit::<()>(1, || panic!("superseded login"))
                .is_err()
        );
        pending.commit(2, || Ok(())).unwrap();
        assert_eq!(pending.begin(1).unwrap_err(), CANCELLED);
        pending.finish(2);
        assert!(
            pending
                .commit::<()>(2, || panic!("cancelled login"))
                .is_err()
        );
        assert!(cancelled.changed().await.is_err());
    }

    #[tokio::test]
    async fn loopback_ignores_unrelated_requests_and_returns_no_ticket_in_the_page() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let ticket = "B".repeat(64);
        let browser = async {
            let client = client().unwrap();
            for state in ["wrong", "valid"] {
                let url =
                    format!("http://{addr}/careerassist/callback?state={state}&code={ticket}");
                let result = client.get(url).send().await;
                if state == "valid" {
                    let response = result.unwrap();
                    assert_eq!(response.headers()["cache-control"], "no-store");
                    let body = response.text().await.unwrap();
                    assert!(body.contains("CareerAssist"));
                    assert!(!body.contains(&ticket));
                }
            }
        };
        let (result, ()) = tokio::join!(
            timeout(
                Duration::from_secs(5),
                wait_for_browser(&listener, "valid", true)
            ),
            browser
        );
        assert_eq!(result.unwrap().unwrap(), ticket);
    }
}
