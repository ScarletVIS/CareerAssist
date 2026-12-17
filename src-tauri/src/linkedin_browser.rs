//! Visible manual actions and headless saved searches through the connected account. Public searches never receive this browser profile.
use crate::{
    Db,
    browser_engine::{self, Action, Provider, Reply, Request},
    browser_profiles::{revision, root},
    linkedin, store,
    store::intake::{Draft, Metadata},
    with_db,
};
use reqwest::Url;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use tauri::{AppHandle, Manager};
use tokio::sync::Mutex;

const SITE: Provider = Provider::Linkedin;
static SESSION: Mutex<()> = Mutex::const_new(());
pub(crate) const BUSY: &str = "Уже открыто окно LinkedIn. Закройте его и повторите попытку. / Close the existing LinkedIn window and try again.";
pub(crate) const LOGIN: &str = "Войдите в LinkedIn в разделе «Настройки → Подключения → Площадки». / Sign in to LinkedIn under Settings → Connections → Job sites.";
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
    Ok(import_target(input, 1, false)?)
}

fn reason(result: &str) -> &'static str {
    match result {
        "login" => LOGIN,
        "busy" => BUSY,
        "captcha" => {
            "LinkedIn запрашивает CAPTCHA. Операция остановлена. Повторите вход и пройдите проверку вручную. / LinkedIn requires a CAPTCHA. Operation stopped. Sign in again and complete verification manually."
        }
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
        &app,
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

pub(crate) const RECOMMENDED: &str = "https://www.linkedin.com/jobs/collections/recommended/";
const UNREADABLE: &str = "Не удалось прочитать вакансии в окне LinkedIn. Проверьте страницу через «Смотреть в LinkedIn». / Could not read jobs in the LinkedIn window. Check the page using Browse on LinkedIn.";
const MISSING_DESCRIPTION: &str = "Не удалось прочитать описание этой вакансии в LinkedIn. Его можно вставить вручную. / Could not read this LinkedIn job description. You can paste it manually.";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BrowserJob {
    id: String,
    title: String,
    company: String,
    location: String,
    description: String,
}

#[derive(Debug, Serialize)]
pub(crate) struct Preview {
    rows: Vec<Draft>,
    #[serde(skip_serializing_if = "Option::is_none")]
    message: Option<String>,
}

fn import_target(input: &str, limit: u32, recommendations: bool) -> Result<String, &'static str> {
    if !(1..=100).contains(&limit) {
        return Err("Выберите от 1 до 100 вакансий. / Select 1 to 100 vacancies.");
    }
    let input = input.trim();
    if recommendations && input.is_empty() {
        return Ok(RECOMMENDED.into());
    }
    if recommendations || input.is_empty() {
        return Err(
            "Для поиска введите запрос или ссылку. Для рекомендаций выберите «Загрузить рекомендации». / Enter keywords or a URL for search, or select Load recommendations.",
        );
    }
    if input.len() <= 4096
        && !input.chars().any(char::is_control)
        && let Ok(url) = Url::parse(input)
        && linkedin::linkedin_url(&url)
        && url.path().trim_end_matches('/') == "/jobs/collections/recommended"
    {
        return Ok(RECOMMENDED.into());
    }
    let url = linkedin::import_url(input, limit)?;
    Ok(match linkedin::job_id(&url) {
        Some(id) => format!("{}/", linkedin::canonical_posting(id)),
        None => url.into(),
    })
}

fn preview(reply: Reply<BrowserJob>, url: &str, limit: u32) -> store::Result<Preview> {
    let target = Url::parse(url)?;
    let requested = linkedin::job_id(&target);
    let mut message = match reply.result.as_str() {
        "ok" if !reply.partial => None,
        "ok" => {
            Some("Загружена часть вакансий LinkedIn. / Only some LinkedIn jobs could be loaded.")
        }
        "cancelled" => Some("Загрузка из LinkedIn отменена. / LinkedIn import cancelled."),
        "layout" if requested.is_some() => Some(MISSING_DESCRIPTION),
        "layout" => Some(UNREADABLE),
        "rate_limit" => Some(
            "LinkedIn ограничил частоту запросов (HTTP 429). Повторите позже. / LinkedIn rate limit reached (HTTP 429). Try again later.",
        ),
        other => Some(reason(other)),
    };
    let mut rows = Vec::new();
    let mut seen = HashSet::new();
    for job in reply.items {
        if rows.len() >= limit as usize {
            break;
        }
        let url = linkedin::canonical_posting(&job.id);
        if !linkedin::is_canonical_posting(&url)
            || job.title.trim().is_empty()
            || requested.is_some_and(|id| id != job.id || job.description.trim().is_empty())
        {
            message.get_or_insert(if requested.is_some() {
                MISSING_DESCRIPTION
            } else {
                UNREADABLE
            });
            continue;
        }
        if !seen.insert(job.id) {
            continue;
        }
        let location = job.location.trim();
        rows.push(Draft {
            title: job.title.trim().to_owned(),
            company: job.company.trim().to_owned(),
            description: job.description.trim().to_owned(),
            url,
            skills: Vec::new(),
            metadata: (!location.is_empty()).then(|| Metadata {
                location: location.to_owned(),
                ..Default::default()
            }),
            application_url: None,
            published_at: None,
        });
    }
    if rows.is_empty() {
        if let Some(error) = message {
            return Err(error.into());
        }
        if requested.is_some() {
            return Err(MISSING_DESCRIPTION.into());
        }
    }
    Ok(Preview {
        rows,
        message: message.map(str::to_owned),
    })
}

