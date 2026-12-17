use reqwest::Url;
use semver::Version;
use serde::Serialize;
use std::{
    sync::{Arc, RwLock, RwLockReadGuard},
    time::Duration,
};
use tauri::{AppHandle, Manager, State};
use tauri_plugin_updater::{Update, UpdaterExt};
use tokio::sync::{Mutex, OwnedMutexGuard};

const BUSY: &str =
    "Проверка или установка уже выполняется. / An update check or installation is in progress.";
const STALE: &str = "Проверьте обновления и подтвердите предложенную версию. / Check for updates and confirm the offered version.";
const CHANNEL: &str = "Для канала обновлений нужны HTTPS-адрес и открытый ключ. / The update channel requires an HTTPS URL and a public key.";

struct Channel {
    endpoint: Url,
    public_key: String,
}

fn https_url(url: &Url) -> bool {
    url.scheme() == "https"
        && url.host().is_some()
        && url.username().is_empty()
        && url.password().is_none()
}

impl Channel {
    fn load(
        compiled_url: Option<&str>,
        compiled_key: Option<&str>,
        deployment: impl FnOnce() -> (Option<String>, Option<String>),
    ) -> Result<Option<Self>, String> {
        fn setting(value: Option<&str>) -> Option<&str> {
            value.map(str::trim).filter(|value| !value.is_empty())
        }
        let runtime;
        let (url, key) = match (setting(compiled_url), setting(compiled_key)) {
            (None, None) => {
                runtime = deployment();
                (setting(runtime.0.as_deref()), setting(runtime.1.as_deref()))
            }
            compiled => compiled,
        };
        match (url, key) {
            (None, None) => Ok(None),
            (Some(url), Some(key)) => {
                let endpoint = Url::parse(url).map_err(|_| CHANNEL)?;
                if !https_url(&endpoint) {
                    return Err(CHANNEL.into());
                }
                Ok(Some(Self {
                    endpoint,
                    public_key: key.to_owned(),
                }))
            }
            _ => Err(CHANNEL.into()),
        }
    }
}

pub(crate) struct Updates {
    channel: Result<Option<Channel>, String>,
    // The lock spans each check or installation, including the native installer.
    pending: Arc<Mutex<Option<Update>>>,
    // The native installer holds a read guard. An accepted exit wins
    // the race if the installer has not started applying the package yet.
    closing: RwLock<bool>,
}

impl Default for Updates {
    fn default() -> Self {
        Self {
            channel: Channel::load(
                option_env!("CAREERASSIST_UPDATE_URL"),
                option_env!("CAREERASSIST_UPDATE_PUBKEY"),
                || {
                    (
                        std::env::var("CAREERASSIST_UPDATE_URL").ok(),
                        std::env::var("CAREERASSIST_UPDATE_PUBKEY").ok(),
                    )
                },
            ),
            pending: Default::default(),
            closing: Default::default(),
        }
    }
}

impl Updates {
    pub(crate) fn allow_exit(&self, prepare: impl FnOnce() -> bool) -> bool {
        let Ok(mut closing) = self.closing.try_write() else {
            return false;
        };
        *closing = *closing || prepare();
        *closing
    }

    fn protect_install(&self) -> Result<RwLockReadGuard<'_, bool>, String> {
        let closing = self.closing.read().map_err(|_| BUSY)?;
        if *closing {
            return Err("Окно уже закрывается. / The window is already closing.".into());
        }
        Ok(closing)
    }

    fn acquire(&self) -> Result<OwnedMutexGuard<Option<Update>>, String> {
        self.pending
            .clone()
            .try_lock_owned()
            .map_err(|_| BUSY.into())
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Available {
    version: String,
    notes: String,
    notes_ru: String,
}

impl Available {
    fn from_manifest(version: &str, notes: Option<&str>, manifest: &serde_json::Value) -> Self {
        Self {
            version: version.to_owned(),
            notes: notes.unwrap_or_default().to_owned(),
            notes_ru: manifest["notesRu"].as_str().unwrap_or_default().to_owned(),
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Check {
    current_version: String,
    configured: bool,
    update: Option<Available>,
}

fn newer_stable(current: &Version, release: &Version) -> bool {
    release.pre.is_empty() && release.cmp_precedence(current).is_gt()
}

fn problem(error: tauri_plugin_updater::Error) -> String {
    match error {
        tauri_plugin_updater::Error::Reqwest(error) => error.without_url().to_string(),
        error => error.to_string(),
    }
}

#[tauri::command]
pub(crate) async fn check_update(
    app: AppHandle,
    state: State<'_, Updates>,
) -> Result<Check, String> {
    let mut pending = state.acquire()?;
    *pending = None;
    let channel = state.channel.as_ref().map_err(Clone::clone)?;
    let mut result = Check {
        current_version: app.package_info().version.to_string(),
        configured: channel.is_some(),
        update: None,
    };
    if let Some(channel) = channel {
        let updater = app
            .updater_builder()
            .endpoints(vec![channel.endpoint.clone()])
            .map_err(problem)?
            .pubkey(&channel.public_key)
            .version_comparator(|current, remote| newer_stable(&current, &remote.version))
            .timeout(Duration::from_secs(20))
            .configure_client(|client| {
                client
                    .https_only(true)
                    .connect_timeout(Duration::from_secs(8))
            })
            .build()
            .map_err(problem)?;
        if let Some(mut update) = updater.check().await.map_err(problem)? {
            if !https_url(&update.download_url) || update.signature.trim().is_empty() {
                return Err("Манифест должен содержать HTTPS-ссылку на пакет и его подпись. / The manifest requires an HTTPS package URL and signature.".into());
            }
            // The plugin has separate timeouts for the manifest and package.
            update.timeout = Some(Duration::from_secs(300));
            result.update = Some(Available::from_manifest(
                &update.version,
                update.body.as_deref(),
                &update.raw_json,
            ));
            *pending = Some(update);
        }
    }
    Ok(result)
}

fn confirm(offered: Option<&str>, requested: &str) -> Result<(), String> {
    if offered == Some(requested) {
        Ok(())
    } else {
        Err(STALE.into())
    }
}

#[tauri::command]
pub(crate) async fn install_update(
    app: AppHandle,
    state: State<'_, Updates>,
    version: String,
) -> Result<(), String> {
    let pending = state.acquire()?;
    let update = pending.as_ref().ok_or(STALE)?;
    confirm(Some(&update.version), &version)?;
    let bytes = update.download(|_, _| {}, || {}).await.map_err(problem)?;
    tauri::async_runtime::spawn_blocking(move || -> Result<(), String> {
        let state = app.state::<Updates>();
        let _keep_window_open = state.protect_install()?;
        pending
            .as_ref()
            .ok_or(STALE)?
            .install(bytes)
            .map_err(problem)?;
        // Windows hands off to NSIS, which relaunches the app and exits inside install().
        app.restart()
    })
    .await
    .map_err(|err| err.to_string())?
}

#[cfg(test)]
mod tests;
