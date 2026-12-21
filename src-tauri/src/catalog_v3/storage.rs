//! A profile has a non-secret, random pointer to a keyring entry per API.
//! Removing that pointer prevents a locked keyring from undoing an offline
//! logout. Neither the pointer nor the credentials are in SQLite or backups.
use super::*;
use ring::signature::Ed25519KeyPair;
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::PathBuf,
};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Saved {
    token: String,
    expires_at: u64,
    collection: String,
    seed: [u8; 32],
}

#[derive(Clone)]
pub(super) struct Slot {
    path: PathBuf,
    id: [u8; 16],
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Current {
    expires_at: u64,
    login: String,
}

fn marker(db: &Collection, base: &str) -> Option<PathBuf> {
    let conn = db.lock().ok()?;
    let path = conn.path().filter(|s| !s.is_empty())?;
    Some(PathBuf::from(path).with_extension(format!("v3-{}", auth::hex(&Sha256::digest(base)))))
}

impl Slot {
    fn account(&self) -> String {
        let mut hash = Sha256::new_with_prefix(self.path.as_os_str().as_encoded_bytes());
        hash.update(self.id);
        auth::hex(&hash.finalize())
    }

    fn current(path: PathBuf) -> Option<Self> {
        let mut file = File::open(&path).ok()?;
        file.lock_shared().ok()?;
        let mut id = [0; 16];
        file.read_exact(&mut id).ok()?;
        Some(Self { path, id })
    }

    fn write(&self) -> std::io::Result<()> {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(&self.path)?;
        file.lock()?;
        file.set_len(0)?;
        file.write_all(&self.id)?;
        file.sync_all()
    }

    // Don't erase a subsequent sign-in by a second process.
    fn clear(&self) -> std::io::Result<()> {
        let mut file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&self.path)?;
        file.lock()?;
        let mut id = [0; 16];
        if file.read_exact(&mut id).is_ok() && id == self.id {
            file.set_len(0)?;
            file.sync_all()?;
        }
        Ok(())
    }
}

#[cfg(not(test))]
mod vault {
    use keyring::{Entry, Error};
    const SERVICE: &str = "app.careerassist.desktop.catalog.v3";

    pub fn load(id: &str) -> Result<Option<Vec<u8>>, Error> {
        match Entry::new(SERVICE, id)?.get_secret() {
            Ok(bytes) => Ok(Some(bytes)),
            Err(Error::NoEntry) => Ok(None),
            Err(e) => Err(e),
        }
    }
    pub fn store(id: &str, bytes: &[u8]) -> bool {
        Entry::new(SERVICE, id)
            .and_then(|entry| entry.set_secret(bytes))
            .is_ok()
    }
    pub fn delete(id: &str) -> bool {
        matches!(
            Entry::new(SERVICE, id).and_then(|entry| entry.delete_credential()),
            Ok(()) | Err(Error::NoEntry)
        )
    }
}

// Unit and live tests must never touch the developer's OS keyring.
#[cfg(test)]
mod vault {
    use std::{
        collections::HashMap,
        sync::{LazyLock, Mutex},
    };
    static DATA: LazyLock<Mutex<HashMap<String, Vec<u8>>>> = LazyLock::new(Default::default);

    pub fn load(id: &str) -> Result<Option<Vec<u8>>, keyring::Error> {
        DATA.lock()
            .map(|data| data.get(id).cloned())
            .map_err(|_| keyring::Error::BadStoreFormat("test vault unavailable".into()))
    }
    pub fn store(id: &str, bytes: &[u8]) -> bool {
        DATA.lock().unwrap().insert(id.to_string(), bytes.to_vec());
        true
    }
    pub fn delete(id: &str) -> bool {
        DATA.lock().unwrap().remove(id);
        true
    }
}

impl Saved {
    fn restore(self, db: &Collection) -> Option<Installation> {
        if self.collection != revision(db).ok()? || !auth::valid_secret(&self.token) {
            return None;
        }
        let user = Installation {
            token: self.token,
            expires_at: self.expires_at,
            key: Ed25519KeyPair::from_seed_unchecked(&self.seed).ok()?,
            nonce: auth::random().ok()?,
            collection: self.collection,
            enabled: false,
            automatic: None,
        };
        user.active().then_some(user)
    }
}

