//! Manual browsing only. Public searches never receive this browser profile.
use crate::{
    Db,
    browser_engine::{self, Action, Provider, Request},
    browser_profiles::{revision, root},
    linkedin, store, with_db,
};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior};
use serde::Serialize;
use tauri::{AppHandle, Manager};
use tokio::sync::Mutex;

const SITE: Provider = Provider::Linkedin;
static SESSION: Mutex<()> = Mutex::const_new(());
const BUSY: &str = "Уже открыто окно LinkedIn. Закройте его и повторите попытку. / Close the existing LinkedIn window and try again.";
const LOGIN: &str = "Войдите в LinkedIn в разделе «Настройки → Площадки». / Sign in to LinkedIn under Settings → Job sites.";
const CHANGED: &str =
    "Коллекция изменилась. Подключите LinkedIn заново. / Collection changed. Reconnect LinkedIn.";

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct State {
    connected: bool,
    needs_login: bool,
}

fn account(conn: &Connection) -> store::Result<Option<(String, bool)>> {
    Ok(conn
        .query_row(
            "SELECT profile,needs_login FROM linkedin_connection WHERE singleton=1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?)
}

fn state(conn: &Connection) -> store::Result<State> {
    let Some((profile, needs_login)) = account(conn)? else {
        return Ok(State::default());
    };
    Ok(State {
        connected: !profile.is_empty(),
        needs_login,
    })
}

fn target(input: &str) -> Result<String, String> {
    if input.trim().is_empty() {
        return Ok("https://www.linkedin.com/jobs/".into());
    }
    // Accept only the same posting IDs and search parameters as the public importer.
    // Reconstruct the URL so no tracking parameters, deep links or redirects survive.
    let url = linkedin::import_url(input, 1)?;
    if let Some(id) = linkedin::job_id(&url) {
        return Ok(format!("https://www.linkedin.com/jobs/view/{id}/"));
    }
    Ok(url.to_string())
}

fn reason(result: &str) -> &'static str {
    match result {
        "login" => LOGIN,
        "busy" => BUSY,
        "challenge" => {
            "LinkedIn запросил проверку или ограничил доступ. Просмотр остановлен. / LinkedIn requires verification or has restricted access. Browsing stopped."
        }
        "dependency" => {
            "Не удалось запустить Chromium. Проверьте установку браузера и системные библиотеки. / Chromium failed to start. Check browser installation and system libraries."
        }
        "cancelled" => {
            "Вход в LinkedIn отменён или время истекло. / LinkedIn sign-in cancelled or timed out."
        }
        "layout" => "Не удалось подтвердить вход в LinkedIn. / Could not verify LinkedIn sign-in.",
        _ => {
            "Не удалось открыть LinkedIn. Проверьте подключение. / Could not open LinkedIn. Check your connection."
        }
    }
}

pub(crate) fn retire(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let _guard = SESSION.lock().await;
        let _ = SITE.cleanup_if_idle(&app);
    });
}

#[tauri::command]
pub(crate) fn linkedin_browser_state(db: Db<'_>) -> Result<State, String> {
    with_db(db, |conn| state(conn))
}

fn activate(conn: &mut Connection, rev: &str, profile: &str) -> store::Result<State> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if revision(&tx)? != rev {
        return Err(CHANGED.into());
    }
    tx.execute(
        "INSERT INTO linkedin_connection(singleton,profile,needs_login) VALUES(1,?1,0)
        ON CONFLICT(singleton) DO UPDATE SET profile=excluded.profile,needs_login=0",
        [profile],
    )?;
    tx.execute(
        "DELETE FROM linkedin_retired_profile WHERE profile=?1",
        [profile],
    )?;
    let result = state(&tx)?;
    tx.commit()?;
    Ok(result)
}

#[tauri::command]
pub(crate) async fn linkedin_browser_connect(app: AppHandle) -> Result<State, String> {
    let _guard = SESSION.try_lock().map_err(|_| BUSY)?;
    let dir = root(&app)?;
    let _lock = SITE.lock(&dir, BUSY)?;
    let rev = with_db(app.state(), |conn| revision(conn))?;
    let (staging, name) = SITE.stage(&app, &dir)?;
    let reply = browser_engine::run::<serde::de::IgnoredAny>(
        &dir,
        Request {
            provider: SITE,
            action: Action::Connect,
            profile: staging.path(),
            url: None,
            read_messages: false,
        },
    )
    .await?;
    if reply.result != "ok" {
        return Err(reason(&reply.result).into());
    }
    let result = with_db(app.state(), |conn| activate(conn, &rev, &name))?;
    let _ = staging.keep();
    let _ = SITE.cleanup(&app);
    Ok(result)
}

