//! Explicit vacancy sharing on the CareerAssist HTTPS service or a local test API.
//! Neither v2 credentials nor collection IDs are part of the wire protocol.
mod auth;
pub(crate) mod background;
pub(crate) mod card;
mod sources;
mod storage;
use card::Card;
pub(crate) fn public_link(raw: &str) -> Option<(&'static str, String)> {
    sources::public_link(raw)
}
#[cfg(test)]
mod tests;

use crate::{Db, catalog, catalog_publish, store};
use base64::prelude::{BASE64_URL_SAFE_NO_PAD, Engine};
use reqwest::{Method, RequestBuilder, StatusCode};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::State;
use tokio::sync::Mutex;

type Collection = std::sync::Mutex<Connection>;
type Result<T> = std::result::Result<T, &'static str>;
const INVALID: &str = "invalid_response";
const UNAUTHORIZED: &str = "unauthorized";
const BLOCKED: &str = "source_not_allowed";

type PendingLogin = std::sync::Mutex<Option<(String, tokio::sync::watch::Sender<()>)>>;

pub(crate) struct Pilot {
    pending_login: PendingLogin,
    remembered: Mutex<Option<storage::Slot>>,
    base: Option<String>,
    // Serialize writes and revocation. Never hold a SQLite guard across HTTP.
    session: Mutex<Option<Installation>>,
}

struct Installation {
    token: String,
    expires_at: u64,
    nonce: [u8; 32],
    collection: String,
    key: ring::signature::Ed25519KeyPair,
    enabled: bool,
    automatic: Option<background::Progress>,
}

impl Installation {
    fn active(&self) -> bool {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .is_ok_and(|now| now.as_secs() < self.expires_at)
    }

    // Stable for retries of this exact snapshot, unrelated across installations.
    fn request_id(&self, card: &Card) -> Result<String> {
        let mut hash = Sha256::new_with_prefix(self.nonce);
        hash.update(serde_json::to_vec(card).map_err(|_| INVALID)?);
        Ok(BASE64_URL_SAFE_NO_PAD.encode(hash.finalize()))
    }
}

