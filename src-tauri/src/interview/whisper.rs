use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    env, fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};
use tauri::{AppHandle, Manager, WebviewWindow};
use tauri_plugin_dialog::DialogExt;
use tempfile::NamedTempFile;

pub(super) const MODEL_REQUIRED: &str = "Укажите файл многоязычной модели Whisper (.bin) в настройках. / Select a multilingual Whisper model (.bin) in Settings.";
pub(super) const WHISPER_REQUIRED: &str = "Укажите исполняемый файл whisper-cli в настройках или добавьте его в PATH. / Select the whisper-cli executable in Settings or make it available in PATH.";
const PREFERENCES_ERROR: &str = "Не удалось открыть или сохранить настройки Whisper. / Could not read or save Whisper settings.";
const INSTALL_BUSY: &str = "Дождитесь завершения установки Whisper или сохранения настроек. / Wait for Whisper installation or settings to finish.";

#[derive(Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
struct Preferences {
    executable_path: Option<PathBuf>,
    model_path: Option<PathBuf>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Status {
    supported: bool,
    install_supported: bool,
    configured: bool,
    managed_installed: bool,
    #[serde(flatten)]
    paths: Preferences,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum FileKind {
    Executable,
    Model,
}

fn profile(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_local_data_dir()
        .map_err(|_| PREFERENCES_ERROR.into())
}

fn preferences_file(directory: &Path) -> PathBuf {
    directory.join("interview-whisper.json")
}

fn settings_lock(directory: &Path) -> Result<fs::File, String> {
    let lock = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(directory.join(".interview-whisper.lock"))
        .map_err(|_| PREFERENCES_ERROR)?;
    lock.try_lock().map_err(|error| match error {
        fs::TryLockError::WouldBlock => INSTALL_BUSY,
        fs::TryLockError::Error(_) => PREFERENCES_ERROR,
    })?;
    Ok(lock)
}

fn read_json<T: DeserializeOwned>(path: &Path) -> Result<Option<T>, String> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|_| PREFERENCES_ERROR.into()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(_) => Err(PREFERENCES_ERROR.into()),
    }
}

fn load(directory: &Path) -> Result<Preferences, String> {
    if let Some(preferences) = read_json(&preferences_file(directory))? {
        return Ok(preferences);
    }
    Ok(Preferences {
        model_path: read_json(&directory.join("interview-whisper-model.json"))?,
        ..Preferences::default()
    })
}

fn save(directory: &Path, preferences: &Preferences) -> Result<(), String> {
    let temp = NamedTempFile::new_in(directory).map_err(|_| PREFERENCES_ERROR)?;
    serde_json::to_writer(temp.as_file(), preferences).map_err(|_| PREFERENCES_ERROR)?;
    temp.as_file().sync_all().map_err(|_| PREFERENCES_ERROR)?;
    temp.persist(preferences_file(directory))
        .map_err(|_| PREFERENCES_ERROR)?;
    Ok(())
}

fn is_model(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("bin"))
        && fs::metadata(path).is_ok_and(|meta| meta.is_file() && meta.len() > 0)
}

