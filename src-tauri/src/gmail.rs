//! Gmail replies use read-only access. Sending applications requires a separate
//! opt-in. Keep the OAuth session out of the webview and collection backups.
mod oauth;
mod replies;
mod send;
pub(crate) use send::{send_application, sender};

use crate::{store, with_db};
use reqwest::{Client, RequestBuilder, StatusCode, Url};
use rusqlite::Connection;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Manager};
use tokio::{sync::Mutex, time::timeout};

const NETWORK: &str = "Не удалось проверить Gmail. Проверьте подключение и доступ к Gmail API. / Could not check Gmail. Check connectivity and Gmail API access.";
const LOGIN: &str =
    "Подключите Gmail повторно и разрешите чтение почты. / Reconnect Gmail and allow read access.";
const STORAGE: &str = "Не удалось открыть настройки Gmail на этом устройстве. / Could not access Gmail settings on this device.";
const STALE: &str =
    "Коллекция изменилась. Подключите Gmail повторно. / Collection changed. Reconnect Gmail.";
const MAIL: &str = "https://gmail.googleapis.com/gmail/v1/users/me";
static SESSION: Mutex<()> = Mutex::const_new(());

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct State {
    connected: bool,
    can_send: bool,
    sign_in_available: bool,
    has_more: bool,
    email: String,
    last_sync: Option<i64>,
    matched: usize,
}

#[derive(Serialize, Deserialize)]
struct Account {
    credentials: oauth::Credentials,
    #[serde(default)]
    can_send: bool,
    refresh_token: String,
    email: String,
    collection: String,
    last_sync: Option<i64>,
    matched: usize,
    scan: Option<Scan>,
}

#[derive(Serialize, Deserialize)]
struct Scan {
    start: i64,
    end: i64,
    next: String,
}

impl State {
    fn disconnected() -> Self {
        Self {
            sign_in_available: oauth::Credentials::configured().is_some(),
            ..Self::default()
        }
    }
}

impl Account {
    fn state(&self) -> State {
        State {
            connected: true,
            can_send: self.can_send,
            sign_in_available: true,
            has_more: self.scan.is_some(),
            email: self.email.clone(),
            last_sync: self.last_sync,
            matched: self.matched,
        }
    }

    fn finish_page(&mut self, next: Option<String>) {
        if let Some(scan) = &mut self.scan {
            if let Some(token) = next {
                scan.next = token;
            } else {
                self.last_sync = Some(scan.end);
                self.scan = None;
            }
        }
    }

    fn save(&self, path: &Path) -> Result<(), String> {
        // NamedTempFile creates owner-only files on Unix. On Windows use
        // the private local application data directory of the current user.
        let mut temp =
            tempfile::NamedTempFile::new_in(path.parent().ok_or(STORAGE)?).map_err(|_| STORAGE)?;
        serde_json::to_writer(&mut temp, self).map_err(|_| STORAGE)?;
        temp.as_file().sync_all().map_err(|_| STORAGE)?;
        temp.persist(path).map_err(|_| STORAGE)?;
        Ok(())
    }
}

fn path(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app
        .path()
        .app_local_data_dir()
        .map_err(|_| STORAGE)?
        .join("gmail-session.json"))
}

fn revision(conn: &Connection) -> store::Result<String> {
    Ok(
        conn.query_row("SELECT revision FROM collection_restore_state", [], |row| {
            row.get(0)
        })?,
    )
}

fn current_revision(app: &AppHandle) -> Result<String, String> {
    with_db(app.state(), |conn| revision(conn))
}

fn remove(path: &Path) -> Result<(), String> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err(STORAGE.into()),
    }
}

fn account(app: &AppHandle) -> Result<Option<Account>, String> {
    let file = path(app)?;
    let data = match fs::read(&file) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(STORAGE.into()),
    };
    let account: Account = serde_json::from_slice(&data).map_err(|_| STORAGE)?;
    if account.collection != current_revision(app)? {
        remove(&file)?;
        return Ok(None);
    }
    Ok(Some(account))
}

