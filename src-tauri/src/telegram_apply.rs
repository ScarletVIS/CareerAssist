//! Dispatch one application from a selected Telegram channel. Recipient selection
//! uses the original posting, never an AI suggestion or a channel administrator list.
pub(crate) mod recipient;
pub(crate) use recipient::annotate_links;

use crate::{
    Db, apply_letter, diagnostics::background, store::telegram_apply as store, telegram_sender,
    with_db,
};
use serde::Serialize;
use tauri::{AppHandle, Manager, State, WebviewWindow};
use tauri_plugin_dialog::DialogExt;
use tokio::sync::Mutex;

#[derive(Default)]
pub(crate) struct Runner(Mutex<()>);

#[derive(Serialize)]
pub(crate) struct Snapshot {
    rule: store::Rule,
    history: Vec<store::Entry>,
    reviews: Vec<crate::apply_review::Review>,
}

#[tauri::command]
pub(crate) fn telegram_apply_state(db: Db<'_>) -> Result<Snapshot, String> {
    with_db(db, |conn| {
        Ok(Snapshot {
            rule: store::load(conn)?,
            history: store::history(conn)?,
            reviews: store::reviews(conn)?,
        })
    })
}

#[tauri::command]
pub(crate) async fn telegram_apply_account(app: AppHandle) -> Result<String, String> {
    telegram_sender::account(&app).await
}

#[tauri::command]
pub(crate) async fn telegram_apply_save(
    app: AppHandle,
    rule: store::Rule,
    dry_run: Option<bool>,
) -> Result<(), String> {
    let revision = with_db(app.state(), |conn| store::revision(conn))?;
    let account_id = if rule.enabled {
        telegram_sender::account(&app).await?
    } else {
        String::new()
    };
    with_db(app.state(), |conn| {
        crate::store::apply_claim::check_mode(conn, dry_run.unwrap_or(false))?;
        store::save(conn, &rule, &account_id, &revision)
    })
}

#[tauri::command]
pub(crate) fn telegram_apply_pause(db: Db<'_>) -> Result<(), String> {
    with_db(db, store::pause)
}

fn caption(message: &str, title: &str, post: &str) -> String {
    let message = message.trim();
    let title: String = title
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(65)
        .collect();
    [message, &title, post]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

pub(crate) fn recipient_for(work: &store::Work) -> Result<String, &'static str> {
    recipient::extract(&work.description, &work.post_url)
}

#[tauri::command]
pub(crate) async fn telegram_apply_tick(
    app: AppHandle,
    runner: State<'_, Runner>,
    options: Option<apply_letter::Options>,
    language: String,
) -> Result<usize, String> {
    let Ok(_running) = runner.0.try_lock() else {
        return Ok(0);
    };
    let Some(work) = with_db(app.state(), store::next)? else {
        return Ok(0);
    };
    let username = match recipient_for(&work) {
        Ok(username) => username,
        Err(message) => {
            with_db(app.state(), |conn| store::skip(conn, &work, message))?;
            return Ok(0);
        }
    };
    if work.resume.trim().is_empty() {
        with_db(app.state(), |conn| {
            store::skip(conn, &work, "Пустое резюме. / Empty résumé.")
        })?;
        return Ok(0);
    }
    let result = apply_letter::generate(
        &app,
        options,
        work.letter_provider,
        &language,
        &work.draft(),
        apply_letter::Target::Telegram,
        || {
            with_db(app.state(), |conn| {
                store::prepare_letter(conn, &work, &username)
            })
        },
    )
    .await;
    let (message, candidate) = match result {
        Ok(generated) => generated,
        Err(apply_letter::Failure::WaitForSettings) => return Ok(0),
        Err(apply_letter::Failure::Skip(reason)) => {
            background(&app, "ai", "telegram_apply_letter", reason);
            with_db(app.state(), |conn| store::skip(conn, &work, reason))?;
            return Ok(0);
        }
    };
    let visible = crate::telegram::details::visible_text(&work.description);
    let title = visible.lines().next().unwrap_or_default();
    let caption = caption(&message, title, &work.post_url);
    if work.require_confirmation {
        with_db(app.state(), |conn| {
            store::stage_review(conn, &work, &username, &caption, &candidate)
        })?;
        return Ok(0);
    }
    if !with_db(app.state(), |conn| {
        if !candidate.is_current(conn, &work.draft())? {
            store::skip(conn, &work, apply_letter::CHANGED)?;
            return Ok(false);
        }
        store::reserve(conn, &work, &username)
    })? {
        return Ok(0);
    }
    deliver(&app, &work, &username, &caption).await
}

#[tauri::command]
pub(crate) async fn telegram_apply_decide(
    app: AppHandle,
    runner: State<'_, Runner>,
    id: String,
    approve: bool,
) -> Result<usize, String> {
    if !approve {
        with_db(app.state(), |conn| store::decline(conn, &id))?;
        return Ok(0);
    }
    let _running = runner.0.lock().await;
    let ready = with_db(app.state(), |conn| store::approve(conn, &id))?;
    deliver(&app, &ready.work, &ready.recipient, &ready.message).await
}

async fn deliver(
    app: &AppHandle,
    work: &store::Work,
    username: &str,
    caption: &str,
) -> Result<usize, String> {
    // The Telegram worker verifies the expected personal account and resolves
    // the exact username again immediately before sending the saved caption.
    let result =
        telegram_sender::send(app, &work.account_id, username, caption, &work.resume).await;
    use telegram_sender::Delivery;
    with_db(app.state(), |conn| store::finish(conn, work, &result))?;
    if let Delivery::Skipped(reason) | Delivery::Pause(reason) | Delivery::Uncertain(reason) =
        &result
    {
        background(app, "telegram", "telegram_apply_send", reason);
        if work.require_confirmation {
            return Err(reason.clone());
        }
    }
    Ok(usize::from(matches!(
        result,
        telegram_sender::Delivery::Sent
    )))
}

#[tauri::command]
pub(crate) async fn telegram_apply_open_post(url: String) -> Result<(), String> {
    let post = crate::telegram::canonical_public_post(&url)
        .ok_or("Проверьте ссылку на пост. / Invalid channel post URL.")?;
    crate::browser_link::open(&post).await
}

#[tauri::command]
pub(crate) async fn telegram_apply_export_login(window: WebviewWindow) -> Result<bool, String> {
    use std::io::Write;
    let Some(path) = window
        .dialog()
        .file()
        .set_parent(&window)
        .add_filter("Python", &["py"])
        .set_file_name("telegram-account.py")
        .blocking_save_file()
    else {
        return Ok(false);
    };
    let path = path.into_path().map_err(|e| e.to_string())?;
    if path.extension().and_then(|ext| ext.to_str()) != Some("py") {
        return Err("Выберите файл .py. / Choose a .py file.".into());
    }
    let mut file = tempfile::NamedTempFile::new_in(path.parent().ok_or("Invalid directory")?)
        .map_err(|e| e.to_string())?;
    file.write_all(telegram_sender::HELPER.as_bytes())
        .map_err(|e| e.to_string())?;
    file.persist(path).map_err(|e| e.to_string())?;
    Ok(true)
}
