use super::{NETWORK, fetch};
use base64::prelude::{BASE64_URL_SAFE_NO_PAD, Engine};
use reqwest::{Client, Url};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::time::Duration;
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
    time::timeout,
};

const READ: &str = "https://www.googleapis.com/auth/gmail.readonly";
const SEND: &str = "https://www.googleapis.com/auth/gmail.send";
pub(super) const SEND_PERMISSION: &str =
    "Подключите Gmail и разрешите отправку писем. / Connect Gmail and allow sending mail.";
const TOKEN: &str = "https://oauth2.googleapis.com/token";
pub(super) const UNCONFIGURED: &str =
    "В этой сборке вход через Google не настроен. / Google sign-in is unavailable in this build.";
const AUTH: &str =
    "Не удалось войти через Google. Повторите попытку. / Google sign-in failed. Please try again.";
const CANCELLED: &str = "Вход через Google отменён. / Google sign-in cancelled.";

#[derive(Serialize, Deserialize)]
pub(super) struct Credentials {
    client_id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    client_secret: String,
}

#[derive(Deserialize)]
pub(super) struct Token {
    pub access_token: String,
    pub refresh_token: Option<String>,
    scope: Option<String>,
}

impl Token {
    pub(super) fn check_grants(&self, send: bool) -> Result<(), String> {
        let scopes = self.scope.as_deref().unwrap_or_default();
        if !scopes.split_ascii_whitespace().any(|scope| scope == READ) {
            return Err(super::LOGIN.into());
        }
        if send && !scopes.split_ascii_whitespace().any(|scope| scope == SEND) {
            return Err(SEND_PERMISSION.into());
        }
        Ok(())
    }

    pub(super) fn check_send_refresh(&self) -> Result<(), String> {
        // Refresh responses may omit the scope when grants have not changed.
        if self.scope.is_some() {
            self.check_grants(true)?;
        }
        Ok(())
    }
}

impl Credentials {
    fn from_settings(id: &str, secret: &str) -> Option<Self> {
        let id = id.trim();
        let prefix = id.strip_suffix(".apps.googleusercontent.com")?;
        if prefix.is_empty()
            || !prefix
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return None;
        }
        Some(Self {
            client_id: id.to_owned(),
            client_secret: secret.trim().to_owned(),
        })
    }

    // A packaged client takes precedence as a pair. Never combine an
    // installed client ID with a secret belonging to another deployment.
    pub(super) fn configured() -> Option<Self> {
        let id = option_env!("CAREERASSIST_GOOGLE_CLIENT_ID").unwrap_or_default();
        if !id.trim().is_empty() {
            return Self::from_settings(
                id,
                option_env!("CAREERASSIST_GOOGLE_CLIENT_SECRET").unwrap_or_default(),
            );
        }
        Self::from_settings(
            &std::env::var("CAREERASSIST_GOOGLE_CLIENT_ID").ok()?,
            &std::env::var("CAREERASSIST_GOOGLE_CLIENT_SECRET").unwrap_or_default(),
        )
    }
}

fn random_value() -> Result<String, String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|_| AUTH)?;
    Ok(BASE64_URL_SAFE_NO_PAD.encode(bytes))
}

fn callback(request: &str, expected: &str) -> Option<Result<String, String>> {
    let path = request.strip_prefix("GET /?")?.split_once(' ')?.0;
    let url = Url::parse(&format!("http://127.0.0.1/?{path}")).ok()?;
    let parameter = |key| {
        url.query_pairs()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.into_owned())
    };
    if parameter("state").as_deref() != Some(expected) {
        return None;
    }
    if let Some(error) = parameter("error") {
        return Some(Err(if error == "access_denied" {
            CANCELLED
        } else {
            AUTH
        }
        .into()));
    }
    Some(
        parameter("code")
            .filter(|code| !code.is_empty())
            .ok_or_else(|| AUTH.into()),
    )
}

async fn wait_for_browser(listener: &TcpListener, state: &str) -> Result<String, String> {
    loop {
        let (mut stream, _) = listener.accept().await.map_err(|_| AUTH)?;
        let mut line = String::new();
        let mut reader = BufReader::new((&mut stream).take(8192));
        let Ok(Ok(_)) = timeout(Duration::from_secs(3), reader.read_line(&mut line)).await else {
            continue;
        };
        let Some(code) = callback(&line, state) else {
            continue;
        };
        let response = b"HTTP/1.1 200 OK\r\nContent-Type: text/plain; charset=utf-8\r\nCache-Control: no-store\r\nConnection: close\r\n\r\nReturn to CareerAssist to check Gmail sign-in.";
        let _ = stream.write_all(response).await;
        return code;
    }
}