impl Pilot {
    // The caller always holds the session mutex. Never wait on the keyring
    // (which may prompt the OS user) with an open SQLite guard.
    pub(super) async fn remember(&self, db: &Collection, user: &Installation, seed: [u8; 32]) {
        let Some(path) = self.base.as_deref().and_then(|base| marker(db, base)) else {
            return;
        };
        let Ok(id) = auth::random() else { return };
        let saved = Saved {
            token: user.token.clone(),
            expires_at: user.expires_at,
            collection: user.collection.clone(),
            seed,
        };
        let slot = tokio::task::spawn_blocking(move || {
            if let Some(old) = Slot::current(path.clone()) {
                old.clear().ok()?;
                vault::delete(&old.account());
            }
            let slot = Slot { path, id };
            let account = slot.account();
            if !vault::store(&account, &serde_json::to_vec(&saved).ok()?) {
                return None;
            }
            if slot.write().is_err() {
                vault::delete(&account);
                return None;
            }
            Some(slot)
        })
        .await
        .ok()
        .flatten();
        *self.remembered.lock().await = slot;
    }

    pub(super) async fn forget(&self) -> Result<bool> {
        let Some(slot) = self.remembered.lock().await.take() else {
            return Ok(false);
        };
        let removed = tokio::task::spawn_blocking(move || {
            let pointer = slot.clear();
            vault::delete(&slot.account()) && pointer.is_ok()
        })
        .await
        .map_err(|_| "storage")?;
        removed.then_some(true).ok_or("storage")
    }

    async fn reconnect(&self, db: &Collection) -> Option<Installation> {
        *self.remembered.lock().await = None;
        let path = marker(db, self.base().ok()?)?;
        let slot = tokio::task::spawn_blocking(|| Slot::current(path))
            .await
            .ok()??;
        let account = slot.account();
        *self.remembered.lock().await = Some(slot.clone());
        // A locked keyring or transient network failure may be retried later.
        let bytes = tokio::task::spawn_blocking(move || vault::load(&account))
            .await
            .ok()?
            .ok()?;
        let Some(user) = bytes
            .and_then(|bytes| serde_json::from_slice::<Saved>(&bytes).ok())
            .and_then(|saved| saved.restore(db))
        else {
            let _ = self.forget().await;
            return None;
        };
        let request = self
            .signed(&user, Method::GET, "/installations/current", None)
            .ok()?;
        let response = send(request, StatusCode::OK).await;
        if matches!(response, Err(UNAUTHORIZED)) || revision(db).ok()? != user.collection {
            let _ = self.forget().await;
            return None;
        }
        let current: Current = serde_json::from_slice(&response.ok()?).ok()?;
        if current.expires_at != user.expires_at || current.login.is_empty() || !user.active() {
            let _ = self.forget().await;
            return None;
        }
        // Check the marker again. A logout on another window may have raced HTTP.
        let active = tokio::task::spawn_blocking(|| Slot::current(slot.path))
            .await
            .ok()??;
        (active.id == slot.id).then_some(user)
    }