#[tauri::command]
pub(crate) async fn linkedin_browser_open(app: AppHandle, input: String) -> Result<State, String> {
    let _guard = SESSION.try_lock().map_err(|_| BUSY)?;
    let url = target(&input)?;
    let dir = root(&app)?;
    let _lock = SITE.lock(&dir, BUSY)?;
    let Some((profile, false)) = with_db(app.state(), |conn| account(conn))? else {
        return Err(LOGIN.into());
    };
    let path = SITE.profile_path(&dir, &profile)?;
    let reply = browser_engine::run::<serde::de::IgnoredAny>(
        &dir,
        Request {
            provider: SITE,
            action: Action::Browse,
            profile: &path,
            url: Some(&url),
            read_messages: false,
        },
    )
    .await?;
    with_db(app.state(), |conn| {
        if account(conn)?.as_ref().map(|(name, _)| name) != Some(&profile) {
            return Err(CHANGED.into());
        }
        if matches!(reply.result.as_str(), "login" | "challenge") {
            conn.execute(
                "UPDATE linkedin_connection SET needs_login=1 WHERE profile=?1",
                [&profile],
            )?;
        }
        if reply.result != "ok" {
            return Err(reason(&reply.result).into());
        }
        state(conn)
    })
}

#[tauri::command]
pub(crate) async fn linkedin_browser_disconnect(app: AppHandle) -> Result<State, String> {
    let _guard = SESSION.try_lock().map_err(|_| BUSY)?;
    let dir = root(&app)?;
    let _lock = SITE.lock(&dir, BUSY)?;
    let Some((profile, _)) = with_db(app.state(), |conn| account(conn))? else {
        return Ok(State::default());
    };
    SITE.remove_profile(&dir, &profile)?;
    with_db(app.state(), |conn| {
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute(
            "DELETE FROM linkedin_connection WHERE profile=?1",
            [&profile],
        )?;
        tx.execute(
            "DELETE FROM linkedin_retired_profile WHERE profile=?1",
            [&profile],
        )?;
        let result = state(&tx)?;
        tx.commit()?;
        Ok(result)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    #[test]
    fn jobs_are_canonical_and_restricted_to_linkedin() {
        assert_eq!(target("").unwrap(), "https://www.linkedin.com/jobs/");
        assert_eq!(
            target("Rust + PHP").unwrap(),
            "https://www.linkedin.com/jobs/search/?keywords=Rust+%2B+PHP"
        );
        assert_eq!(
            target("https://de.linkedin.com/jobs/view/qa-123?trk=x").unwrap(),
            "https://www.linkedin.com/jobs/view/123/"
        );
        assert_eq!(
            target("https://www.linkedin.com/jobs/search/?keywords=QA&location=Berlin&trk=x")
                .unwrap(),
            "https://www.linkedin.com/jobs/search/?keywords=QA&location=Berlin"
        );
        for s in [
            "https://www.linkedin.com.evil.org/jobs/view/1",
            "https://www.linkedin.com/login",
            "https://example.com/jobs/view/1",
            "file:///tmp/a",
            "https://www.linkedin.com/jobs/search/?keywords=qa&redirect=evil",
            "http://www.linkedin.com/jobs/view/1",
            "https://u:p@www.linkedin.com/jobs/view/42",
        ] {
            assert!(target(s).is_err(), "{s}");
        }
    }
    #[test]
    fn stale_sign_in_cannot_replace_the_active_session() {
        let mut db = store::open(Path::new(":memory:")).unwrap();
        let rev = revision(&db).unwrap();
        assert!(!state(&db).unwrap().connected);
        activate(&mut db, &rev, "first").unwrap();
        assert!(activate(&mut db, "obsolete", "second").is_err());
        assert_eq!(account(&db).unwrap().unwrap().0, "first");
        let data = serde_json::to_value(state(&db).unwrap()).unwrap();
        assert_eq!(
            data,
            serde_json::json!({"connected":true,"needsLogin":false})
        );
        db.execute("UPDATE linkedin_connection SET needs_login=1", [])
            .unwrap();
        assert!(state(&db).unwrap().needs_login);
        assert!(!activate(&mut db, &rev, "second").unwrap().needs_login);
        assert_eq!(
            db.query_row("SELECT profile FROM linkedin_retired_profile", [], |r| {
                r.get::<_, String>(0)
            })
            .unwrap(),
            "first"
        );
    }
}
