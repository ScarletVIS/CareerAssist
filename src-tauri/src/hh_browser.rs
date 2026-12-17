//! The browser profile is private to this device. SQLite stores a random directory
//! name and an observation cache, never login credentials or a copy of cookies.
use crate::{
    Db,
    browser_engine::{self, Action, Provider, Request},
    browser_link,
    browser_profiles::{revision, root},
    store::{self, browser_sync},
    with_db,
};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::Serialize;
#[cfg(test)]
use std::path::Path;
use tauri::{AppHandle, Manager};
use tokio::sync::Mutex;

static SESSION: Mutex<()> = Mutex::const_new(());
const BUSY: &str =
    "Уже выполняется операция с браузером. / A browser operation is already running.";
const LOGIN: &str = "Войдите в hh.ru повторно. / Sign in to hh.ru again.";

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct State {
    connected: bool,
    needs_login: bool,
    automatic: bool,
    read_messages: bool,
    last_sync: Option<i64>,
    partial: bool,
    changed: usize,
    items: Vec<browser_sync::Entry>,
}

struct Account {
    profile: String,
    automatic: bool,
    read_messages: bool,
    needs_login: bool,
    last_sync: i64,
    partial: bool,
}

impl Account {
    fn due(&self, now: i64) -> bool {
        self.automatic && !self.needs_login && now.saturating_sub(self.last_sync) >= 600
    }
}

fn account(conn: &Connection) -> store::Result<Option<Account>> {
    Ok(conn
        .query_row(
            "SELECT profile,automatic,read_messages,needs_login,last_sync,partial
         FROM hh_connection WHERE singleton=1",
            [],
            |row| {
                Ok(Account {
                    profile: row.get(0)?,
                    automatic: row.get(1)?,
                    read_messages: row.get(2)?,
                    needs_login: row.get(3)?,
                    last_sync: row.get(4)?,
                    partial: row.get(5)?,
                })
            },
        )
        .optional()?)
}

fn state(conn: &Connection, changed: usize) -> store::Result<State> {
    read_state(conn, changed, false)
}

fn read_state(conn: &Connection, changed: usize, summary_only: bool) -> store::Result<State> {
    let Some(acc) = account(conn)? else {
        return Ok(State::default());
    };
    Ok(State {
        connected: true,
        needs_login: acc.needs_login,
        automatic: acc.automatic,
        read_messages: acc.read_messages,
        last_sync: Some(acc.last_sync),
        partial: acc.partial,
        changed,
        items: if summary_only {
            Vec::new()
        } else {
            browser_sync::list(conn)?
        },
    })
}

fn current_profile(conn: &Connection) -> store::Result<Option<String>> {
    Ok(account(conn)?.map(|a| a.profile))
}

pub(crate) fn retire(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let _guard = SESSION.lock().await;
        let _ = Provider::Hh.cleanup_if_idle(&app);
    });
}

#[tauri::command]
pub(crate) async fn browser_install(app: AppHandle) -> Result<(), String> {
    let _guard = SESSION.try_lock().map_err(|_| BUSY)?;
    browser_engine::install(&root(&app)?).await
}

#[tauri::command]
pub(crate) fn browser_state(db: Db<'_>, summary_only: Option<bool>) -> Result<State, String> {
    with_db(db, |conn| {
        read_state(conn, 0, summary_only.unwrap_or(false))
    })
}

fn reason(result: &str) -> &'static str {
    match result {
        "login" => LOGIN,
        "busy" => BUSY,
        "captcha" => {
            "hh.ru запрашивает CAPTCHA. Операция остановлена. Повторите вход и пройдите проверку вручную. / hh.ru requires a CAPTCHA. Operation stopped. Sign in again and complete verification manually."
        }
        "challenge" => {
            "hh.ru запрашивает проверку или ограничил доступ. Синхронизация остановлена. / hh.ru requires verification or has restricted access. Sync stopped."
        }
        "dependency" => {
            "Не удалось запустить Chromium. Проверьте установку браузера и системные библиотеки. / Chromium failed to start. Check browser installation and system libraries."
        }
        "cancelled" => {
            "Окно закрыто или время входа истекло. / Sign-in window closed or timed out."
        }
        "layout" => {
            "Не удалось распознать страницу откликов hh.ru. / Could not recognize the hh.ru applications page."
        }
        _ => {
            "Не удалось получить отклики hh.ru. Проверьте подключение. / Could not load hh.ru applications. Check your connection."
        }
    }
}

