//! Bounded, device-local diagnostics. Never pass browser output or user content here.
mod application;
use crate::browser_profiles::root;
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};
use tauri::AppHandle;

const FILE: &str = "diagnostics.json";
const LIMIT: usize = 100;
const STORAGE: &str = "Не удалось открыть журнал приложения. / Could not open the application log.";

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Level {
    #[default]
    Error,
    Warning,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Entry {
    timestamp: u64,
    // Earlier versions only recorded errors.
    #[serde(default)]
    level: Level,
    stage: String,
    message: String,
    details: String,
}

fn read(dir: &Path) -> io::Result<Vec<Entry>> {
    let file = match fs::File::open(dir.join(FILE)) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e),
    };
    if file.metadata()?.len() > 512 * 1024 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut entries: Vec<Entry> = serde_json::from_reader(io::BufReader::new(file))?;
    entries.truncate(LIMIT);
    Ok(entries)
}

fn update(dir: &Path, entry: Option<Entry>) -> io::Result<()> {
    // A search and an interactive login may finish in different desktop processes.
    let lock = fs::File::options()
        .create(true)
        .write(true)
        .truncate(false)
        .open(dir.join(".diagnostics.lock"))?;
    // Don't hold up a command indefinitely if another instance is suspended.
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(50);
    loop {
        match lock.try_lock() {
            Ok(()) => break,
            Err(fs::TryLockError::WouldBlock) if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(2))
            }
            Err(error) => return Err(error.into()),
        }
    }
    let mut entries = Vec::new();
    if let Some(entry) = entry {
        entries.push(entry);
        match read(dir) {
            Ok(previous) => entries.extend(previous.into_iter().take(LIMIT - 1)),
            Err(e) if e.kind() == io::ErrorKind::InvalidData => (),
            Err(e) => return Err(e),
        }
    }
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer(&mut temp, &entries)?;
    temp.persist(dir.join(FILE))?;
    Ok(())
}

pub(crate) fn record(dir: &Path, stage: &'static str, message: &str, details: String) {
    append(dir, Level::Error, stage, message, details);
}

pub(crate) fn warning(dir: &Path, stage: &'static str, message: &str, details: String) {
    append(dir, Level::Warning, stage, message, details);
}

fn append(dir: &Path, level: Level, stage: &'static str, message: &str, details: String) {
    let entry = Entry {
        level,
        timestamp: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64,
        stage: stage.into(),
        message: message.into(),
        details,
    };
    // A diagnostic write must never replace the error the caller is handling.
    let _ = update(dir, Some(entry));
}

pub(crate) fn background(
    app: &AppHandle,
    stage: &'static str,
    operation: &'static str,
    reason: &str,
) {
    if let Ok(dir) = root(app) {
        application::write(&dir, stage, operation, reason);
    }
}

#[tauri::command]
pub(crate) async fn report_application_error(app: AppHandle, operation: String, reason: String) {
    if let Ok(dir) = root(&app) {
        application::command(&dir, &operation, &reason);
    }
}

#[tauri::command]
pub(crate) async fn diagnostic_logs(app: AppHandle) -> Result<Vec<Entry>, String> {
    read(&root(&app)?).map_err(|_| STORAGE.into())
}

#[tauri::command]
pub(crate) async fn clear_diagnostic_logs(app: AppHandle) -> Result<(), String> {
    update(&root(&app)?, None).map_err(|_| STORAGE.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warnings_preserve_legacy_errors_when_reopening() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join(FILE),
            r#"[{"timestamp":1,"stage":"probe","message":"Old error","details":"sandbox"}]"#,
        )
        .unwrap();
        warning(dir.path(), "probe", "Switched", String::new());
        let logs = read(dir.path()).unwrap();
        assert_eq!(logs.len(), 2);
        assert!(matches!(logs[0].level, Level::Warning));
        assert!(matches!(logs[1].level, Level::Error));
        assert_eq!(logs[1].message, "Old error");
    }

    #[test]
    fn a_busy_log_never_overwrites_existing_entries() {
        let dir = tempfile::tempdir().unwrap();
        record(dir.path(), "app", "First", String::new());
        let lock = fs::File::options()
            .write(true)
            .open(dir.path().join(".diagnostics.lock"))
            .unwrap();
        lock.try_lock().unwrap();
        assert_eq!(
            update(dir.path(), None).unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
        assert_eq!(read(dir.path()).unwrap()[0].message, "First");
    }

    #[test]
    fn recent_errors_survive_reopening_and_can_be_cleared_even_if_corrupt() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        assert!(read(root).unwrap().is_empty());
        for id in 0..=LIMIT {
            record(root, "probe", "Error", id.to_string());
        }
        let logs = read(root).unwrap();
        assert_eq!(logs.len(), LIMIT);
        assert_eq!(logs[0].details, LIMIT.to_string());
        assert_eq!(logs.last().unwrap().details, "1");
        assert!(logs[0].timestamp > 0);
        fs::write(root.join(FILE), b"broken").unwrap();
        assert!(read(root).is_err());
        update(root, None).unwrap();
        assert!(read(root).unwrap().is_empty());
    }
}
