use crate::external_apply::resume_docx;
use std::io::Write;
use tauri::WebviewWindow;
use tauri_plugin_dialog::DialogExt;

#[tauri::command]
pub(crate) async fn prepared_export(
    window: WebviewWindow,
    body: String,
    kind: String,
) -> Result<bool, String> {
    let name = match kind.as_str() {
        "resume" => "resume.docx",
        "letter" => "cover-letter.docx",
        _ => return Err("Неизвестный вид документа. / Unknown document kind.".into()),
    };
    if body.trim().is_empty() {
        return Err("Документ пуст. / The document is empty.".into());
    }
    let bytes = resume_docx(&body)?;
    let Some(path) = window
        .dialog()
        .file()
        .set_parent(&window)
        .add_filter("Word", &["docx"])
        .set_file_name(name)
        .blocking_save_file()
    else {
        return Ok(false);
    };
    let path = path.into_path().map_err(|e| e.to_string())?;
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("docx"))
    {
        return Err("Выберите файл .docx. / Choose a .docx file.".into());
    }
    let mut file = tempfile::NamedTempFile::new_in(path.parent().ok_or("Invalid directory")?)
        .map_err(|e| e.to_string())?;
    file.write_all(&bytes).map_err(|e| e.to_string())?;
    file.persist(path).map_err(|e| e.to_string())?;
    Ok(true)
}