impl Credentials {
    async fn token(&self, client: &Client, fields: &[(&str, &str)]) -> Result<Token, String> {
        let mut form = vec![("client_id", self.client_id.as_str())];
        if !self.client_secret.is_empty() {
            form.push(("client_secret", self.client_secret.as_str()));
        }
        form.extend_from_slice(fields);
        fetch(client.post(TOKEN).form(&form)).await
    }

    pub(super) async fn authorize(&self, client: &Client, send: bool) -> Result<Token, String> {
        let listener = TcpListener::bind("127.0.0.1:0").await.map_err(|_| AUTH)?;
        let redirect = format!("http://{}/", listener.local_addr().map_err(|_| AUTH)?);
        let verifier = random_value()?;
        let challenge = BASE64_URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        let state = random_value()?;
        let mut url =
            Url::parse("https://accounts.google.com/o/oauth2/v2/auth").map_err(|_| AUTH)?;
        let scope = if send {
            format!("{READ} {SEND}")
        } else {
            READ.to_owned()
        };
        url.query_pairs_mut().extend_pairs([
            ("client_id", self.client_id.as_str()),
            ("redirect_uri", &redirect),
            ("scope", &scope),
            ("response_type", "code"),
            ("state", &state),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256"),
            ("access_type", "offline"),
            ("prompt", "consent"),
        ]);
        let code = timeout(Duration::from_secs(180), async {
            // Some desktop launchers stay alive until the browser exits.
            let callback = wait_for_browser(&listener, &state);
            tokio::pin!(callback);
            tokio::select! {
                result = &mut callback => result,
                launched = crate::browser_link::open(url.as_str()) => {
                    launched?;
                    callback.await
                }
            }
        })
        .await
        .map_err(|_| AUTH)??;
        self.token(
            client,
            &[
                ("code", &code),
                ("code_verifier", &verifier),
                ("grant_type", "authorization_code"),
                ("redirect_uri", &redirect),
            ],
        )
        .await
    }

    pub(super) async fn refresh(
        &self,
        client: &Client,
        refresh_token: &str,
    ) -> Result<Token, String> {
        self.token(
            client,
            &[
                ("refresh_token", refresh_token),
                ("grant_type", "refresh_token"),
            ],
        )
        .await
    }
}

pub(super) fn client() -> Result<Client, String> {
    Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .https_only(true)
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|_| NETWORK.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn send_requires_explicit_grant_and_read_access() {
        let mut token = Token {
            access_token: "test".into(),
            refresh_token: None,
            scope: None,
        };
        assert!(token.check_grants(true).is_err());
        assert!(token.check_send_refresh().is_ok());
        token.scope = Some(READ.into());
        assert!(token.check_grants(false).is_ok());
        assert!(token.check_send_refresh().is_err());
        token.scope = Some(format!("{READ} {SEND}.other"));
        assert!(token.check_grants(true).is_err());
        token.scope = Some(SEND.into());
        assert!(token.check_grants(true).is_err());
        token.scope = Some(format!("{SEND} {READ}"));
        assert!(token.check_grants(true).is_ok());
    }

    #[test]
    fn accepts_desktop_client_settings_only() {
        for id in [
            "",
            ".apps.googleusercontent.com",
            "x.invalid",
            "a&b.apps.googleusercontent.com",
        ] {
            assert!(Credentials::from_settings(id, "unused").is_none());
        }
        let id = "123-app.apps.googleusercontent.com";
        let public = Credentials::from_settings(id, "").unwrap();
        assert_eq!(
            serde_json::to_value(&public).unwrap(),
            serde_json::json!({"client_id": id})
        );
        let legacy = Credentials::from_settings(id, " desktop-value ").unwrap();
        assert_eq!(legacy.client_secret, "desktop-value");
    }

    #[test]
    fn accepts_only_expected_redirect_and_state() {
        assert_eq!(
            callback("GET /?code=123%2F4&state=abc HTTP/1.1", "abc")
                .unwrap()
                .unwrap(),
            "123/4"
        );
        assert!(callback("GET /?code=123&state=abc HTTP/1.1", "abcd").is_none());
        assert_eq!(
            callback("GET /?error=access_denied&state=abc HTTP/1.1", "abc")
                .unwrap()
                .unwrap_err(),
            CANCELLED
        );
        assert!(callback("GET /?error=access_denied&state=abc HTTP/1.1", "other").is_none());
        assert!(callback("GET /favicon.ico HTTP/1.1", "abc").is_none());
    }
}
