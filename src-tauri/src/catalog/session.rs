//! A session belongs to this installation and collection, never to a backup.
//! Only Account crosses IPC. The random session ID protects a subsequent login
//! from delayed logout, authorization errors and sync results.
use super::{
    AUTH, checked_email,
    login::{self, Credentials, SITE},
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Manager};

const STORAGE: &str = "Не удалось открыть или сохранить привязку jobAssist. / Could not access the saved jobAssist account.";

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Account {
    session_id: String,
    email: String,
    last_sync: Option<i64>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Saved {
    collection: String,
    #[serde(flatten)]
    credentials: Credentials,
    #[serde(flatten)]
    account: Account,
}

pub(super) fn revision(app: &AppHandle) -> Result<String, String> {
    crate::with_db(app.state(), |conn| crate::browser_profiles::revision(conn))
}

// Serialize short read/modify/write operations across windows and processes.
// Never hold this lock across a network request.
pub(crate) struct Store {
    path: PathBuf,
    collection: String,
    _lock: fs::File,
}

impl Store {
    pub(crate) fn open(app: &AppHandle) -> Result<Self, String> {
        let root = app.path().app_local_data_dir().map_err(|_| STORAGE)?;
        Self::lock(&root, || revision(app))
    }

    fn lock(
        root: &Path,
        revision: impl FnOnce() -> Result<String, String>,
    ) -> Result<Self, String> {
        let file = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(root.join(".jobassist-session.lock"))
            .map_err(|_| STORAGE)?;
        file.lock().map_err(|_| STORAGE)?;
        Ok(Self {
            path: root.join("jobassist-session.json"),
            collection: revision()?,
            _lock: file,
        })
    }

    fn save(&self, saved: &Saved) -> Result<(), String> {
        let mut temp = tempfile::NamedTempFile::new_in(self.path.parent().ok_or(STORAGE)?)
            .map_err(|_| STORAGE)?;
        serde_json::to_writer(&mut temp, saved).map_err(|_| STORAGE)?;
        temp.as_file().sync_all().map_err(|_| STORAGE)?;
        temp.persist(&self.path).map_err(|_| STORAGE)?;
        Ok(())
    }

    fn load(&self) -> Result<Option<Saved>, String> {
        let bytes = match fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(STORAGE.into()),
        };
        if let Ok(saved) = serde_json::from_slice::<Saved>(&bytes)
            && saved.collection == self.collection
            && saved.credentials.valid()
            && !saved.account.session_id.is_empty()
            && (saved.account.email.is_empty() || checked_email(&saved.account.email).is_ok())
        {
            return Ok(Some(saved));
        }
        fs::remove_file(&self.path).map_err(|_| STORAGE)?;
        Ok(None)
    }

    pub(super) fn connect(
        &self,
        collection: &str,
        session: &login::Session,
    ) -> Result<Account, String> {
        if collection != self.collection {
            return Err(AUTH.into());
        }
        let saved = Saved {
            collection: self.collection.clone(),
            credentials: session.credentials.clone(),
            account: Account {
                session_id: login::random_value()?,
                email: session.email.clone(),
                last_sync: None,
            },
        };
        self.save(&saved)?;
        Ok(saved.account)
    }

    fn matching(&self, id: &str) -> Result<Option<Saved>, String> {
        Ok(self.load()?.filter(|s| s.account.session_id == id))
    }

    pub(crate) fn remove(&self, id: &str) -> Result<Option<Credentials>, String> {
        let Some(saved) = self.matching(id)? else {
            return Ok(None);
        };
        fs::remove_file(&self.path).map_err(|_| STORAGE)?;
        Ok(Some(saved.credentials))
    }

    fn synced(&self, id: &str, time: i64) -> Result<(), String> {
        let mut saved = self.matching(id)?.ok_or(AUTH)?;
        saved.account.last_sync = Some(time);
        self.save(&saved)
    }
}

// Only refresh on demand. Opening Settings and restarting work offline.
// Serialize refreshes in this process, but allow local sign-out during the request.
static REFRESH: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

impl Store {
    fn finish_refresh(
        &self,
        id: &str,
        previous: &str,
        result: Result<login::Session, String>,
    ) -> Result<String, String> {
        let mut current = self.matching(id)?.ok_or(AUTH)?;
        if current.credentials.access_token != previous {
            return Ok(current.credentials.access_token);
        }
        let updated = match result {
            Err(error) if error == AUTH => {
                self.remove(id)?;
                return Err(error);
            }
            other => other?,
        };
        current.credentials = updated.credentials;
        current.account.email = updated.email;
        self.save(&current)?;
        Ok(current.credentials.access_token)
    }
}

pub(crate) async fn token(
    app: &AppHandle,
    id: &str,
    rejected: Option<&str>,
) -> Result<String, String> {
    let _guard = REFRESH.lock().await;
    let saved = Store::open(app)?.matching(id)?.ok_or(AUTH)?;
    let credentials = saved.credentials;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| STORAGE)?
        .as_secs() as i64;
    let renew = match rejected {
        Some(old) => old == credentials.access_token,
        None => {
            credentials.refresh_token.is_some()
                && credentials.access_expires_at.is_some_and(|t| t <= now + 30)
        }
    };
    if !renew {
        return Ok(credentials.access_token);
    }
    let result = match credentials.refresh_token {
        Some(refresh) => login::refresh(SITE, &refresh).await,
        None => Err(AUTH.into()),
    };
    Store::open(app)?.finish_refresh(id, &credentials.access_token, result)
}