// Validate that the session still belongs to this collection after Chromium exits.
// The database lock is never held while the browser runs.
async fn with_profile<T>(
    app: &AppHandle,
    url: &str,
    action: Action,
    finish: impl FnOnce(&Connection, Reply<BrowserJob>) -> store::Result<T>,
) -> Result<T, String> {
    let _guard = SESSION.try_lock().map_err(|_| BUSY)?;
    let dir = root(app)?;
    let _lock = SITE.lock(&dir, BUSY)?;
    let Some((profile, false)) = with_db(app.state(), |conn| account(conn))? else {
        return Err(LOGIN.into());
    };
    let path = SITE.profile_path(&dir, &profile)?;
    if matches!(action, Action::Scheduled { .. }) {
        linkedin::note_browser_start().await;
    }
    let reply = browser_engine::run(
        app,
        &dir,
        Request {
            provider: SITE,
            action,
            profile: &path,
            url: Some(url),
            read_messages: false,
        },
    )
    .await?;
    with_db(app.state(), |conn| {
        if account(conn)? != Some((profile.clone(), false)) {
            return Err(CHANGED.into());
        }
        if matches!(reply.result.as_str(), "login" | "challenge" | "captcha") {
            conn.execute(
                "UPDATE linkedin_connection SET needs_login=1 WHERE profile=?1",
                [&profile],
            )?;
        }
        finish(conn, reply)
    })
}

// A denial may arrive after a page of valid cards. Preserve those drafts,
// but report the stop reason even if no card was read.
fn scheduled_result(
    reply: Reply<BrowserJob>,
    url: &str,
    limit: u32,
    at: i64,
    streak: usize,
) -> store::Result<linkedin::SearchResult> {
    let retry_at = (reply.rate_limited || reply.result == "rate_limit")
        .then(|| linkedin::retry_at(reply.retry_after.as_deref(), at, streak));
    let stop = match reply.result.as_str() {
        "captcha" => Some(linkedin::CAPTCHA),
        "login" | "challenge" => Some(LOGIN),
        _ if retry_at.is_some() => Some("LinkedIn ответил HTTP 429. / LinkedIn returned HTTP 429."),
        _ => None,
    };
    let Preview { rows, message } = if reply.items.is_empty() && stop.is_some() {
        Preview {
            rows: Vec::new(),
            message: None,
        }
    } else {
        preview(reply, url, limit)?
    };
    let message = stop.map(str::to_owned).or(message);
    Ok(linkedin::SearchResult {
        rows,
        observed: Vec::new(),
        complete: message.is_none(),
        message,
        retry_at,
    })
}

pub(crate) async fn scheduled(
    app: &AppHandle,
    url: &str,
    limit: u32,
) -> Result<linkedin::SearchResult, String> {
    let url = import_target(url, limit, false)?;
    with_profile(app, &url, Action::Scheduled { limit }, |conn, reply| {
        let streak = store::linkedin_searches::rate_limit_streak(conn)?;
        let mut result =
            scheduled_result(reply, &url, limit, crate::linkedin_searches::now(), streak)?;
        store::linkedin_searches::reuse_descriptions(conn, &mut result.rows)?;
        Ok(result)
    })
    .await
}

#[tauri::command]
pub(crate) async fn linkedin_browser_open(app: AppHandle, input: String) -> Result<State, String> {
    let url = target(&input)?;
    with_profile(&app, &url, Action::Browse, |conn, reply| {
        if reply.result != "ok" {
            return Err(reason(&reply.result).into());
        }
        state(conn)
    })
    .await
}

