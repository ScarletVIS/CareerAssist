//! Run one externally hosted application at a time. All personal data stays out
//! of discovery requests, including requests to hh.ru.
pub(crate) mod destination;
mod resume;
pub(crate) use resume::resume_docx;

use crate::{
    Db,
    external_form::{self, Applicant, Outcome},
    store::external_apply as store,
    with_db,
};
use serde::Serialize;
use tauri::{AppHandle, Manager, State};
use tokio::sync::Mutex;

#[derive(Default)]
pub(crate) struct Runner(Mutex<()>);

#[derive(Serialize)]
pub(crate) struct Snapshot {
    rule: store::Rule,
    history: Vec<store::Entry>,
}

#[tauri::command]
pub(crate) fn external_apply_state(db: Db<'_>) -> Result<Snapshot, String> {
    with_db(db, |conn| {
        Ok(Snapshot {
            rule: store::load(conn)?,
            history: store::history(conn)?,
        })
    })
}

#[tauri::command]
pub(crate) fn external_apply_save(db: Db<'_>, rule: store::Rule) -> Result<(), String> {
    with_db(db, |conn| store::save(conn, &rule))
}

#[tauri::command]
pub(crate) fn external_apply_pause(db: Db<'_>) -> Result<(), String> {
    with_db(db, store::user_pause)
}

#[tauri::command]
pub(crate) async fn external_apply_tick(
    app: AppHandle,
    runner: State<'_, Runner>,
) -> Result<usize, String> {
    let Ok(_running) = runner.0.try_lock() else {
        return Ok(0);
    };
    let Some(work) = with_db(app.state(), store::next)? else {
        return Ok(0);
    };
    let target = match work
        .application_url
        .as_deref()
        .and_then(destination::employer_url)
    {
        Some(url) => Ok(url.to_string()),
        None => destination::lookup(&app, &work.hh_url).await,
    };
    let url = match target {
        Ok(url) => url,
        Err(problem) => {
            with_db(app.state(), |conn| match problem {
                destination::Problem::HhOnly => store::hh_only(conn, &work, destination::HH_ONLY),
                destination::Problem::Skip(why) => store::skip(conn, &work, &why),
                destination::Problem::Retry(why) => store::defer(conn, &work, &why),
            })?;
            return Ok(0);
        }
    };
    if !work.rule.origins.is_empty()
        && !destination::employer_url(&url).is_some_and(|url| {
            work.rule
                .origins
                .contains(&url.origin().ascii_serialization())
        })
    {
        with_db(app.state(), |conn| {
            store::skip(
                conn,
                &work,
                "Сайт отсутствует в выбранном списке. / Employer site is outside the selected list.",
            )
        })?;
        return Ok(0);
    }
    let form = match external_form::inspect(&url).await {
        Ok(form) => form,
        Err(problem) => {
            with_db(app.state(), |conn| match problem {
                external_form::InspectError::Skip(why) => store::skip(conn, &work, &why),
                external_form::InspectError::Retry(why) => store::defer(conn, &work, &why),
            })?;
            return Ok(0);
        }
    };
    if !with_db(app.state(), |conn| {
        store::reserve(conn, &work, form.posting_url())
    })? {
        return Ok(0);
    }
    let outcome = form
        .submit(&Applicant {
            name: work.rule.name.clone(),
            email: work.rule.email.clone(),
            resume: work.resume.clone(),
            letter: work.rule.letter.clone(),
        })
        .await;
    with_db(app.state(), |conn| store::finish(conn, &work, &outcome))?;
    Ok(usize::from(matches!(outcome, Outcome::Sent)))
}

#[tauri::command]
pub(crate) async fn external_apply_open_hh(
    vacancy_id: String,
    response: bool,
) -> Result<(), String> {
    let id = vacancy_id
        .parse::<u64>()
        .ok()
        .filter(|n| *n > 0 && n.to_string() == vacancy_id)
        .ok_or("Некорректный номер вакансии. / Invalid vacancy ID.")?;
    let url = if response {
        format!("https://hh.ru/applicant/vacancy_response?vacancyId={id}")
    } else {
        format!("https://hh.ru/vacancy/{id}")
    };
    crate::browser_link::open(&url).await
}