    pub(super) async fn status(&self, db: &Collection) -> Result<Status> {
        let mut session = self.session.lock().await;
        if !authorized(&mut session, db)
            && self
                .pending_login
                .lock()
                .map_err(|_| "login_failed")?
                .is_none()
        {
            *session = self.reconnect(db).await;
        }
        Ok(Status {
            available: self.base.is_some(),
            connected: authorized(&mut session, db),
            remembered: self.remembered.lock().await.is_some(),
            enabled: session.as_ref().is_some_and(|s| s.enabled),
            automatic: session.as_ref().is_some_and(|s| s.automatic.is_some()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };

    fn pilot(base: &str) -> Pilot {
        Pilot {
            base: Some(base.to_string()),
            session: Default::default(),
            pending_login: Default::default(),
            remembered: Default::default(),
        }
    }

    #[tokio::test]
    async fn restart_retries_transient_errors_but_never_restores_consent_or_revoked_keys() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/api/v3", listener.local_addr().unwrap());
        let dir = tempfile::tempdir().unwrap();
        let db = Collection::new(store::open(&dir.path().join("profile.sqlite3")).unwrap());
        let user = Installation::test(revision(&db).unwrap());
        pilot(&base).remember(&db, &user, [1; 32]).await;
        let path = marker(&db, &base).unwrap();
        assert_eq!(fs::metadata(&path).unwrap().len(), 16);
        let slot = Slot::current(path.clone()).unwrap();
        let handler = tokio::spawn(async move {
            for code in [503, 200, 401] {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut request = vec![];
                while !request.ends_with(b"\r\n\r\n") {
                    request.push(socket.read_u8().await.unwrap());
                }
                let request = String::from_utf8(request).unwrap().to_ascii_lowercase();
                assert!(request.starts_with("get /api/v3/installations/current "));
                assert!(request.contains("x-ca-signature: "));
                let body = json!({"expiresAt": u64::MAX, "login":"Example"}).to_string();
                let response = format!(
                    "HTTP/1.1 {code} Test\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                socket.write_all(response.as_bytes()).await.unwrap();
            }
        });
        let app = pilot(&base);
        let offline = app.status(&db).await.unwrap();
        assert!(offline.remembered && !offline.connected);
        let online = app.status(&db).await.unwrap();
        assert!(online.remembered && online.connected);
        assert!(!online.enabled && !online.automatic);
        let revoked = pilot(&base).status(&db).await.unwrap();
        assert!(!revoked.remembered && !revoked.connected);
        assert!(Slot::current(path).is_none());
        assert!(vault::load(&slot.account()).unwrap().is_none());
        handler.await.unwrap();
    }

    #[tokio::test]
    async fn profile_origin_revision_and_expiration_limit_restore() {
        let dir = tempfile::tempdir().unwrap();
        let db = Collection::new(store::open(&dir.path().join("profile.sqlite3")).unwrap());
        let base = "http://127.0.0.1:18000/api/v3";
        let path = marker(&db, base).unwrap();
        let mut user = Installation::test(revision(&db).unwrap());
        let app = pilot(base);
        app.remember(&db, &user, [1; 32]).await;
        let other = pilot("http://127.0.0.1:18001/api/v3")
            .status(&db)
            .await
            .unwrap();
        assert!(!other.connected && !other.remembered);
        let slot = Slot::current(path.clone()).unwrap();
        let copied = Slot {
            path: dir.path().join("copied"),
            id: slot.id,
        };
        assert_ne!(slot.account(), copied.account());
        db.lock()
            .unwrap()
            .execute(
                "UPDATE collection_restore_state SET revision='restored'",
                [],
            )
            .unwrap();
        let restored = pilot(base).status(&db).await.unwrap();
        assert!(!restored.connected && !restored.remembered);
        assert!(vault::load(&slot.account()).unwrap().is_none());
        user.collection = revision(&db).unwrap();
        user.expires_at = 1;
        app.remember(&db, &user, [1; 32]).await;
        let expired = pilot(base).status(&db).await.unwrap();
        assert!(!expired.connected && !expired.remembered);
        assert!(Slot::current(path).is_none());
    }

    #[tokio::test]
    async fn stale_logout_cannot_erase_a_newer_login() {
        let dir = tempfile::tempdir().unwrap();
        let db = Collection::new(store::open(&dir.path().join("profile.sqlite3")).unwrap());
        let base = "http://127.0.0.1:18000/api/v3";
        let user = Installation::test(revision(&db).unwrap());
        let older = pilot(base);
        let newer = pilot(base);
        older.remember(&db, &user, [1; 32]).await;
        newer.remember(&db, &user, [2; 32]).await;
        let path = marker(&db, base).unwrap();
        let slot = Slot::current(path.clone()).unwrap();
        assert_eq!(older.logout().await, Err("logout_unconfirmed"));
        assert!(vault::load(&slot.account()).unwrap().is_some());
        assert_eq!(Slot::current(path.clone()).unwrap().id, slot.id);
        assert_eq!(newer.logout().await, Err("logout_unconfirmed"));
        assert!(Slot::current(path).is_none());
        assert!(vault::load(&slot.account()).unwrap().is_none());
    }
}