#[tauri::command]
pub(crate) async fn linkedin_browser_vacancies(
    app: AppHandle,
    input: String,
    limit: u32,
    recommendations: bool,
) -> Result<Preview, String> {
    let url = import_target(&input, limit, recommendations)?;
    with_profile(&app, &url, Action::Import { limit }, |conn, reply| {
        let mut result = preview(reply, &url, limit)?;
        store::linkedin_searches::reuse_descriptions(conn, &mut result.rows)?;
        Ok(result)
    })
    .await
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
    fn imports_only_explicit_linkedin_targets_and_strips_tracking() {
        assert_eq!(import_target("", 20, true).unwrap(), RECOMMENDED);
        assert_eq!(
            target(&format!("{RECOMMENDED}?currentJobId=42&trk=private")).unwrap(),
            RECOMMENDED
        );
        assert_eq!(
            import_target(
                "https://www.linkedin.com/jobs/search-results/?keywords=Rust&f_WT=2&start=25",
                2,
                false
            )
            .unwrap(),
            "https://www.linkedin.com/jobs/search/?keywords=Rust&f_WT=2"
        );
        assert_eq!(
            import_target("https://linkedin.com/jobs/view/qa-42?trk=test", 1, false).unwrap(),
            "https://www.linkedin.com/jobs/view/42/"
        );
        for (input, limit, recommendations) in [
            ("", 1, false),
            ("QA", 2, true),
            ("", 0, true),
            ("", 101, true),
            (
                "https://www.linkedin.com/jobs/collections/other/",
                20,
                false,
            ),
            (
                "https://linkedin.com.evil.example/jobs/collections/recommended/",
                1,
                false,
            ),
            (
                "https://example.org@www.linkedin.com/jobs/collections/recommended/",
                1,
                false,
            ),
        ] {
            assert!(
                import_target(input, limit, recommendations).is_err(),
                "{input}"
            );
        }
    }

    fn jobs(result: &str, ids: &[&str]) -> Reply<BrowserJob> {
        Reply {
            result: result.to_owned(),
            items: ids
                .iter()
                .map(|id| BrowserJob {
                    id: id.to_string(),
                    title: format!(" Engineer {id} "),
                    company: "Example".into(),
                    location: "Berlin".into(),
                    description: "Rust and SQL".into(),
                })
                .collect(),
            partial: result != "ok",
            rate_limited: false,
            retry_after: None,
        }
    }

    #[test]
    fn scheduled_stops_preserve_cards_and_distinguish_login_from_rate_limits() {
        for (code, reason) in [
            ("login", LOGIN),
            ("challenge", LOGIN),
            ("captcha", linkedin::CAPTCHA),
        ] {
            for ids in [&[][..], &["21"][..]] {
                let result = scheduled_result(jobs(code, ids), RECOMMENDED, 3, 100, 0).unwrap();
                assert!(!result.complete);
                assert_eq!(result.rows.len(), ids.len());
                assert_eq!(result.message.as_deref(), Some(reason));
                assert!(result.retry_at.is_none());
            }
        }
        let limited =
            scheduled_result(jobs("rate_limit", &["12"]), RECOMMENDED, 1, 100, 2).unwrap();
        assert_eq!(limited.retry_at, Some(linkedin::retry_at(None, 100, 2)));
        assert!(!limited.complete);
        assert_eq!(limited.rows.len(), 1);
        let mut reply = jobs("captcha", &["23"]);
        reply.rate_limited = true;
        reply.retry_after = Some("900".into());
        let both = scheduled_result(reply, RECOMMENDED, 1, 100, 0).unwrap();
        assert_eq!(both.retry_at, Some(1000));
        assert_eq!(both.message.as_deref(), Some(linkedin::CAPTCHA));
        assert_eq!(both.rows.len(), 1);
    }

    #[test]
    fn preview_limits_and_deduplicates_verified_cards_and_keeps_partial_results() {
        let loaded = preview(jobs("captcha", &["11", "11", "12", "13"]), RECOMMENDED, 2).unwrap();
        assert_eq!(loaded.rows.len(), 2);
        assert_eq!(loaded.rows[0].url, "https://www.linkedin.com/jobs/view/11");
        assert_eq!(loaded.rows[1].title, "Engineer 12");
        assert_eq!(loaded.rows[1].metadata.as_ref().unwrap().location, "Berlin");
        assert!(loaded.message.unwrap().contains("CAPTCHA"));
        assert!(preview(jobs("login", &[]), RECOMMENDED, 1).is_err());
        assert!(
            preview(jobs("ok", &[]), RECOMMENDED, 1)
                .unwrap()
                .rows
                .is_empty()
        );
        assert!(preview(jobs("ok", &["12?redirect=x"]), RECOMMENDED, 1).is_err());
        assert!(serde_json::from_str::<BrowserJob>(r#"{"id":"12","title":"dev","company":"co","description":"","location":"","profile":"private"}"#).is_err());
    }

    #[test]
    fn single_posting_must_match_the_requested_job_and_have_a_description() {
        let url = "https://www.linkedin.com/jobs/view/12/";
        assert!(preview(jobs("ok", &["11"]), url, 1).is_err());
        let mut missing = jobs("ok", &["12"]);
        missing.items[0].description.clear();
        assert!(preview(missing, url, 1).is_err());
        let loaded = preview(jobs("ok", &["12"]), url, 1).unwrap();
        assert_eq!(loaded.rows[0].description, "Rust and SQL");
        assert!(loaded.message.is_none());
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