async fn fetch<T: DeserializeOwned>(request: RequestBuilder) -> Result<T, String> {
    parse(request.send().await.map_err(|_| NETWORK)?).await
}

async fn parse<T: DeserializeOwned>(mut response: reqwest::Response) -> Result<T, String> {
    if matches!(
        response.status(),
        StatusCode::UNAUTHORIZED | StatusCode::BAD_REQUEST
    ) {
        return Err(LOGIN.into());
    }
    if !response.status().is_success() {
        return Err(NETWORK.into());
    }
    let mut bytes = vec![];
    while let Some(chunk) = response.chunk().await.map_err(|_| NETWORK)? {
        if bytes.len() + chunk.len() > 512 * 1024 {
            return Err(NETWORK.into());
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).map_err(|_| NETWORK.into())
}

#[tauri::command]
pub(crate) fn gmail_state(app: AppHandle) -> Result<State, String> {
    Ok(account(&app)?
        .map(|a| a.state())
        .unwrap_or_else(State::disconnected))
}

#[derive(Deserialize)]
struct Profile {
    #[serde(rename = "emailAddress")]
    email: String,
}

async fn profile(client: &Client, access: &str) -> Result<Profile, String> {
    fetch(client.get(format!("{MAIL}/profile")).bearer_auth(access)).await
}

#[tauri::command]
pub(crate) async fn gmail_connect(app: AppHandle, send: Option<bool>) -> Result<State, String> {
    let _session = SESSION.lock().await;
    let collection = current_revision(&app)?;
    // Old profiles can still reconnect through their original desktop client.
    let credentials = match oauth::Credentials::configured() {
        Some(client) => client,
        None => account(&app)?.ok_or(oauth::UNCONFIGURED)?.credentials,
    };
    let client = oauth::client()?;
    let can_send = send.unwrap_or(false);
    let token = credentials.authorize(&client, can_send).await?;
    token.check_grants(can_send)?;
    let profile = profile(&client, &token.access_token).await?;
    let mut connected = Account {
        credentials,
        can_send,
        refresh_token: token.refresh_token.ok_or(LOGIN)?,
        email: profile.email,
        collection,
        last_sync: None,
        matched: 0,
        scan: None,
    };
    if connected.collection != current_revision(&app)? {
        return Err(STALE.into());
    }
    if let Ok(Some(old)) = account(&app)
        && old.email == connected.email
    {
        connected.last_sync = old.last_sync;
        connected.scan = old.scan;
    }
    connected.save(&path(&app)?)?;
    Ok(connected.state())
}

#[tauri::command]
pub(crate) async fn gmail_disconnect(app: AppHandle) -> Result<State, String> {
    let _session = SESSION.lock().await;
    let previous = account(&app).ok().flatten();
    remove(&path(&app)?)?;
    if let Some(account) = previous
        && let Ok(client) = oauth::client()
    {
        // Forget the local session even if Google is temporarily unreachable.
        let _ = client
            .post("https://oauth2.googleapis.com/revoke")
            .form(&[("token", account.refresh_token)])
            .send()
            .await;
    }
    Ok(State::disconnected())
}

#[derive(Deserialize)]
struct Page {
    #[serde(default)]
    messages: Vec<MessageId>,
    #[serde(rename = "nextPageToken")]
    next: Option<String>,
}

#[derive(Deserialize)]
struct MessageId {
    id: String,
}

async fn read_page(
    client: &Client,
    access: &str,
    scan: &Scan,
) -> Result<(Vec<replies::Message>, Option<String>), String> {
    // Page through a fixed time window. This lets the next pass resume on busy
    // inboxes, without re-reading old mail after a reply was cleared manually.
    let query = format!(
        "after:{} before:{} -from:me -in:chats",
        scan.start - 1,
        scan.end
    );
    let mut list = Url::parse(&format!("{MAIL}/messages")).map_err(|_| NETWORK)?;
    list.query_pairs_mut()
        .extend_pairs([("q", query.as_str()), ("maxResults", "50")]);
    if !scan.next.is_empty() {
        list.query_pairs_mut().append_pair("pageToken", &scan.next);
    }
    let page: Page = fetch(client.get(list).bearer_auth(access)).await?;
    let mut messages = Vec::new();
    for message in page.messages {
        if !message.id.bytes().all(|b| b.is_ascii_alphanumeric()) || message.id.is_empty() {
            return Err(NETWORK.into());
        }
        let mut url =
            Url::parse(&format!("{MAIL}/messages/{}", message.id)).map_err(|_| NETWORK)?;
        url.query_pairs_mut().extend_pairs([
            ("format", "metadata"),
            ("fields", "internalDate,labelIds,payload(headers)"),
            ("metadataHeaders", "From"),
            ("metadataHeaders", "Subject"),
            ("metadataHeaders", "Auto-Submitted"),
            ("metadataHeaders", "List-Unsubscribe"),
        ]);
        let response = client
            .get(url)
            .bearer_auth(access)
            .send()
            .await
            .map_err(|_| NETWORK)?;
        if response.status() == StatusCode::NOT_FOUND {
            // The message was deleted between listing and reading headers.
            continue;
        }
        let item: replies::Message = parse(response).await?;
        if item.in_window(scan.start, scan.end) {
            messages.push(item);
        }
    }
    Ok((messages, page.next))
}

#[tauri::command]
pub(crate) async fn gmail_sync(app: AppHandle) -> Result<State, String> {
    let Ok(_session) = SESSION.try_lock() else {
        return Ok(State {
            matched: 0,
            ..gmail_state(app)?
        });
    };
    let Some(mut account) = account(&app)? else {
        return Ok(State::disconnected());
    };
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| NETWORK)?
        .as_secs() as i64;
    if account.scan.is_none() && account.last_sync.is_some_and(|time| now <= time) {
        return Ok(State {
            matched: 0,
            ..account.state()
        });
    }
    let scan = account.scan.get_or_insert_with(|| Scan {
        start: account.last_sync.unwrap_or(now - 30 * 86400),
        end: now,
        next: String::new(),
    });
    let client = oauth::client()?;
    let token = account
        .credentials
        .refresh(&client, &account.refresh_token)
        .await?;
    let (messages, next) = timeout(
        Duration::from_secs(90),
        read_page(&client, &token.access_token, scan),
    )
    .await
    .map_err(|_| NETWORK)??;
    account.matched = with_db(app.state(), |conn| {
        replies::record(conn, &account.collection, &messages)
    })?;
    account.finish_page(next);
    if let Some(refresh_token) = token.refresh_token {
        account.refresh_token = refresh_token;
    }
    account.save(&path(&app)?)?;
    Ok(account.state())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restart_resumes_fixed_window_without_exposing_the_session() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("session.json");
        let mut account: Account = serde_json::from_value(serde_json::json!({
            "credentials":{"client_id":"example.apps.googleusercontent.com","client_secret":"test-secret"},
            "refresh_token":"test-token","email":"sample@example.org","collection":"example",
            "matched":2,"last_sync":40, "scan":{"start":40,"end":200,"next":""}
        })).unwrap();
        account.finish_page(Some("page2".into()));
        account.save(&file).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o077, 0);
        }
        let mut restored: Account = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        assert_eq!(restored.scan.as_ref().unwrap().next, "page2");
        let public = serde_json::to_value(restored.state()).unwrap();
        assert_eq!(
            public,
            serde_json::json!({"connected":true,"canSend":false,"signInAvailable":true,"email":"sample@example.org","lastSync":40,"matched":2,"hasMore":true})
        );
        restored.can_send = true;
        restored.save(&file).unwrap();
        let enabled: Account = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        assert!(enabled.state().can_send);
        restored.finish_page(None);
        assert_eq!(restored.state().last_sync, Some(200));
        assert!(!restored.state().has_more);
        let message: replies::Message = serde_json::from_value(serde_json::json!({
            "internalDate":"200000","labelIds":["INBOX"],"payload":{"headers":[]}
        }))
        .unwrap();
        assert!(!message.in_window(40, 200));
        assert!(message.in_window(200, 201));
    }
}