fn is_executable(path: &Path) -> bool {
    let Ok(metadata) = path.metadata() else {
        return false;
    };
    if !metadata.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

fn validate(path: PathBuf, kind: FileKind) -> Result<PathBuf, String> {
    let (valid, message) = match kind {
        FileKind::Executable => (is_executable(&path), WHISPER_REQUIRED),
        FileKind::Model => (is_model(&path), MODEL_REQUIRED),
    };
    if !path.is_absolute() || !valid {
        return Err(message.into());
    }
    Ok(path)
}

pub(super) fn configured_paths(app: &AppHandle) -> Result<(PathBuf, PathBuf), String> {
    let directory = profile(app)?;
    resolved_paths(&directory, load(&directory)?)
}

fn resolved_paths(
    directory: &Path,
    preferences: Preferences,
) -> Result<(PathBuf, PathBuf), String> {
    #[cfg(not(target_os = "linux"))]
    let _ = directory;
    let model = preferences.model_path.ok_or(MODEL_REQUIRED)?;
    let executable = match preferences.executable_path {
        Some(path) => path,
        None => {
            let path = env::var_os("PATH").ok_or(WHISPER_REQUIRED)?;
            env::split_paths(&path)
                .map(|directory| directory.join("whisper-cli"))
                .find(|candidate| is_executable(candidate))
                .and_then(|candidate| candidate.canonicalize().ok())
                .ok_or(WHISPER_REQUIRED)?
        }
    };
    #[cfg(target_os = "linux")]
    if !super::whisper_install::complete(directory, &executable, &model) {
        return Err(super::whisper_install::INSTALL_INCOMPLETE.into());
    }
    Ok((
        validate(executable, FileKind::Executable)?,
        validate(model, FileKind::Model)?,
    ))
}

fn status(directory: &Path, paths: Preferences) -> Status {
    let supported = cfg!(target_os = "linux");
    #[cfg(target_os = "linux")]
    let (install_supported, managed_installed) = {
        let (executable, model) = super::whisper_install::paths(directory);
        (
            super::whisper_install::supported(),
            paths.executable_path.as_ref() == Some(&executable)
                && paths.model_path.as_ref() == Some(&model),
        )
    };
    #[cfg(not(target_os = "linux"))]
    let (install_supported, managed_installed) = {
        let _ = directory;
        (false, false)
    };
    let configured = supported
        && resolved_paths(
            directory,
            Preferences {
                executable_path: paths.executable_path.clone(),
                model_path: paths.model_path.clone(),
            },
        )
        .is_ok();
    Status {
        supported,
        install_supported,
        configured,
        managed_installed: managed_installed && configured,
        paths,
    }
}

pub(super) fn prepare_command(
    app: &AppHandle,
    executable: &Path,
    command: &mut tokio::process::Command,
) {
    #[cfg(target_os = "linux")]
    if profile(app).is_ok_and(|directory| super::whisper_install::paths(&directory).0 == executable)
    {
        super::whisper_install::configure_command(command, executable);
    }
    #[cfg(not(target_os = "linux"))]
    let _ = (app, executable, command);
}

#[tauri::command]
pub(crate) fn interview_whisper_get(app: AppHandle) -> Result<Status, String> {
    let directory = profile(&app)?;
    let paths = if cfg!(target_os = "linux") {
        load(&directory).unwrap_or_default()
    } else {
        Preferences::default()
    };
    Ok(status(&directory, paths))
}

#[tauri::command]
pub(crate) fn interview_whisper_save(
    app: AppHandle,
    executable_path: Option<PathBuf>,
    model_path: Option<PathBuf>,
) -> Result<Status, String> {
    super::recording::linux()?;
    let directory = profile(&app)?;
    let _lock = settings_lock(&directory)?;
    let paths = Preferences {
        executable_path: executable_path
            .map(|path| validate(path, FileKind::Executable))
            .transpose()?,
        model_path: model_path
            .map(|path| validate(path, FileKind::Model))
            .transpose()?,
    };
    save(&directory, &paths)?;
    Ok(status(&directory, paths))
}

#[tauri::command]
pub(crate) async fn interview_whisper_install(app: AppHandle) -> Result<Status, String> {
    #[cfg(target_os = "linux")]
    {
        let directory = profile(&app)?;
        let _lock = settings_lock(&directory)?;
        let (executable, model) = super::whisper_install::install(&directory).await?;
        let paths = Preferences {
            executable_path: Some(executable),
            model_path: Some(model),
        };
        save(&directory, &paths)?;
        Ok(status(&directory, paths))
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = app;
        Err(
            "Установка Whisper доступна на Linux. / Whisper installation is available on Linux."
                .into(),
        )
    }
}

#[tauri::command]
pub(crate) async fn interview_whisper_choose(
    window: WebviewWindow,
    kind: FileKind,
) -> Result<Option<PathBuf>, String> {
    super::recording::linux()?;
    tauri::async_runtime::spawn_blocking(move || {
        let dialog = window.dialog().file().set_parent(&window);
        let dialog = match kind {
            FileKind::Executable => dialog,
            FileKind::Model => dialog.add_filter("Whisper GGML", &["bin"]),
        };
        dialog
            .blocking_pick_file()
            .map(|path| validate(path.into_path().map_err(|_| PREFERENCES_ERROR)?, kind))
            .transpose()
    })
    .await
    .map_err(|_| PREFERENCES_ERROR)?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_legacy_model_and_prefers_saved_settings_even_if_they_are_cleared() {
        let directory = tempfile::tempdir().unwrap();
        let model = directory.path().join("whisper.bin");
        fs::write(
            directory.path().join("interview-whisper-model.json"),
            serde_json::to_vec(&model).unwrap(),
        )
        .unwrap();
        assert_eq!(load(directory.path()).unwrap().model_path, Some(model));
        save(directory.path(), &Preferences::default()).unwrap();
        assert_eq!(load(directory.path()).unwrap(), Preferences::default());
    }
}
