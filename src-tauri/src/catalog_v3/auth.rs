//! Browser authorization and proof of possession for the v3 pilot. The signing
//! key, PKCE verifier and issued token are never exposed to the webview.
use super::*;
use crate::catalog::login;
use reqwest::{Method, Url};
use ring::signature::{Ed25519KeyPair, KeyPair};
use std::fmt::Write;
use tokio::sync::watch;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Credentials {
    token: String,
    expires_at: u64,
}

const FAILED: &str = "login_failed";
const CANCELLED: &str = "login_cancelled";

pub(super) fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        write!(out, "{byte:02x}").expect("writing to a String");
    }
    out
}

pub(super) fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|_| "unavailable")?;
    Ok(bytes)
}

pub(super) fn valid_secret(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
}

impl Installation {
    #[cfg(test)]
    pub(super) fn test(collection: String) -> Self {
        Self {
            token: "a".repeat(64),
            expires_at: u64::MAX,
            nonce: [0; 32],
            collection,
            key: Ed25519KeyPair::from_seed_unchecked(&[1; 32]).unwrap(),
            enabled: true,
            automatic: None,
        }
    }
}

impl Pilot {
    pub(super) fn signed(
        &self,
        session: &Installation,
        method: Method,
        route: &str,
        body: Option<&serde_json::Value>,
    ) -> Result<RequestBuilder> {
        if !(route.starts_with("/vacancies") || route == "/installations/current") {
            return Err(INVALID);
        }
        let url = Url::parse(&format!("{}{route}", self.base()?)).map_err(|_| INVALID)?;
        if url.fragment().is_some() || !url.path().starts_with("/api/v3/") {
            return Err(INVALID);
        }
        let mut target = url.path().to_owned();
        if let Some(query) = url.query() {
            target.push('?');
            target.push_str(query);
        }
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| UNAUTHORIZED)?
            .as_secs()
            .to_string();
        let nonce = hex(&random::<16>()?);
        let bytes = body
            .map(serde_json::to_vec)
            .transpose()
            .map_err(|_| INVALID)?
            .unwrap_or_default();
        let digest = hex(&Sha256::digest(&bytes));
        let message = format!(
            "careerassist-v3\n{}\n{ts}\n{nonce}\n{method}\n{target}\n{digest}",
            session.token
        );
        let signature = session.key.sign(message.as_bytes());
        let mut request = client()?
            .request(method, url)
            .bearer_auth(&session.token)
            .header("X-CA-Time", ts)
            .header("X-CA-Nonce", nonce)
            .header("X-CA-Signature", hex(signature.as_ref()));
        if body.is_some() {
            request = request
                .header("Content-Type", "application/json")
                .body(bytes);
        }
        Ok(request)
    }

    async fn authorize(
        &self,
        collection: String,
        english: bool,
        launch: impl AsyncFnOnce(&str) -> std::result::Result<(), String>,
    ) -> Result<(Installation, [u8; 32])> {
        let base = self.base()?;
        let origin = base.strip_suffix("/api/v3").ok_or("unavailable")?;
        let seed = random::<32>()?;
        let key = Ed25519KeyPair::from_seed_unchecked(&seed).map_err(|_| FAILED)?;
        let public = hex(key.public_key().as_ref());
        let (code, verifier) = login::browser_ticket_at(
            english,
            &format!("{origin}/account/connect"),
            &[
                ("desktop_key", &public),
                ("lang", if english { "en" } else { "ru" }),
            ],
            launch,
        )
        .await
        .map_err(|e| {
            if e == login::TIMEOUT {
                "login_timeout"
            } else {
                FAILED
            }
        })?;
        if !valid_secret(&code) {
            return Err(FAILED);
        }
        let request = client()?
            .post(format!("{base}/auth/desktop/exchange"))
            .json(&json!({"code":code,"verifier":verifier}));
        let creds: Credentials = serde_json::from_slice(&send(request, StatusCode::CREATED).await?)
            .map_err(|_| INVALID)?;
        let user = Installation {
            token: creds.token,
            expires_at: creds.expires_at,
            nonce: random()?,
            collection,
            key,
            enabled: false,
            automatic: None,
        };
        if !valid_secret(&user.token) || !user.active() {
            return Err(INVALID);
        }
        Ok((user, seed))
    }

    pub(super) async fn login(
        &self,
        db: &Collection,
        english: bool,
        launch: impl AsyncFnOnce(&str) -> std::result::Result<(), String>,
    ) -> Result<()> {
        self.base()?;
        let collection = revision(db)?;
        let attempt = hex(&random::<16>()?);
        let (stop, mut cancelled) = watch::channel(());
        {
            let mut session = self.session.lock().await;
            if authorized(&mut session, db) {
                return Err("already_connected");
            }
            *self.pending_login.lock().map_err(|_| FAILED)? = Some((attempt.clone(), stop));
        }
        let result = tokio::select! {
            biased;
            _=cancelled.changed()=>return Err(CANCELLED),
            value=self.authorize(collection,english,launch)=>value,
        };
        let mut session = self.session.lock().await;
        {
            let mut pending = self.pending_login.lock().map_err(|_| FAILED)?;
            if pending.as_ref().is_none_or(|(id, _)| id != &attempt) {
                return Err(CANCELLED);
            }
            *pending = None;
        }
        let (user, seed) = result?;
        if user.collection != revision(db)? {
            return Err(UNAUTHORIZED);
        }
        self.remember(db, &user, seed).await;
        if user.collection != revision(db)? {
            let _ = self.forget().await;
            return Err(UNAUTHORIZED);
        }
        *session = Some(user);
        Ok(())
    }

    pub(super) async fn logout(&self) -> Result<()> {
        let (old, removed) = {
            let mut session = self.session.lock().await;
            *self.pending_login.lock().map_err(|_| FAILED)? = None;
            (session.take(), self.forget().await)
        };
        let Some(old) = old else {
            return if removed? {
                Err("logout_unconfirmed")
            } else {
                Ok(())
            };
        };
        let request = self.signed(&old, Method::DELETE, "/installations/current", None)?;
        let response = send(request, StatusCode::NO_CONTENT).await;
        removed?;
        match response {
            Ok(_) | Err(UNAUTHORIZED) => Ok(()),
            Err(_) => Err("logout_unconfirmed"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{ED25519, UnparsedPublicKey};

    #[test]
    fn proof_binds_query_and_exact_wire_bytes_with_a_fresh_nonce() {
        let pilot = Pilot {
            base: Some("http://127.0.0.1:18431/api/v3".into()),
            session: Mutex::new(None),
            pending_login: Default::default(),
            remembered: Default::default(),
        };
        let user = Installation::test("profile".into());
        let public = UnparsedPublicKey::new(&ED25519, user.key.public_key().as_ref());
        let mut nonces = std::collections::HashSet::new();
        for (method, route, body) in [
            (Method::GET, "/vacancies?cursor=a%2Bb&limit=1", None),
            (Method::GET, "/vacancies?cursor=a%2Bb&limit=1", None),
            (
                Method::POST,
                "/vacancies/batch",
                Some(json!({"title":"Финансы"})),
            ),
            (Method::DELETE, "/installations/current", None),
        ] {
            let request = pilot
                .signed(&user, method.clone(), route, body.as_ref())
                .unwrap()
                .build()
                .unwrap();
            let headers = request.headers();
            let ts = headers["X-CA-Time"].to_str().unwrap();
            let nonce = headers["X-CA-Nonce"].to_str().unwrap();
            assert_eq!(nonce.len(), 32);
            assert!(nonces.insert(nonce.to_owned()));
            let signature = headers["X-CA-Signature"].to_str().unwrap();
            let bytes: Vec<_> = (0..signature.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&signature[i..i + 2], 16).unwrap())
                .collect();
            let payload = request
                .body()
                .map(|b| b.as_bytes().unwrap())
                .unwrap_or_default();
            let digest = hex(&Sha256::digest(payload));
            let message = format!(
                "careerassist-v3\n{}\n{ts}\n{nonce}\n{method}\n/api/v3{route}\n{digest}",
                user.token
            );
            public.verify(message.as_bytes(), &bytes).unwrap();
        }
    }
}
