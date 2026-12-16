use crate::{Db, store::backup, with_db};
use serde::Serialize;
use std::{fs, io::Write, path::Path, sync::Mutex};
use tauri::{State, WebviewWindow};
use tauri_plugin_dialog::DialogExt;

#[derive(Default)]
pub(crate) struct Pending(Mutex<Selection>);
#[derive(Default)]
struct Selection {
    sequence: u64,
    json: Option<String>,
}
#[derive(Serialize)]
pub(crate) struct Preview {
    token: String,
    #[serde(flatten)]
    summary: backup::Summary,
}

impl Selection {
    fn select(&mut self, json: String) -> String {
        self.sequence += 1;
        self.json = Some(json);
        self.sequence.to_string()
    }
    fn selected(&self, token: &str) -> Result<&str, String> {
        if token == self.sequence.to_string()
            && let Some(json) = &self.json
        {
            return Ok(json);
        }
        Err("Выберите файл повторно / Choose the file again".into())
    }
}

fn write_json(path: &Path, json: &str) -> crate::store::Result<()> {
    if !path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("json"))
    {
        return Err("Файл должен иметь расширение .json / Use a .json file".into());
    }
    let mut temp =
        tempfile::NamedTempFile::new_in(path.parent().ok_or("Invalid output directory")?)?;
    temp.write_all(json.as_bytes())?;
    temp.as_file().sync_all()?;
    temp.persist(path)?;
    Ok(())
}

#[tauri::command]
pub(crate) async fn export_backup(window: WebviewWindow, db: Db<'_>) -> Result<bool, String> {
    let Some(path) = window
        .dialog()
        .file()
        .set_parent(&window)
        .add_filter("JSON", &["json"])
        .set_file_name("careerassist-backup.json")
        .blocking_save_file()
    else {
        return Ok(false);
    };
    let path = path.into_path().map_err(|e| e.to_string())?;
    let json = with_db(db, backup::export)?;
    write_json(&path, &json).map_err(|e| e.to_string())?;
    Ok(true)
}

#[tauri::command]
pub(crate) async fn choose_backup(
    window: WebviewWindow,
    pending: State<'_, Pending>,
) -> Result<Option<Preview>, String> {
    let Some(path) = window
        .dialog()
        .file()
        .set_parent(&window)
        .add_filter("JSON", &["json"])
        .blocking_pick_file()
    else {
        return Ok(None);
    };
    let path = path.into_path().map_err(|e| e.to_string())?;
    let json = fs::read_to_string(path).map_err(|e| e.to_string())?;
    let summary = backup::inspect(&json).map_err(|e| e.to_string())?;
    let token = pending.0.lock().map_err(|e| e.to_string())?.select(json);
    Ok(Some(Preview { token, summary }))
}

#[tauri::command]
pub(crate) fn restore_backup(
    token: String,
    app: tauri::AppHandle,
    db: Db<'_>,
    pending: State<'_, Pending>,
) -> Result<backup::Summary, String> {
    let mut selection = pending.0.lock().map_err(|e| e.to_string())?;
    let _catalog = crate::catalog::session::Store::open(&app)?;
    let summary = with_db(db, |conn| {
        backup::restore(conn, selection.selected(&token)?)
    })?;
    crate::hh_browser::retire(app.clone());
    crate::linkedin_browser::retire(app);
    selection.json = None;
    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preview_is_bound_to_the_selected_bytes() {
        let mut selection = Selection::default();
        let old = selection.select("old".into());
        let current = selection.select("current".into());
        assert!(selection.selected(&old).is_err());
        assert_eq!(selection.selected(&current).unwrap(), "current");
    }
    #[test]
    fn export_uses_json_and_preserves_other_files() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("careerassist.sqlite3");
        fs::write(&db, "keep").unwrap();
        assert!(write_json(&db, "replace").is_err());
        assert_eq!(fs::read_to_string(db).unwrap(), "keep");
        let file = dir.path().join("backup.json");
        write_json(&file, "first").unwrap();
        write_json(&file, "second").unwrap();
        assert_eq!(fs::read_to_string(file).unwrap(), "second");
    }
}
