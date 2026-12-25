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
    reviews: Vec<crate::apply_review::Review>,
}

#[tauri::command]
pub(crate) fn external_apply_state(db: Db<'_>) -> Result<Snapshot, String> {
    with_db(db, |conn| {
        Ok(Snapshot {
            rule: store::load(conn)?,
            contacts: store::contacts(conn)?,
            history: store::history(conn)?,
            reviews: store::reviews(conn)?,
        })
    })
}

#[tauri::command]
pub(crate) fn external_apply_save(
    db: Db<'_>,
    rule: store::Rule,
    reviewed_contacts: store::Contacts,
    dry_run: Option<bool>,
) -> Result<(), String> {
    with_db(db, |conn| {
        crate::store::apply_claim::check_mode(conn, dry_run.unwrap_or(false))?;
        store::save(conn, &rule, &reviewed_contacts)
    })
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
        .filter(|_| !work.rule.require_confirmation)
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
    let mut generated = None;
    match form.letter_target(&applicant) {
        Err(reason) => {
            with_db(app.state(), |conn| store::skip(conn, &work, &reason))?;
            return Ok(0);
        }
        Ok(None) => {}
        Ok(Some(target)) => {
            let mut vacancy = work.draft.clone();
            if let Some(full) = &description {
                vacancy.description.clone_from(full);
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
                        store::prepare_letter(conn, &work, form.posting_url(), &vacancy)
                    })
                },
            )
            .await;
            match result {
                Ok((letter, candidate)) => {
                    applicant.letter = letter;
                    generated = Some((candidate, vacancy));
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
    if work.rule.require_confirmation {
        let form_key = form.review_key(&applicant)?;
        with_db(app.state(), |conn| {
            let candidate = match generated {
                Some((candidate, _)) => candidate,
                None => apply_letter::Candidate::read(conn, &work.draft, false)?,
            };
            store::hold(
                conn,
                &store::Prepared {
                    work,
                    target: url,
                    posting: form.posting_url().to_owned(),
                    form_page: form.page_url().to_owned(),
                    description,
                    letter: applicant.letter,
                    letter_bounds: form.letter_bounds(),
                    edited_letter: None,
                    form_key,
                    candidate_key: crate::apply_review::fingerprint(&candidate)?,
                },
            )
        })?;
        return Ok(0);
    }
    if !with_db(app.state(), |conn| {
        if let Some((candidate, vacancy)) = generated
            && !candidate.is_current(conn, &vacancy)?
        {
            store::skip(conn, &work, apply_letter::CHANGED)?;
            return Ok(false);
        }
        store::reserve_page(conn, &work, form.posting_url(), form.page_url())
    })? {
        return Ok(0);
    }
    deliver(&app, &work, form, &applicant).await
}

#[tauri::command]
pub(crate) async fn external_apply_decide(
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
    let prepared = with_db(app.state(), |conn| store::pending_review(conn, &id))?;
    let (target, description) = destination::lookup(&app, &prepared.work.hh_url)
        .await
        .map_err(|problem| match problem {
            destination::Problem::HhOnly => destination::HH_ONLY.to_owned(),
            destination::Problem::Skip(why) | destination::Problem::Retry(why) => why,
        })?;
    let stale = "Вакансия или форма изменились. Отклик не отправлен. / The vacancy or form changed. Application not sent.";
    if target != prepared.target || description != prepared.description {
        return Err(stale.into());
    }
    let form = external_form::inspect(&target)
        .await
        .map_err(|problem| match problem {
            external_form::InspectError::Skip(why) | external_form::InspectError::Retry(why) => why,
        })?;
    if form.posting_url() != prepared.posting || form.page_url() != prepared.form_page {
        return Err(stale.into());
    }
    let applicant = form.reviewed_applicant(
        prepared.original_applicant(),
        &prepared.form_key,
        prepared.edited_letter.as_deref(),
    )?;
    if !with_db(app.state(), |conn| store::approve(conn, &id, &prepared))? {
        return Err("Данные отклика изменились или он уже обработан. / Application details changed or the application was already processed.".into());
    }
    deliver(&app, &prepared.work, form, &applicant).await
}

async fn deliver(
    app: &AppHandle,
    work: &store::Work,
    form: external_form::Form,
    applicant: &Applicant,
) -> Result<usize, String> {
    let outcome = form.submit(applicant).await;
    if let Outcome::Skipped(reason) | Outcome::Uncertain(reason) = &outcome {
        background(app, "applications", "external_apply_submit", reason);
    }
    with_db(app.state(), |conn| store::finish(conn, work, &outcome))?;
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
