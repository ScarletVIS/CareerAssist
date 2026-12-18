//! Run one externally hosted application at a time. All personal data stays out
//! of discovery requests, including requests to hh.ru.
pub(crate) mod destination;
mod resume;
pub(crate) use resume::resume_docx;

use crate::{
    Db, apply_letter,
    diagnostics::background,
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
    contacts: Option<store::Contacts>,
    history: Vec<store::Entry>,
}

#[tauri::command]
pub(crate) fn external_apply_state(db: Db<'_>) -> Result<Snapshot, String> {
    with_db(db, |conn| {
        Ok(Snapshot {
            rule: store::load(conn)?,
            contacts: store::contacts(conn)?,
            history: store::history(conn)?,
        })
    })
}

#[tauri::command]
pub(crate) fn external_apply_save(
    db: Db<'_>,
    rule: store::Rule,
    reviewed_contacts: store::Contacts,
) -> Result<(), String> {
    with_db(db, |conn| store::save(conn, &rule, &reviewed_contacts))
}

#[tauri::command]
pub(crate) fn external_apply_pause(db: Db<'_>) -> Result<(), String> {
    with_db(db, store::user_pause)
}

#[tauri::command]
pub(crate) async fn external_apply_tick(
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
    let target = match work
        .application_url
        .as_deref()
        .and_then(destination::employer_url)
    {
        Some(url) => Ok((url.to_string(), None)),
        None => destination::lookup(&app, &work.hh_url).await,
    };
    let (url, description) = match target {
        Ok(url) => url,
        Err(problem) => {
            if let destination::Problem::Retry(reason) = &problem {
                background(&app, "hh", "external_apply_lookup", reason);
            }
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
            match &problem {
                external_form::InspectError::Skip(reason) if !reason.starts_with("HTTP ") => (),
                external_form::InspectError::Skip(reason)
                | external_form::InspectError::Retry(reason) => {
                    background(&app, "applications", "external_apply_inspect", reason);
                }
            }
            with_db(app.state(), |conn| match problem {
                external_form::InspectError::Skip(why) => store::skip(conn, &work, &why),
                external_form::InspectError::Retry(why) => store::defer(conn, &work, &why),
            })?;
            return Ok(0);
        }
    };
    let mut applicant = Applicant {
        name: work.contacts.name.clone(),
        email: work.contacts.email.clone(),
        resume: work.resume.clone(),
        letter: String::new(),
    };
    let mut used_profile = None;
    match form.letter_target(&applicant) {
        Err(reason) => {
            with_db(app.state(), |conn| store::skip(conn, &work, &reason))?;
            return Ok(0);
        }
        Ok(None) => {}
        Ok(Some(target)) => {
            let mut vacancy = work.draft.clone();
            if let Some(full) = description {
                vacancy.description = full;
            }
            let result = apply_letter::generate(
                &app,
                options,
                work.rule.letter_provider,
                &language,
                &vacancy,
                target,
                || {
                    with_db(app.state(), |conn| {
                        store::prepare_letter(conn, &work, form.posting_url())
                    })
                },
            )
            .await;
            match result {
                Ok((letter, profile)) => {
                    applicant.letter = letter;
                    used_profile = Some(profile);
                }
                Err(apply_letter::Failure::WaitForSettings) => {
                    with_db(app.state(), |conn| store::wait_for_settings(conn, &work))?;
                    return Ok(0);
                }
                Err(apply_letter::Failure::Skip(reason)) => {
                    background(&app, "ai", "external_apply_letter", reason);
                    with_db(app.state(), |conn| store::skip(conn, &work, reason))?;
                    return Ok(0);
                }
            }
        }
    }
    if !with_db(app.state(), |conn| {
        if let Some(profile) = used_profile
            && profile != crate::store::workspace::get_profile(conn)?
        {
            store::skip(
                conn,
                &work,
                "Профиль изменился во время генерации. / Profile changed during generation.",
            )?;
            return Ok(false);
        }
        store::reserve(conn, &work, form.posting_url())
    })? {
        return Ok(0);
    }
    let outcome = form.submit(&applicant).await;
    if let Outcome::Skipped(reason) | Outcome::Uncertain(reason) = &outcome {
        background(&app, "applications", "external_apply_submit", reason);
    }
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
    crate::browser_link::open_hh(&url).await
}
