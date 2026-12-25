//! Schedule processing is serialized. Preparation is separate from approval and
//! every delivery, including a Gmail POST, requires a durable reservation.
use crate::{
    Db, apply_letter,
    apply_review::fingerprint,
    external_form::{self, Form, InspectError, Outcome},
    gmail,
    store::{external_apply::Contacts, unified_apply as store},
    with_db,
};
use store::{Prepared, Work};
use tauri::{AppHandle, Manager, State};
use tokio::sync::Mutex;

#[derive(Default)]
pub(crate) struct Runner(Mutex<()>);

#[tauri::command]
pub(crate) fn unified_apply_state(db: Db<'_>) -> Result<store::Snapshot, String> {
    with_db(db, store::state)
}
#[tauri::command]
pub(crate) fn unified_apply_save(
    app: AppHandle,
    rule: store::Rule,
    reviewed_contacts: Option<Contacts>,
    dry_run: bool,
) -> Result<(), String> {
    let sender = if rule.gmail && !dry_run {
        Some(gmail::sender(&app)?)
    } else {
        None
    };
    with_db(app.state(), |db| {
        store::save(db, rule, reviewed_contacts, sender.as_deref(), dry_run)
    })
}
#[tauri::command]
pub(crate) fn unified_apply_pause(db: Db<'_>) -> Result<(), String> {
    with_db(db, store::pause)
}
#[tauri::command]
pub(crate) fn set_apply_dry_run(db: Db<'_>, enabled: bool) -> Result<(), String> {
    with_db(db, |db| store::set_mode(db, enabled))
}

#[tauri::command]
pub(crate) async fn unified_apply_open(app: AppHandle, url: String) -> Result<(), String> {
    crate::boards::network::public_url(&url)?;
    let known: bool = with_db(app.state(), |db| {
        Ok(db.query_row(
            "SELECT EXISTS(SELECT 1 FROM unified_apply_job
        WHERE url=?1 OR (status='manual' AND recipient=?1))",
            [&url],
            |row| row.get(0),
        )?)
    })?;
    if !known {
        return Err("Неизвестный адрес. / Unknown destination.".into());
    }
    crate::browser_link::open_vacancy_link(url).await
}

fn stop(app: &AppHandle, work: &Work, status: &str, reason: &str) -> Result<usize, String> {
    with_db(app.state(), |db| store::resolve(db, work, status, reason))?;
    Ok(0)
}

#[tauri::command]
pub(crate) async fn unified_apply_tick(
    app: AppHandle,
    runner: State<'_, Runner>,
    options: Option<apply_letter::Options>,
    language: String,
) -> Result<usize, String> {
    let Ok(_running) = runner.0.try_lock() else {
        return Ok(0);
    };
    let Some(work) = with_db(app.state(), store::tick)? else {
        return Ok(0);
    };
    let mut applicant = work.applicant(String::new());
    let (form, target, bounds) = if work.email() {
        if gmail::sender(&app).as_ref() != Ok(&work.rule.sender) {
            return stop(&app, &work, "queued", store::ACCOUNT);
        }
        (None, Some(apply_letter::Target::Email), (1, 4000))
    } else {
        let form = match external_form::inspect(&work.recipient).await {
            Ok(f) => f,
            Err(InspectError::Retry(reason) | InspectError::Skip(reason)) => {
                return stop(&app, &work, "manual", &reason);
            }
        };
        let target = match form.letter_target(&applicant) {
            Ok(t) => t,
            Err(reason) => return stop(&app, &work, "manual", &reason),
        };
        let bounds = form.letter_bounds().unwrap_or_default();
        (Some(form), target, bounds)
    };
    let candidate = if let Some(target) = target {
        match apply_letter::generate(
            &app,
            options,
            work.rule.letter_provider,
            &language,
            &work.draft,
            target,
            || with_db(app.state(), |db| work.candidate(db, true)),
        )
        .await
        {
            Ok((letter, candidate)) => {
                applicant.letter = letter;
                candidate
            }
            Err(apply_letter::Failure::WaitForSettings) => {
                return stop(
                    &app,
                    &work,
                    "queued",
                    "Ожидает настройки ИИ. / Waiting for AI settings.",
                );
            }
            Err(apply_letter::Failure::Skip(reason)) => {
                return stop(&app, &work, "skipped", reason);
            }
        }
    } else {
        with_db(app.state(), |db| work.candidate(db, false))?
    };
    let form_key = match form.as_ref().map(|f| f.review_key(&applicant)).transpose() {
        Ok(key) => key,
        Err(reason) => return stop(&app, &work, "manual", &reason),
    };
    let prepared = Prepared {
        candidate_key: fingerprint(&candidate).map_err(|e| e.to_string())?,
        page: form
            .as_ref()
            .map_or(&*work.recipient, Form::page_url)
            .to_owned(),
        posting: form
            .as_ref()
            .map_or(&*work.recipient, Form::posting_url)
            .to_owned(),
        letter: applicant.letter.clone(),
        bounds,
        edited: None,
        form_key,
        work,
    };
    if !with_db(app.state(), |db| {
        store::reserve_or_hold(db, &prepared, None)
    })? {
        return Ok(0);
    }
    deliver(&app, &prepared, form, applicant).await
}

#[tauri::command]
pub(crate) async fn unified_apply_decide(
    app: AppHandle,
    runner: State<'_, Runner>,
    id: String,
    approve: bool,
) -> Result<usize, String> {
    if !approve {
        with_db(app.state(), |db| store::decline(db, &id))?;
        return Ok(0);
    }
    let _running = runner.0.lock().await;
    let p = with_db(app.state(), |db| store::pending(db, &id))?;
    let (form, applicant) = if let Some(key) = &p.form_key {
        let f = external_form::inspect(&p.work.recipient)
            .await
            .map_err(|e| match e {
                InspectError::Skip(msg) | InspectError::Retry(msg) => msg,
            })?;
        if f.posting_url() != p.posting || f.page_url() != p.page {
            return Err("Форма изменилась. / The form changed.".into());
        }
        let applicant =
            f.reviewed_applicant(p.work.applicant(p.letter.clone()), key, p.edited.as_deref())?;
        (Some(f), applicant)
    } else {
        if !p.work.email() || gmail::sender(&app)? != p.work.rule.sender {
            return Err(store::ACCOUNT.into());
        }
        (None, p.work.applicant(p.message().to_owned()))
    };
    if !with_db(app.state(), |db| store::reserve_or_hold(db, &p, Some(&id)))? {
        return Ok(0);
    }
    deliver(&app, &p, form, applicant).await
}

async fn deliver(
    app: &AppHandle,
    p: &Prepared,
    form: Option<Form>,
    applicant: external_form::Applicant,
) -> Result<usize, String> {
    let w = &p.work;
    let outcome = if let Some(f) = form {
        f.submit(&applicant).await
    } else {
        let subject = w.subject();
        gmail::send_application(
            app,
            &w.rule.sender,
            &w.recipient,
            &subject,
            p.message(),
            &w.resume,
            w.revision,
        )
        .await
    };
    with_db(app.state(), |db| store::finish(db, w, &outcome))?;
    Ok(usize::from(matches!(outcome, Outcome::Sent)))
}