#[derive(Serialize)]
pub(crate) struct Status {
    available: bool,
    connected: bool,
    remembered: bool,
    automatic: bool,
    enabled: bool,
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct Entry {
    id: i64,
    #[serde(flatten)]
    card: Card,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Link {
    id: i64,
    source: String,
    url: String,
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
pub(crate) enum Listing {
    Full(Box<Entry>),
    Legacy(Link),
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Page {
    data: Vec<Listing>,
    next_cursor: Option<String>,
}

#[derive(Deserialize)]
struct Batch {
    results: Vec<Receipt>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Receipt {
    #[serde(skip_serializing)]
    request_id: String,
    status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<i64>,
}

const PRODUCTION_API: &str = "https://homeassistjob.com/api/v3";

fn configured_base(runtime: Option<&std::ffi::OsStr>, packaged: Option<&str>) -> Option<String> {
    // Only a missing runtime variable permits the packaged default. An empty,
    // malformed or non-UTF8 override must never silently select production.
    match runtime {
        Some(value) => base_url(value.to_str()?),
        None => base_url(packaged?).filter(|url| url == PRODUCTION_API),
    }
}

fn base_url(input: &str) -> Option<String> {
    let raw = input.strip_suffix('/').unwrap_or(input);
    if raw == PRODUCTION_API {
        return Some(raw.to_owned());
    }
    local_base(input)
}

fn local_base(input: &str) -> Option<String> {
    let raw = input.strip_suffix('/').unwrap_or(input);
    let port = raw
        .strip_prefix("http://127.0.0.1:")?
        .strip_suffix("/api/v3")?;
    let number = port.parse::<u16>().ok()?;
    (number != 0 && number.to_string() == port).then(|| raw.to_string())
}

fn client() -> Result<reqwest::Client> {
    catalog::client().map_err(|_| "connection")
}

async fn send(request: RequestBuilder, expected: StatusCode) -> Result<Vec<u8>> {
    let response = request.send().await.map_err(|_| "connection")?;
    match response.status() {
        status if status == expected => {
            catalog::response_bytes(response).await.map_err(|_| INVALID)
        }
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => Err(UNAUTHORIZED),
        StatusCode::GONE => Err("cursor_expired"),
        StatusCode::TOO_MANY_REQUESTS => Err("rate_limited"),
        status if status.is_server_error() => Err("connection"),
        _ => Err(INVALID),
    }
}

fn valid_id(id: i64) -> bool {
    (1..=catalog::MAX_ID).contains(&id)
}

fn cursor_ok(cursor: &str) -> bool {
    !cursor.is_empty() && cursor.len() <= 128 && cursor.bytes().all(|b| b.is_ascii_graphic())
}

fn read_page(body: &[u8], cursor: Option<&str>) -> Result<Page> {
    let mut raw: serde_json::Value = serde_json::from_slice(body).map_err(|_| INVALID)?;
    raw.get_mut("data")
        .and_then(serde_json::Value::as_array_mut)
        .ok_or(INVALID)?
        .retain(|v| v["source"] != "demo");
    let page: Page = serde_json::from_value(raw).map_err(|_| INVALID)?;
    if page.data.len() > 20
        || page
            .next_cursor
            .as_deref()
            .is_some_and(|next| !cursor_ok(next) || Some(next) == cursor)
    {
        return Err(INVALID);
    }
    for row in &page.data {
        let valid = match row {
            Listing::Full(entry) => valid_id(entry.id) && entry.card.valid(),
            Listing::Legacy(link) => {
                valid_id(link.id)
                    && public_link(&link.url)
                        .is_some_and(|(source, url)| link.source == source && link.url == url)
            }
        };
        if !valid {
            return Err(INVALID);
        }
    }
    Ok(page)
}

fn contact(text: &str) -> bool {
    let lower = text.to_lowercase();
    if [
        "@",
        "mailto:",
        "tel:",
        "t.me/",
        "telegram.me/",
        "telegram.dog/",
        "tg://",
        "wa.me/",
        "whatsapp.com/",
        "viber://",
        "signal.me/",
        "discord.gg/",
    ]
    .iter()
    .any(|marker| lower.contains(marker))
    {
        return true;
    }
    // Permit salary ranges, including thousands separated by spaces, but
    // keep blocking international, parenthesized and grouped phone numbers.
    fn amount(raw: &str) -> bool {
        let groups: Vec<_> = raw.split_whitespace().collect();
        match groups.as_slice() {
            [number] => {
                (4..=7).contains(&number.len()) && number.bytes().all(|b| b.is_ascii_digit())
            }
            [head, tail] => {
                head.len() <= 3
                    && tail.len() == 3
                    && head.bytes().chain(tail.bytes()).all(|b| b.is_ascii_digit())
            }
            _ => false,
        }
    }
    text.split(|c: char| !c.is_ascii_digit() && !" +()-‑–—.  ".contains(c))
        .any(|run| {
            let digits = run.bytes().filter(u8::is_ascii_digit).count();
            if digits < 7 {
                return false;
            }
            let run = run.trim().trim_matches('.');
            if run
                .split_once(['-', '–', '—', '‑'])
                .is_some_and(|(a, b)| amount(a) && amount(b))
            {
                return false;
            }
            digits >= 9 || run.contains(['+', '(']) || digits == 7 && run.contains('-')
        })
}

fn contains_contacts(card: &Card) -> bool {
    [
        &card.title,
        &card.company,
        &card.description,
        &card.details.location,
    ]
    .into_iter()
    .chain(&card.skills)
    .any(|value| contact(value))
        || matches!(&card.details.remote_scope, Some(card::RemoteScope::Restricted{cities,locations,..})
        if cities.iter().chain(locations).any(|value|contact(value)))
}

fn preview(tx: &rusqlite::Transaction<'_>, id: i64) -> Result<Card> {
    if !valid_id(id) || catalog_publish::local_only(tx, id).map_err(|_| BLOCKED)? {
        return Err(BLOCKED);
    }
    let card = store::catalog::v3::snapshot(tx, id).map_err(|_| BLOCKED)?;
    if contains_contacts(&card) {
        return Err("private_content");
    }
    if !card.valid() {
        return Err("invalid_card");
    }
    Ok(card)
}

impl Receipt {
    fn valid(&self, request_id: &str) -> bool {
        self.request_id == request_id
            && match self.status.as_str() {
                "created" | "existing" | "updated" => self.id.is_some_and(valid_id),
                "rejected" | "review" => self.id.is_none(),
                _ => false,
            }
    }
}

fn receipt(bytes: &[u8], request_id: &str) -> Result<Receipt> {
    let batch: Batch = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
    let [result]: [Receipt; 1] = batch.results.try_into().map_err(|_| INVALID)?;
    result.valid(request_id).then_some(result).ok_or(INVALID)
}

fn revision(db: &Collection) -> Result<String> {
    let conn = db.lock().map_err(|_| UNAUTHORIZED)?;
    crate::browser_profiles::revision(&conn).map_err(|_| UNAUTHORIZED)
}

// A successful backup restore replaces the revision even when the restored
// vacancy has the same local id and URL. Never inherit the old user's consent.
fn authorized(session: &mut Option<Installation>, db: &Collection) -> bool {
    if session
        .as_ref()
        .is_some_and(|s| s.active() && revision(db).is_ok_and(|r| r == s.collection))
    {
        return true;
    }
    *session = None;
    false
}

impl Pilot {
    pub(crate) fn from_env() -> Self {
        Self::new(configured_base(
            std::env::var_os("CAREERASSIST_CATALOG_V3_URL").as_deref(),
            option_env!("CAREERASSIST_CATALOG_V3_URL"),
        ))
    }

    fn new(base: Option<String>) -> Self {
        Self {
            base,
            pending_login: Default::default(),
            remembered: Default::default(),
            session: Mutex::new(None),
        }
    }

    fn base(&self) -> Result<&str> {
        self.base.as_deref().ok_or("unavailable")
    }

    // Commands hold the per-pilot lock until a response has been checked.
    // No SQLite guard crosses an await, and a logout cannot cross an import.
    async fn request(
        &self,
        db: &Collection,
        session: &mut Option<Installation>,
        method: Method,
        route: &str,
        body: Option<&serde_json::Value>,
    ) -> Result<Vec<u8>> {
        if !authorized(session, db) {
            return Err(UNAUTHORIZED);
        }
        let request = self.signed(session.as_ref().ok_or(UNAUTHORIZED)?, method, route, body)?;
        let response = send(request, StatusCode::OK).await;
        if matches!(response, Err(UNAUTHORIZED)) || !authorized(session, db) {
            *session = None;
            let _ = self.forget().await;
            return Err(UNAUTHORIZED);
        }
        response
    }

    async fn list(&self, db: &Collection, cursor: Option<&str>) -> Result<Page> {
        let mut url = reqwest::Url::parse(&format!("{}/vacancies?linksOnly=true", self.base()?))
            .map_err(|_| INVALID)?;
        if let Some(value) = cursor {
            if !cursor_ok(value) {
                return Err(INVALID);
            }
            url.query_pairs_mut().append_pair("cursor", value);
        }
        let route = format!("/vacancies?{}", url.query().ok_or(INVALID)?);
        let mut session = self.session.lock().await;
        let body = self
            .request(db, &mut session, Method::GET, &route, None)
            .await?;
        read_page(&body, cursor)
    }

    async fn import(&self, db: &Collection, entry: Entry) -> Result<store::catalog::Imported> {
        if !valid_id(entry.id) || !entry.card.valid() {
            return Err(INVALID);
        }
        let origin = self.base()?.strip_suffix("/api/v3").ok_or("unavailable")?;
        let collection = revision(db)?;
        let mut session = self.session.lock().await;
        let route = format!("/vacancies/{}", entry.id);
        let bytes = self
            .request(db, &mut session, Method::GET, &route, None)
            .await?;
        let remote: Entry = serde_json::from_slice(&bytes).map_err(|_| "stale_preview")?;
        if remote != entry {
            return Err("stale_preview");
        }
        let mut conn = db.lock().map_err(|_| "import_failed")?;
        store::catalog::v3::import(&mut conn, origin, entry.id, entry.card, &collection)
            .map_err(|_| "import_failed")
    }

    async fn enable(&self, db: &Collection, consent: bool) -> Result<()> {
        if !consent {
            return Err("consent_required");
        }
        let mut session = self.session.lock().await;
        if !authorized(&mut session, db) {
            return Err(UNAUTHORIZED);
        }
        session.as_mut().ok_or(UNAUTHORIZED)?.enabled = true;
        Ok(())
    }

    async fn disable(&self) -> Result<()> {
        if let Some(user) = self.session.lock().await.as_mut() {
            user.enabled = false;
            user.automatic = None;
        }
        Ok(())
    }

    async fn share(
        &self,
        db: &Collection,
        id: i64,
        expected: &Card,
        confirmed: bool,
    ) -> Result<Receipt> {
        if !confirmed {
            return Err("consent_required");
        }
        let mut session = self.session.lock().await;
        let Some(current) = session.as_ref() else {
            return Err(UNAUTHORIZED);
        };
        if !current.enabled {
            return Err("consent_required");
        }
        let card = {
            let mut conn = db.lock().map_err(|_| UNAUTHORIZED)?;
            let tx = conn.transaction().map_err(|_| UNAUTHORIZED)?;
            if !current.active()
                || !crate::browser_profiles::revision(&tx).is_ok_and(|r| r == current.collection)
            {
                *session = None;
                return Err(UNAUTHORIZED);
            }
            preview(&tx, id)?
        };
        if expected != &card {
            return Err("stale_preview");
        }
        let request_id = current.request_id(&card)?;
        let payload = json!({"items":[{"requestId":request_id,"vacancy":card}]});
        let body = self
            .request(
                db,
                &mut session,
                Method::POST,
                "/vacancies/batch",
                Some(&payload),
            )
            .await?;
        let result = receipt(&body, &request_id)?;
        if let Some(remote) = result.id
            && let Some(progress) = session.as_mut().and_then(|s| s.automatic.as_mut())
        {
            progress.record(id, remote);
        }
        Ok(result)
    }
}

#[tauri::command]
pub(crate) async fn catalog_v3_status(pilot: State<'_, Pilot>, db: Db<'_>) -> Result<Status> {
    pilot.status(&db).await
}

#[tauri::command]
pub(crate) async fn catalog_v3_login(
    pilot: State<'_, Pilot>,
    db: Db<'_>,
    lang: String,
) -> Result<()> {
    pilot
        .login(&db, lang == "en", crate::browser_link::open)
        .await
}

#[tauri::command]
pub(crate) async fn catalog_v3_logout(pilot: State<'_, Pilot>) -> Result<()> {
    pilot.logout().await
}

#[tauri::command]
pub(crate) async fn catalog_v3_automatic(
    pilot: State<'_, Pilot>,
    db: Db<'_>,
    enabled: bool,
    consent: bool,
) -> Result<()> {
    pilot.automatic(&db, enabled, consent).await
}

#[tauri::command]
pub(crate) async fn catalog_v3_sync(
    pilot: State<'_, Pilot>,
    db: Db<'_>,
) -> Result<background::Stats> {
    pilot.sync(&db).await
}

#[tauri::command]
pub(crate) async fn catalog_v3_list(
    db: Db<'_>,
    pilot: State<'_, Pilot>,
    cursor: Option<String>,
) -> Result<Page> {
    pilot.list(&db, cursor.as_deref()).await
}

#[tauri::command]
pub(crate) async fn catalog_v3_preview(
    pilot: State<'_, Pilot>,
    db: Db<'_>,
    vacancy_id: i64,
) -> Result<Card> {
    pilot.base()?;
    let mut session = pilot.session.lock().await;
    if !authorized(&mut session, &db) {
        return Err(UNAUTHORIZED);
    }
    let mut conn = db.lock().map_err(|_| BLOCKED)?;
    let tx = conn.transaction().map_err(|_| BLOCKED)?;
    preview(&tx, vacancy_id)
}

#[tauri::command]
pub(crate) async fn catalog_v3_enable(
    pilot: State<'_, Pilot>,
    db: Db<'_>,
    consent: bool,
) -> Result<()> {
    pilot.enable(&db, consent).await
}

#[tauri::command]
pub(crate) async fn catalog_v3_disable(pilot: State<'_, Pilot>) -> Result<()> {
    pilot.disable().await
}

#[tauri::command]
pub(crate) async fn catalog_v3_share(
    pilot: State<'_, Pilot>,
    db: Db<'_>,
    vacancy_id: i64,
    card: Card,
    confirmed: bool,
) -> Result<Receipt> {
    pilot.share(&db, vacancy_id, &card, confirmed).await
}

#[tauri::command]
pub(crate) async fn catalog_v3_import(
    pilot: State<'_, Pilot>,
    db: Db<'_>,
    entry: Entry,
) -> Result<store::catalog::Imported> {
    pilot.import(&db, entry).await
}