fn apply(
    conn: &mut Connection,
    expected_revision: &str,
    acc: &Account,
    replace: bool,
    mut items: Vec<browser_sync::Observation>,
) -> store::Result<State> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if replace {
        browser_sync::clear(&tx)?;
    } else if current_profile(&tx)?.as_deref() != Some(&acc.profile) {
        return Err(LOGIN.into());
    }
    if !acc.read_messages {
        for item in &mut items {
            item.discard_messages();
        }
    }
    let (changed, ambiguous) = browser_sync::record(&tx, expected_revision, &items)?;
    tx.execute(
        "INSERT INTO hh_connection(singleton,profile,automatic,read_messages,needs_login,last_sync,partial)
         VALUES(1,?1,?2,?3,0,unixepoch(),?4)
         ON CONFLICT(singleton) DO UPDATE SET profile=excluded.profile, automatic=excluded.automatic,
            read_messages=excluded.read_messages, needs_login=0, last_sync=excluded.last_sync, partial=excluded.partial",
        params![acc.profile, acc.automatic, acc.read_messages, acc.partial || ambiguous],
    )?;
    tx.execute(
        "DELETE FROM hh_retired_profile WHERE profile=?1",
        [&acc.profile],
    )?;
    let result = state(&tx, changed)?;
    tx.commit()?;
    Ok(result)
}

#[tauri::command]
pub(crate) async fn browser_connect(
    app: AppHandle,
    automatic: bool,
    read_messages: bool,
) -> Result<State, String> {
    let _guard = SESSION.try_lock().map_err(|_| BUSY)?;
    let dir = root(&app)?;
    let _lock = Provider::Hh.lock(&dir, BUSY)?;
    let rev = with_db(app.state(), |conn| revision(conn))?;
    let (staging, profile) = Provider::Hh.stage(&app, &dir)?;
    let reply = browser_engine::run(
        &app,
        &dir,
        Request {
            provider: Provider::Hh,
            url: None,
            action: Action::Connect,
            profile: staging.path(),
            read_messages,
        },
    )
    .await?;
    if reply.result != "ok" {
        return Err(reason(&reply.result).into());
    }
    let acc = Account {
        profile,
        automatic,
        read_messages,
        needs_login: false,
        last_sync: 0,
        partial: reply.partial,
    };
    let result = with_db(app.state(), |conn| {
        apply(conn, &rev, &acc, true, reply.items)
    })?;
    let _ = staging.keep();
    let _ = Provider::Hh.cleanup(&app);
    Ok(result)
}

#[tauri::command]
pub(crate) fn browser_preferences(
    app: AppHandle,
    db: Db<'_>,
    automatic: bool,
    read_messages: bool,
) -> Result<State, String> {
    let _guard = SESSION.try_lock().map_err(|_| BUSY)?;
    let _lock = Provider::Hh.lock(&root(&app)?, BUSY)?;
    with_db(db, |conn| {
        if conn.execute(
            "UPDATE hh_connection SET automatic=?1,read_messages=?2 WHERE singleton=1 AND needs_login=0",
            params![automatic, read_messages],
        )? == 0 {
            return Err(LOGIN.into());
        }
        state(conn, 0)
    })
}

async fn check(app: &AppHandle, scheduled: bool) -> Result<Option<State>, String> {
    let Ok(_guard) = SESSION.try_lock() else {
        return if scheduled {
            Ok(None)
        } else {
            Err(BUSY.into())
        };
    };
    let dir = root(app)?;
    let _lock = match Provider::Hh.lock(&dir, BUSY) {
        Err(error) if scheduled && error == BUSY => return Ok(None),
        result => result?,
    };
    let (rev, account, now) = with_db(app.state(), |conn| {
        Ok((
            revision(conn)?,
            account(conn)?,
            conn.query_row("SELECT unixepoch()", [], |r| r.get::<_, i64>(0))?,
        ))
    })?;
    let Some(mut acc) = account.filter(|a| !a.needs_login) else {
        return if scheduled {
            Ok(None)
        } else {
            Err(LOGIN.into())
        };
    };
    if scheduled && !acc.due(now) {
        return Ok(None);
    }
    let profile = Provider::Hh.profile_path(&dir, &acc.profile)?;
    let reply = browser_engine::run(
        app,
        &dir,
        Request {
            provider: Provider::Hh,
            url: None,
            action: Action::Sync,
            profile: &profile,
            read_messages: acc.read_messages,
        },
    )
    .await?;
    if reply.result != "ok" {
        let login = matches!(reply.result.as_str(), "login" | "challenge" | "captcha");
        if login || matches!(reply.result.as_str(), "layout" | "dependency") {
            with_db(app.state(), |conn| {
                conn.execute(
                    "UPDATE hh_connection SET automatic=0,needs_login=?1 WHERE profile=?2",
                    params![login, acc.profile],
                )?;
                Ok(())
            })?;
        }
        return Err(reason(&reply.result).into());
    }
    acc.partial = reply.partial;
    with_db(app.state(), |conn| {
        apply(conn, &rev, &acc, false, reply.items)
    })
    .map(Some)
}