pub(crate) async fn read<T, F: Future<Output = Result<T, String>>>(
    app: &AppHandle,
    id: &str,
    fetch: impl Fn(String) -> F,
) -> Result<T, String> {
    let access = token(app, id, None).await?;
    match fetch(access.clone()).await {
        Err(error) if error == AUTH => {
            let fresh = token(app, id, Some(&access)).await?;
            fetch(fresh).await.map_err(|error| {
                if error == AUTH {
                    "Сайт не разрешил доступ к вакансиям. / jobAssist denied access to vacancies."
                        .into()
                } else {
                    error
                }
            })
        }
        other => other,
    }
}

// Backup restore takes the same lock before replacing the collection. Recheck
// after network I/O, then hold it until all local writes have committed.
pub(crate) fn with_current<T>(
    app: &AppHandle,
    id: &str,
    write: impl FnOnce(&mut rusqlite::Connection) -> crate::store::Result<T>,
) -> Result<T, String> {
    let store = Store::open(app)?;
    store.matching(id)?.ok_or(AUTH)?;
    crate::with_db(app.state(), write)
}

#[tauri::command]
pub(crate) fn catalog_state(app: AppHandle) -> Result<Option<Account>, String> {
    Ok(Store::open(&app)?.load()?.map(|saved| saved.account))
}

#[tauri::command]
pub(crate) fn catalog_synced(app: AppHandle, session_id: String) -> Result<i64, String> {
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| STORAGE)?
        .as_millis() as i64;
    Store::open(&app)?.synced(&session_id, time)?;
    Ok(time)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(dir: &Path, collection: &str) -> Store {
        Store::lock(dir, || Ok(collection.into())).unwrap()
    }

    fn session() -> login::Session {
        login::Session {
            email: "user@example.test".into(),
            credentials: Credentials {
                access_token: "secret-fixture".into(),
                refresh_token: Some("refresh-fixture".into()),
                access_expires_at: Some(1234567890),
            },
        }
    }

    #[test]
    fn restart_restores_account_and_sync_but_ipc_never_contains_the_token() {
        let dir = tempfile::tempdir().unwrap();
        let open = || open(dir.path(), "collection");
        assert!(open().load().unwrap().is_none());
        let account = open().connect("collection", &session()).unwrap();
        assert!(account.last_sync.is_none());
        open().synced(&account.session_id, 1234567890000).unwrap();
        let saved = open().load().unwrap().unwrap();
        assert_eq!(saved.credentials.access_token, "secret-fixture");
        assert_eq!(
            serde_json::to_value(&saved.account).unwrap(),
            serde_json::json!({
                "sessionId": account.session_id, "email":"user@example.test", "lastSync":1234567890000_i64,
            })
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                open().path.metadata().unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        assert_eq!(
            open()
                .remove(&account.session_id)
                .unwrap()
                .unwrap()
                .access_token,
            "secret-fixture"
        );
        assert!(open().load().unwrap().is_none());
    }

    #[test]
    fn delayed_logout_and_sync_cannot_affect_another_login() {
        let dir = tempfile::tempdir().unwrap();
        let store = open(dir.path(), "first");
        let old = store.connect("first", &session()).unwrap();
        let new = store.connect("first", &session()).unwrap();
        assert_ne!(old.session_id, new.session_id);
        assert!(store.remove(&old.session_id).unwrap().is_none());
        assert_eq!(store.synced(&old.session_id, 42).unwrap_err(), AUTH);
        assert!(
            store
                .matching(&new.session_id)
                .unwrap()
                .unwrap()
                .account
                .last_sync
                .is_none()
        );
    }

    #[test]
    fn refresh_preserves_sync_and_network_errors_do_not_sign_out() {
        let dir = tempfile::tempdir().unwrap();
        let store = open(dir.path(), "first");
        let id = store.connect("first", &session()).unwrap().session_id;
        store.synced(&id, 1234).unwrap();
        assert!(
            store
                .finish_refresh(&id, "secret-fixture", Err("offline".into()))
                .is_err()
        );
        let mut new = session();
        new.credentials.access_token = "renewed".into();
        assert_eq!(
            store
                .finish_refresh(&id, "secret-fixture", Ok(new))
                .unwrap(),
            "renewed"
        );
        // A delayed rejection from a second process cannot invalidate fresher credentials.
        assert_eq!(
            store
                .finish_refresh(&id, "secret-fixture", Err(AUTH.into()))
                .unwrap(),
            "renewed"
        );
        let current = store.matching(&id).unwrap().unwrap();
        assert_eq!(current.account.last_sync, Some(1234));
        assert_eq!(current.credentials.access_token, "renewed");
        assert_eq!(
            store
                .finish_refresh(&id, "renewed", Err(AUTH.into()))
                .unwrap_err(),
            AUTH
        );
        assert!(store.load().unwrap().is_none());
    }

    #[test]
    fn refresh_cannot_recreate_a_disconnected_session() {
        let dir = tempfile::tempdir().unwrap();
        let store = open(dir.path(), "first");
        let id = store.connect("first", &session()).unwrap().session_id;
        store.remove(&id).unwrap();
        assert_eq!(
            store
                .finish_refresh(&id, "secret-fixture", Ok(session()))
                .unwrap_err(),
            AUTH
        );
        assert!(!store.path.exists());
    }

    #[test]
    fn changing_collection_or_corrupting_storage_requires_fresh_sign_in() {
        let dir = tempfile::tempdir().unwrap();
        open(dir.path(), "old").connect("old", &session()).unwrap();
        let restored = open(dir.path(), "restored");
        assert!(restored.load().unwrap().is_none());
        assert!(!restored.path.exists());
        assert!(restored.connect("old", &session()).is_err());
        fs::write(&restored.path, "{invalid").unwrap();
        assert!(restored.load().unwrap().is_none());
        assert!(!restored.path.exists());
        restored.connect("restored", &session()).unwrap();
    }
}
