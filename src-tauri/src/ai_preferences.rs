use crate::ai::Provider;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};
use tauri::{AppHandle, Manager};
use tempfile::NamedTempFile;

#[derive(Debug, Deserialize, PartialEq, Eq, Serialize)]
pub(crate) struct Preferences {
    provider: Provider,
    models: Models,
}

#[derive(Debug, Deserialize, PartialEq, Eq, Serialize)]
struct Models {
    ollama: String,
    claude: String,
    #[serde(default, rename = "claudeCode")]
    claude_code: String,
    #[serde(default)]
    codex: String,
}

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn preferences_path(app: &AppHandle) -> tauri::Result<PathBuf> {
    Ok(app.path().app_local_data_dir()?.join("ai-preferences.json"))
}

fn read(path: &Path) -> Result<Option<Preferences>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(serde_json::from_slice(&bytes)?)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn prepare_write(path: &Path, preferences: &Preferences) -> Result<NamedTempFile> {
    let mut temp = NamedTempFile::new_in(path.parent().ok_or("Invalid AI preferences path")?)?;
    serde_json::to_writer(&mut temp, preferences)?;
    temp.as_file().sync_all()?;
    Ok(temp)
}

fn load(path: &Path, legacy: Option<Preferences>) -> Result<Option<Preferences>> {
    let saved = read(path)?;
    let (None, Some(legacy)) = (&saved, legacy) else {
        return Ok(saved);
    };
    match prepare_write(path, &legacy)?.persist_noclobber(path) {
        Ok(_) => Ok(Some(legacy)),
        Err(error) if error.error.kind() == ErrorKind::AlreadyExists => read(path),
        Err(error) => Err(error.into()),
    }
}

fn save(path: &Path, preferences: &Preferences) -> Result<()> {
    prepare_write(path, preferences)?.persist(path)?;
    Ok(())
}

#[tauri::command]
pub(crate) fn load_ai_preferences(
    app: AppHandle,
    legacy: Option<Preferences>,
) -> std::result::Result<Option<Preferences>, String> {
    let path = preferences_path(&app).map_err(|error| error.to_string())?;
    load(&path, legacy).map_err(|error| error.to_string())
}

#[tauri::command]
pub(crate) fn save_ai_preferences(
    app: AppHandle,
    preferences: Preferences,
) -> std::result::Result<(), String> {
    let path = preferences_path(&app).map_err(|error| error.to_string())?;
    save(&path, &preferences).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_profile_uses_native_preferences_once_legacy_settings_have_been_migrated() {
        let profile = tempfile::tempdir().unwrap();
        let path = profile.path().join("ai-preferences.json");
        assert_eq!(load(&path, None).unwrap(), None);
        assert!(!path.exists());

        let legacy = serde_json::json!({
            "provider": "codex",
            "models": {"claude": "cloud-model", "ollama": "local-model"},
            "apiKey": "fixture-key",
        });
        let migrated = load(&path, Some(serde_json::from_value(legacy).unwrap()))
            .unwrap()
            .unwrap();
        assert_eq!(migrated.provider, Provider::Codex);
        assert_eq!(migrated.models.claude, "cloud-model");
        assert_eq!(migrated.models.ollama, "local-model");
        assert!(migrated.models.codex.is_empty());
        assert!(migrated.models.claude_code.is_empty());
        assert!(!fs::read_to_string(&path).unwrap().contains("fixture-key"));

        let current = Preferences {
            provider: Provider::Ollama,
            models: Models {
                codex: "demo-model".into(),
                ..migrated.models
            },
        };
        save(&path, &current).unwrap();
        let other_origin = serde_json::json!({
            "provider": "claude",
            "models": {"claude": "stale-model", "ollama": ""},
        });
        assert_eq!(
            load(&path, Some(serde_json::from_value(other_origin).unwrap())).unwrap(),
            Some(current)
        );
    }

    #[test]
    fn claude_code_and_api_models_are_independent() {
        let settings = serde_json::json!({
            "provider":"claudeCode",
            "models":{"ollama":"","claude":"api-model","claudeCode":"sonnet","codex":""}
        });
        let prefs: Preferences = serde_json::from_value(settings.clone()).unwrap();
        assert_eq!(prefs.provider, Provider::ClaudeCode);
        assert_eq!(serde_json::to_value(prefs).unwrap(), settings);
    }
}
