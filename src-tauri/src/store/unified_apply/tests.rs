use super::*;
use crate::store::{self, backup, telegram_channels, workspace};
use std::path::Path;

const FROM: &str = "candidate@example.org";
const TO: &str = "jobs@example.org";
const LINK: &str = "https://careers.example.org/jobs/7";

fn setup(db: &Connection) -> Rule {
    db.execute_batch(r#"UPDATE profile SET name='Test',role='Engineer',
        details='{"familyName":"Candidate","contacts":[{"kind":"email","value":"candidate@example.org"}]}';
        INSERT INTO document_version(id,kind,body) VALUES(1,'resume','Synthetic résumé');
        INSERT INTO vacancy_search(id,provider,input,interval_minutes,result_limit,enabled,next_at)
         VALUES(1,'getmatch','Rust',60,10,1,0),(2,'geekjob','Rust',60,10,1,0),(3,'talanto','Rust',60,10,1,0);
        INSERT INTO vacancy_search(id,provider,input,contact,interval_minutes,result_limit,enabled,next_at)
         VALUES(4,'hh','Rust','',60,10,1,0);"#).unwrap();
    telegram_channels::save(db, "fixture_jobs", 10, "", true).unwrap();
    let mut r = load(db).unwrap();
    r.enabled = true;
    r.gmail = true;
    r.sender = FROM.into();
    r.resume_id = 1;
    r.letter_provider = Some(crate::ai::Provider::Ollama);
    r
}

fn enable(db: &mut Connection, rule: Rule) {
    let contacts = external_apply::contacts(db).unwrap();
    save(db, rule, contacts, Some(FROM), false).unwrap()
}

fn post(db: &Connection, source: i64, id: i64, text: &str) {
    let url = match source {
        1 => format!("https://getmatch.ru/vacancies/{id}"),
        2 => "https://geekjob.ru/vacancy/6b1b9ab03e6366baf208ff3f".into(),
        3 => "https://talanto.work/jobs/ed45de2c-a54f-4343-93e2-004f3b10d1dc".into(),
        4 => format!("https://hh.ru/vacancy/{id}"),
        _ => panic!(),
    };
    let data = serde_json::json!({"url":url,"title":"Engineer","company":"Workshop","skills":[],"description":text});
    db.execute(
        "INSERT INTO vacancy_search_post(search_id,url,draft) VALUES(?,?,?)",
        params![source, url, data.to_string()],
    )
    .unwrap();
}
fn telegram(db: &Connection, text: &str) {
    db.execute(
        "INSERT INTO telegram_channel_post(channel_id,url,post_id,title,description)
        VALUES(1,'https://t.me/fixture_jobs/99',99,'Test job',?)",
        [text],
    )
    .unwrap();
}
fn prepared(db: &mut Connection) -> Prepared {
    let work = next(db).unwrap().unwrap();
    let candidate_key = fingerprint(&work.candidate(db, true).unwrap()).unwrap();
    Prepared {
        candidate_key,
        letter: "Sample message".into(),
        edited: None,
        bounds: (1, 4000),
        posting: work.recipient.clone(),
        page: work.recipient.clone(),
        form_key: (!work.email()).then(|| "form".into()),
        work,
    }
}

#[test]
fn dry_run_covers_four_sources_without_credentials_quota_or_tracker_and_stays_safe_on_restart() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.sqlite");
    let mut db = store::open(&path).unwrap();
    let mut rule = setup(&db);
    post(&db, 1, 10, "Apply: stale@example.org");
    set_mode(&mut db, true).unwrap();
    db.execute_batch(
        "DELETE FROM document_version; UPDATE profile SET name='',role='',details='{}';",
    )
    .unwrap();
    rule.resume_id = 0;
    rule.letter_provider = None;
    rule.sender.clear();
    rule.filters.exclude.push("COBOL".into());
    save(&mut db, rule, None, None, true).unwrap();
    post(&db, 1, 11, &format!("Apply: {TO}"));
    post(&db, 2, 12, &format!("Apply: {LINK}"));
    post(&db, 3, 13, &format!("Apply: {LINK}?utm_source=talanto"));
    telegram(&db, "Откликнуться: https://hh.ru/vacancy/42");
    post(&db, 1, 14, "COBOL\nApply: ignore@example.org");
    drop(db);
    let mut db = store::open(&path).unwrap();
    assert!(tick(&mut db).unwrap().is_none());
    let view = state(&mut db).unwrap();
    assert!(view.dry_run && view.rule.enabled && view.reviews.is_empty());
    let counts = view.test_summary.unwrap();
    assert_eq!(
        (
            counts.email,
            counts.forms,
            counts.manual,
            counts.skipped,
            counts.queued
        ),
        (1, 1, 1, 2, 0)
    );
    assert_eq!(view.history.len(), 5);
    for (i, status) in ["skipped", "manual", "skipped", "tested", "tested"]
        .iter()
        .enumerate()
    {
        assert_eq!(view.history[i]["status"], *status, "{:?}", view.history)
    }
    assert_eq!(view.history[4]["recipient"], TO);
    assert!(workspace::list_applications(&db).unwrap().is_empty());
    assert!(documents::sent_versions(&db).unwrap().is_empty());
    post(&db, 1, 15, "Apply: later@example.org");
    set_mode(&mut db, false).unwrap();
    assert!(!load(&db).unwrap().enabled);
    assert!(next(&mut db).unwrap().is_none());
    assert_eq!(
        db.query_row("SELECT count(*) FROM apply_claim", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
}

#[test]
fn reviewed_gmail_edit_single_use_quota_and_tracker_survive_restart() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.sqlite");
    let mut db = store::open(&path).unwrap();
    let mut rule = setup(&db);
    rule.daily_limit = 1;
    enable(&mut db, rule);
    telegram(&db, "Отправьте резюме на почту: jobs@example.org");
    let p = prepared(&mut db);
    assert_eq!(p.work.recipient, TO);
    assert!(!reserve_or_hold(&mut db, &p, None).unwrap());
    let id = state(&mut db).unwrap().reviews.remove(0).id;
    assert!(edit_review(&mut db, &id, " ").is_err());
    let new_id = edit_review(&mut db, &id, "Edited").unwrap();
    assert!(pending(&db, &id).is_err());
    drop(db);
    let mut db = store::open(&path).unwrap();
    let p = pending(&db, &new_id).unwrap();
    assert_eq!(p.message(), "Edited");
    assert!(reserve_or_hold(&mut db, &p, Some(&new_id)).unwrap());
    assert!(pending(&db, &new_id).is_err());
    post(&db, 1, 42, "Apply: jobs@example.org");
    assert!(next(&mut db).unwrap().is_none());
    finish(&mut db, &p.work, &Outcome::Sent).unwrap();
    assert_eq!(workspace::list_applications(&db).unwrap().len(), 1);
    assert_eq!(documents::sent_versions(&db).unwrap().len(), 1);
    let json = backup::export(&mut db).unwrap();
    assert!(!json.contains("Edited"));
    backup::restore(&mut db, &json).unwrap();
    assert!(!load(&db).unwrap().enabled);
    assert!(state(&mut db).unwrap().history.is_empty());
}

#[test]
fn website_requires_review_unless_listed_and_uncertain_delivery_blocks_other_queues() {
    let mut db = store::open(Path::new(":memory:")).unwrap();
    let mut rule = setup(&db);
    rule.require_confirmation = false;
    enable(&mut db, rule);
    post(&db, 1, 1, &format!("Apply: {LINK}"));
    let p = prepared(&mut db);
    assert!(!reserve_or_hold(&mut db, &p, None).unwrap());
    let review = state(&mut db).unwrap().reviews.remove(0);
    let mut r = load(&db).unwrap();
    r.origins = vec!["https://careers.example.org".into()];
    enable(&mut db, r);
    assert!(pending(&db, &review.id).is_err());
    post(&db, 1, 2, &format!("Apply: {LINK}"));
    let p = prepared(&mut db);
    let mut old = external_apply::load(&db).unwrap();
    old.search_ids = vec![4];
    old.resume_id = 1;
    old.enabled = true;
    old.letter_provider = Some(crate::ai::Provider::Ollama);
    let contacts = external_apply::contacts(&db).unwrap().unwrap();
    external_apply::save(&mut db, &old, &contacts).unwrap();
    post(&db, 4, 9, "Engineer");
    let hh = external_apply::next(&mut db).unwrap().unwrap();
    assert!(reserve_or_hold(&mut db, &p, None).unwrap());
    assert!(
        !external_apply::reserve(&mut db, &hh, &format!("{LINK}/apply?utm_source=hh")).unwrap()
    );
    finish(&mut db, &p.work, &Outcome::Uncertain("Timeout".into())).unwrap();
    telegram(&db, &format!("Apply: {LINK}"));
    assert!(next(&mut db).unwrap().is_none());
    assert_eq!(state(&mut db).unwrap().history[0]["status"], "skipped");
    assert!(workspace::list_applications(&db).unwrap().is_empty());
}

#[test]
fn stale_approvals_and_automatic_work_cannot_cross_a_mode_change() {
    let mut db = store::open(Path::new(":memory:")).unwrap();
    let rule = setup(&db);
    enable(&mut db, rule);
    post(&db, 1, 1, "Apply: jobs@example.org");
    let p = prepared(&mut db);
    assert!(!reserve_or_hold(&mut db, &p, None).unwrap());
    let id = state(&mut db).unwrap().reviews.remove(0).id;
    set_mode(&mut db, true).unwrap();
    assert!(pending(&db, &id).is_err());
    assert!(reserve_or_hold(&mut db, &p, Some(&id)).is_err());
    let stale = load(&db).unwrap();
    assert!(save(&mut db, stale, None, None, false).is_err());
    set_mode(&mut db, false).unwrap();
    assert!(reserve_or_hold(&mut db, &p, Some(&id)).is_err());
    assert!(workspace::list_applications(&db).unwrap().is_empty());
}

#[test]
fn legacy_channels_in_test_mode_ignore_exhausted_quota_and_never_reserve() {
    let mut db = store::open(Path::new(":memory:")).unwrap();
    setup(&db);
    db.execute_batch("UPDATE external_apply_rule SET enabled=1,resume_id=1,daily_limit=1;
        INSERT INTO external_apply_search VALUES(4);
        UPDATE telegram_apply_rule SET enabled=1,resume_id=1,account_id='42',daily_limit=1;
        INSERT INTO telegram_apply_channel VALUES(1);
        INSERT INTO external_apply_job(hh_url,search_id,draft,status) VALUES('https://hh.ru/vacancy/1',4,'{}','sent');
        INSERT INTO telegram_apply_job(post_url,channel_id,title,description,status) VALUES('https://t.me/fixture_jobs/2',1,'Old','Old','sent');").unwrap();
    set_mode(&mut db, true).unwrap();
    post(&db, 4, 22, "Example");
    telegram(&db, "Apply: @fixture_person");
    assert!(external_apply::next(&mut db).unwrap().is_none());
    assert!(store::telegram_apply::next(&mut db).unwrap().is_none());
    for table in ["external_apply_job", "telegram_apply_job"] {
        let n: i64 = db
            .query_row(
                &format!(
                    "SELECT count(*) FROM {table} WHERE status='skipped' AND message LIKE 'Тест%'"
                ),
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(n, 1);
    }
    set_mode(&mut db, false).unwrap();
    assert!(!external_apply::load(&db).unwrap().enabled);
    assert!(!store::telegram_apply::load(&db).unwrap().enabled);
}

#[test]
fn disabling_approval_cannot_replay_a_review_through_another_search() {
    let mut db = store::open(Path::new(":memory:")).unwrap();
    let r = setup(&db);
    enable(&mut db, r);
    post(&db, 1, 17, "Apply: jobs@example.org");
    let p = prepared(&mut db);
    assert!(!reserve_or_hold(&mut db, &p, None).unwrap());
    let mut r = load(&db).unwrap();
    r.require_confirmation = false;
    enable(&mut db, r);
    db.execute_batch("INSERT INTO vacancy_search(id,provider,input,interval_minutes,result_limit,enabled,next_at)
        VALUES(5,'getmatch','Developer',60,10,1,0);
        INSERT INTO vacancy_search_post(search_id,url,draft) SELECT 5,url,draft FROM vacancy_search_post WHERE search_id=1;").unwrap();
    assert!(next(&mut db).unwrap().is_none());
    let view = state(&mut db).unwrap();
    assert!(view.reviews.is_empty());
    assert_eq!(view.history.len(), 1);
    assert_eq!(view.history[0]["status"], "skipped");
}