#[tauri::command]
pub(crate) async fn browser_sync(app: AppHandle) -> Result<State, String> {
    check(&app, false).await?.ok_or_else(|| LOGIN.into())
}

#[tauri::command]
pub(crate) async fn browser_tick(app: AppHandle) -> Result<Option<State>, String> {
    check(&app, true).await
}

#[tauri::command]
pub(crate) async fn browser_disconnect(app: AppHandle) -> Result<State, String> {
    let _guard = SESSION.try_lock().map_err(|_| BUSY)?;
    let dir = root(&app)?;
    let _lock = Provider::Hh.lock(&dir, BUSY)?;
    let Some(profile) = with_db(app.state(), |conn| current_profile(conn))? else {
        return Ok(State::default());
    };
    Provider::Hh.remove_profile(&dir, &profile)?;
    with_db(app.state(), |conn| {
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if current_profile(&tx)?.as_deref() != Some(&profile) {
            return Err(LOGIN.into());
        }
        browser_sync::clear(&tx)?;
        tx.execute("DELETE FROM hh_connection", [])?;
        tx.execute("DELETE FROM hh_retired_profile WHERE profile=?1", [profile])?;
        tx.commit()?;
        Ok(State::default())
    })
}

fn hh_url(id: Option<String>) -> Result<String, String> {
    match id {
        None => Ok("https://hh.ru/applicant/negotiations".into()),
        Some(id)
            if id
                .parse::<u64>()
                .is_ok_and(|v| v > 0 && v.to_string() == id) =>
        {
            Ok(format!("https://hh.ru/vacancy/{id}"))
        }
        _ => Err("Некорректный ID вакансии. / Invalid vacancy ID.".into()),
    }
}
#[tauri::command]
pub(crate) async fn browser_open_hh(vacancy_id: Option<String>) -> Result<(), String> {
    browser_link::open_hh(&hh_url(vacancy_id)?).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn incoming() -> Vec<browser_sync::Observation> {
        serde_json::from_value(json!([{
            "externalId":"topic:55","vacancyId":"45","title":"QA","company":"Example","status":"Sent",
            "messages":[{"id":"44","author":"Alex","text":"Test message","time":"11:20"}]
        }])).unwrap()
    }

    #[test]
    fn failed_reconnect_leaves_the_previous_profile_and_history_together() {
        let mut db = store::open(Path::new(":memory:")).unwrap();
        let rev = revision(&db).unwrap();
        let mut account = Account {
            profile: "previous".into(),
            read_messages: true,
            automatic: false,
            partial: false,
            last_sync: 0,
            needs_login: false,
        };
        let saved = apply(&mut db, &rev, &account, true, incoming()).unwrap();
        assert!(saved.connected);
        let settings = read_state(&db, 0, true).unwrap();
        assert!(settings.connected && settings.read_messages && settings.items.is_empty());
        assert_eq!(saved.items.len(), 1);
        account.profile = "next".into();
        account.read_messages = false;
        assert!(apply(&mut db, "expired", &account, true, incoming()).is_err());
        assert!(apply(&mut db, &rev, &account, false, incoming()).is_err());
        assert_eq!(current_profile(&db).unwrap().as_deref(), Some("previous"));
        let old = serde_json::to_value(state(&db, 0).unwrap()).unwrap();
        assert_eq!(old["items"][0]["messages"][0]["text"], "Test message");
        let next = serde_json::to_value(apply(&mut db, &rev, &account, true, incoming()).unwrap())
            .unwrap();
        assert_eq!(next["items"][0]["messages"], json!([]));
        assert!(next.get("profile").is_none());
        assert_eq!(current_profile(&db).unwrap().as_deref(), Some("next"));
    }

    #[test]
    fn only_active_opted_in_profiles_are_due_after_ten_minutes() {
        let mut account = Account {
            profile: "test".into(),
            automatic: false,
            read_messages: false,
            needs_login: false,
            last_sync: 50,
            partial: false,
        };
        assert!(!account.due(700));
        account.automatic = true;
        assert!(!account.due(649));
        assert!(account.due(650));
        account.needs_login = true;
        assert!(!account.due(800));
    }

    #[test]
    fn only_hh_vacancy_links_can_be_opened() {
        assert_eq!(
            hh_url(Some("12".into())).unwrap(),
            "https://hh.ru/vacancy/12"
        );
        for input in ["0", "12/..", "https://example.com", "-1", "12?url=other"] {
            assert!(hh_url(Some(input.into())).is_err());
        }
    }
}
