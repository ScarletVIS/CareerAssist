use super::*;
use crate::store::{self, backup};
use std::path::Path;

const TARGET: &str = "https://careers.example.org/jobs/9";

fn save(db: &mut Connection, rule: &Rule) -> Result<()> {
    let reviewed = contacts(db)?.unwrap();
    super::save(db, rule, &reviewed)
}

fn setup(db: &Connection) -> Rule {
    db.execute_batch("INSERT INTO vacancy_search(id,provider,input,contact,interval_minutes,result_limit,enabled,next_at)
        VALUES(1,'hh','Rust','',60,5,1,0);
        INSERT INTO document_version(id,kind,body) VALUES(2,'resume','Developer résumé');").unwrap();
    db.execute_batch(r#"UPDATE profile SET name='Example',role='Engineer',
        details='{"familyName":"Candidate","contacts":[{"kind":"email","value":"sample@example.org"}]}'"#).unwrap();
    Rule {
        enabled: true,
        search_ids: vec![1],
        interval_minutes: 0,
        require_confirmation: false,
        resume_id: 2,
        daily_limit: 1,
        origins: vec!["https://careers.example.org/".into()],
        filters: Filters::default(),
        letter_provider: Some(crate::ai::Provider::Ollama),
    }
}

fn post(db: &Connection, id: i64) {
    post_for(db, 1, id);
}

fn post_for(db: &Connection, search_id: i64, id: i64) {
    let draft = intake::Draft {
        title: format!("Engineer {id}"),
        company: "Workshop".into(),
        skills: vec![],
        description: String::new(),
        url: format!("https://hh.ru/vacancy/{id}"),
        metadata: None,
        application_url: Some(TARGET.into()),
        published_at: None,
    };
    db.execute(
        "INSERT INTO vacancy_search_post(search_id,url,draft) VALUES(?1,?2,?3)",
        params![search_id, draft.url, serde_json::to_string(&draft).unwrap()],
    )
    .unwrap();
}

fn add_search(db: &Connection, id: i64) {
    db.execute(
        "INSERT INTO vacancy_search(id,provider,input,contact,interval_minutes,result_limit,enabled,next_at)
         VALUES(?1,'hh','Search '||?1,'',60,5,1,0)",
        [id],
    )
    .unwrap();
}

#[test]
fn selected_searches_share_quota_and_keep_only_their_own_queue() {
    let mut db = store::open(Path::new(":memory:")).unwrap();
    let mut rule = setup(&db);
    add_search(&db, 2);
    rule.search_ids.push(2);
    save(&mut db, &rule).unwrap();
    add_search(&db, 3);
    assert!(save(&mut db, &rule).is_err());
    assert_eq!(load(&db).unwrap().search_ids, [1, 2, 3]);
    post_for(&db, 1, 10);
    post_for(&db, 2, 20);
    let first = next(&mut db).unwrap().unwrap();
    db.execute("UPDATE vacancy_search SET enabled=0 WHERE id=1", [])
        .unwrap();
    assert!(!reserve(&mut db, &first, TARGET).unwrap());
    let second = next(&mut db).unwrap().unwrap();
    assert_eq!(second.search_id, 2);
    assert!(reserve(&mut db, &second, TARGET).unwrap());
    db.execute("UPDATE vacancy_search SET enabled=1 WHERE id=1", [])
        .unwrap();
    post(&db, 11);
    assert!(next(&mut db).unwrap().is_none());
    rule.daily_limit = 2;
    rule.search_ids = vec![2, 3];
    db.execute("UPDATE vacancy_search SET enabled=0 WHERE id=1", [])
        .unwrap();
    post_for(&db, 2, 21);
    save(&mut db, &rule).unwrap();
    assert_eq!(next(&mut db).unwrap().unwrap().search_id, 2);
    assert!(next(&mut db).unwrap().is_none());
    db.execute("DELETE FROM vacancy_search WHERE id=2", [])
        .unwrap();
    let saved = load(&db).unwrap();
    assert!(saved.enabled);
    assert_eq!(saved.search_ids, [3]);
    post_for(&db, 3, 31);
    assert_eq!(next(&mut db).unwrap().unwrap().search_id, 3);
    db.execute("DELETE FROM vacancy_search WHERE id=3", [])
        .unwrap();
    assert!(load(&db).unwrap().enabled);
    assert!(load(&db).unwrap().search_ids.is_empty());
    rule.search_ids.clear();
    save(&mut db, &rule).unwrap();
    add_search(&db, 4);
    post_for(&db, 4, 40);
    assert_eq!(next(&mut db).unwrap().unwrap().search_id, 4);
    db.execute("DELETE FROM vacancy_search WHERE id=4", [])
        .unwrap();
    assert_eq!(history(&db).unwrap()[0].status, "pending");
}

#[test]
fn invalid_search_selection_or_interval_rolls_back_without_losing_waiting_jobs() {
    let mut db = store::open(Path::new(":memory:")).unwrap();
    let mut rule = setup(&db);
    add_search(&db, 2);
    db.execute_batch(
        "UPDATE vacancy_search SET stopped=1 WHERE id=2;
        INSERT INTO vacancy_search(id,provider,input,interval_minutes,result_limit,enabled,next_at)
        VALUES(3,'lever','acme',60,5,1,0);",
    )
    .unwrap();
    rule.interval_minutes = 10_080;
    save(&mut db, &rule).unwrap();
    post(&db, 100);
    for ids in [vec![], vec![1, 1], vec![2], vec![1, 3], vec![99]] {
        rule.search_ids = ids;
        assert!(save(&mut db, &rule).is_err());
        assert_eq!(load(&db).unwrap().search_ids, [1]);
    }
    rule.search_ids = vec![1];
    for minutes in [-1, 10_081] {
        rule.interval_minutes = minutes;
        assert!(save(&mut db, &rule).is_err());
    }
    let work = next(&mut db).unwrap().unwrap();
    assert_eq!(work.rule.interval_minutes, 10_080);
    user_pause(&mut db).unwrap();
    assert!(!reserve(&mut db, &work, TARGET).unwrap());
    assert_eq!(load(&db).unwrap().search_ids, [1]);
}

#[test]
fn interval_spans_searches_and_midnight_and_is_rechecked_before_dispatch() {
    let mut db = store::open(Path::new(":memory:")).unwrap();
    let mut rule = setup(&db);
    add_search(&db, 2);
    rule.search_ids.push(2);
    rule.daily_limit = 10;
    rule.interval_minutes = 10_080;
    save(&mut db, &rule).unwrap();
    post(&db, 101);
    post_for(&db, 2, 102);
    post_for(&db, 2, 103);
    let first = next(&mut db).unwrap().unwrap();
    let second = next(&mut db).unwrap().unwrap();
    let other = "https://careers.example.org/jobs/102";
    assert!(reserve(&mut db, &first, TARGET).unwrap());
    assert!(!reserve(&mut db, &second, other).unwrap());
    assert!(next(&mut db).unwrap().is_none());
    finish(&mut db, &first, &Outcome::Uncertain("Timeout".into())).unwrap();
    db.execute("UPDATE external_apply_job SET attempted_at=unixepoch('now','-2 days') WHERE status='uncertain'", []).unwrap();
    assert!(quota_available(&db, 1, 0).unwrap());
    assert!(next(&mut db).unwrap().is_none());
    assert!(prepare_letter(&mut db, &second, other, &second.draft).is_err());
    db.execute(
        "UPDATE external_apply_job SET attempted_at=unixepoch()-604800 WHERE status='uncertain'",
        [],
    )
    .unwrap();
    assert!(reserve(&mut db, &second, other).unwrap());
    finish(&mut db, &second, &Outcome::Sent).unwrap();
    assert!(next(&mut db).unwrap().is_none());
    rule.interval_minutes = 0;
    save(&mut db, &rule).unwrap();
    assert_eq!(next(&mut db).unwrap().unwrap().search_id, 2);
}

fn preview(db: &mut Connection) -> Prepared {
    let work = next(db).unwrap().unwrap();
    let candidate = prepare_letter(db, &work, TARGET, &work.draft).unwrap();
    let prepared = Prepared {
        work,
        target: TARGET.into(),
        posting: TARGET.into(),
        form_page: TARGET.into(),
        description: Some("Full vacancy".into()),
        letter: "Prepared letter".into(),
        form_key: "form".into(),
        candidate_key: crate::apply_review::fingerprint(&candidate).unwrap(),
        letter_bounds: Some((5, 32)),
        edited_letter: None,
    };
    assert!(!reserve(db, &prepared.work, TARGET).unwrap());
    assert!(hold(db, &prepared).unwrap());
    prepared
}

#[test]
fn confirmation_survives_restart_and_only_the_saved_message_can_be_reserved_once() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("review.db");
    let mut db = store::open(&path).unwrap();
    let mut rule = setup(&db);
    rule.require_confirmation = true;
    save(&mut db, &rule).unwrap();
    post(&db, 400);
    preview(&mut db);
    db.execute("UPDATE external_apply_job SET next_at=0", [])
        .unwrap();
    drop(db);
    let mut db = store::open(&path).unwrap();
    assert!(next(&mut db).unwrap().is_none());
    assert!(history(&db).unwrap().is_empty());
    assert!(quota_available(&db, 1, 60).unwrap());
    let item = reviews(&db).unwrap().pop().unwrap();
    assert_eq!(item.description, "Full vacancy");
    assert_eq!(item.recipient, TARGET);
    assert_eq!(item.resume, "Developer résumé");
    assert_eq!(item.contacts, "Example Candidate · sample@example.org");
    assert_eq!(item.message, "Prepared letter");
    let mut changed = pending_review(&db, &item.id).unwrap();
    changed.letter = "Edited after review".into();
    assert!(!approve(&mut db, &item.id, &changed).unwrap());
    let prepared = pending_review(&db, &item.id).unwrap();
    assert_eq!(prepared.original_applicant().letter, item.message);
    assert!(!approve(&mut db, "unknown", &prepared).unwrap());
    assert!(!reserve(&mut db, &prepared.work, TARGET).unwrap());
    assert!(approve(&mut db, &item.id, &prepared).unwrap());
    assert!(!approve(&mut db, &item.id, &prepared).unwrap());
    assert!(pending_review(&db, &item.id).is_err());
    assert!(reviews(&db).unwrap().is_empty());
    assert_eq!(history(&db).unwrap()[0].status, "pending");
}

#[test]
fn local_letter_edit_replaces_review_id_and_retains_original_after_restart() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("edit.db");
    let mut db = store::open(&path).unwrap();
    let mut rule = setup(&db);
    rule.require_confirmation = true;
    save(&mut db, &rule).unwrap();
    post(&db, 420);
    let original = preview(&mut db);
    let old = reviews(&db).unwrap().pop().unwrap();
    assert_eq!((old.min_length, old.max_length), (5, 32));
    let json = serde_json::to_value(&old).unwrap();
    assert_eq!(json["minLength"], 5);
    assert_eq!(json["maxLength"], 32);
    for invalid in ["", "     ", "1234", "12345\0", &"📝".repeat(17)] {
        assert!(edit_review(&mut db, &old.id, invalid).is_err());
    }
    assert_eq!(edit_review(&mut db, &old.id, &old.message).unwrap(), old.id);
    let text = "Первая строка\nВторая строка 📝";
    let id = edit_review(&mut db, &old.id, text).unwrap();
    assert_ne!(id, old.id);
    assert!(edit_review(&mut db, &old.id, "Stale edit").is_err());
    assert!(decline(&db, &old.id).is_err());
    assert!(!approve(&mut db, &old.id, &original).unwrap());
    assert!(!approve(&mut db, &id, &original).unwrap());
    assert!(quota_available(&db, 1, 60).unwrap());
    drop(db);
    let mut db = store::open(&path).unwrap();
    let item = reviews(&db).unwrap().pop().unwrap();
    assert_eq!(item.id, id);
    assert_eq!(item.message, text);
    let saved = pending_review(&db, &id).unwrap();
    assert_eq!(saved.original_applicant().letter, old.message);
    assert_eq!(saved.form_key, original.form_key);
    assert_eq!(saved.edited_letter.as_deref(), Some(text));
    assert!(approve(&mut db, &id, &saved).unwrap());
    assert!(edit_review(&mut db, &id, "Too late").is_err());
}

#[test]
fn changed_saved_edit_cannot_replace_the_reviewed_letter() {
    let mut db = store::open(Path::new(":memory:")).unwrap();
    let mut rule = setup(&db);
    rule.require_confirmation = true;
    save(&mut db, &rule).unwrap();
    post(&db, 423);
    preview(&mut db);
    let old = reviews(&db).unwrap().pop().unwrap();
    let id = edit_review(&mut db, &old.id, "My reviewed letter").unwrap();
    db.execute(
        "UPDATE external_apply_job SET review_data=replace(review_data, 'My reviewed letter', 'Unexpected text') WHERE review_id=?1",
        [&id],
    ).unwrap();
    let changed = pending_review(&db, &id).unwrap();
    assert_eq!(changed.edited_letter.as_deref(), Some("Unexpected text"));
    assert!(edit_review(&mut db, &id, "Another letter").is_err());
    assert!(!approve(&mut db, &id, &changed).unwrap());
    assert!(quota_available(&db, 1, 60).unwrap());
}

#[test]
fn legacy_previews_without_limits_allow_edits_only_when_a_letter_exists() {
    for with_letter in [true, false] {
        let mut db = store::open(Path::new(":memory:")).unwrap();
        let mut rule = setup(&db);
        rule.require_confirmation = true;
        save(&mut db, &rule).unwrap();
        post(&db, 421);
        let mut original = preview(&mut db);
        original.letter_bounds = None;
        if !with_letter {
            original.letter.clear();
        }
        let json = serde_json::to_string(&original).unwrap();
        assert!(!json.contains("letter_bounds") && !json.contains("edited_letter"));
        db.execute("UPDATE external_apply_job SET review_data=?1", [json])
            .unwrap();
        let item = reviews(&db).unwrap().pop().unwrap();
        let edit = edit_review(&mut db, &item.id, "New text");
        if with_letter {
            assert_eq!((item.min_length, item.max_length), (1, 4000));
            let id = edit.unwrap();
            let restored = edit_review(&mut db, &id, &item.message).unwrap();
            assert_ne!(restored, item.id);
            assert!(approve(&mut db, &restored, &original).unwrap());
        } else {
            assert_eq!((item.min_length, item.max_length), (0, 0));
            assert!(edit.is_err());
            assert!(approve(&mut db, &item.id, &original).unwrap());
        }
    }
}

#[test]
fn waiting_reviews_recheck_limits_identity_resume_and_rule_changes() {
    let mut db = store::open(Path::new(":memory:")).unwrap();
    let mut rule = setup(&db);
    rule.require_confirmation = true;
    save(&mut db, &rule).unwrap();
    post(&db, 401);
    let prepared = preview(&mut db);
    let item = reviews(&db).unwrap().pop().unwrap();
    db.execute("INSERT INTO external_apply_job(hh_url,search_id,draft,status) VALUES('other',1,'{}','pending')", []).unwrap();
    assert!(approve(&mut db, &item.id, &prepared).is_err());
    db.execute("DELETE FROM external_apply_job WHERE hh_url='other'", [])
        .unwrap();
    db.execute("UPDATE document_version SET body='Changed' WHERE id=2", [])
        .unwrap();
    assert!(!approve(&mut db, &item.id, &prepared).unwrap());
    db.execute(
        "UPDATE document_version SET body='Developer résumé' WHERE id=2",
        [],
    )
    .unwrap();
    db.execute("UPDATE profile SET role='Lead'", []).unwrap();
    assert!(edit_review(&mut db, &item.id, "Stale profile").is_err());
    assert_eq!(reviews(&db).unwrap()[0].id, item.id);
    assert!(!approve(&mut db, &item.id, &prepared).unwrap());
    assert!(reviews(&db).unwrap().is_empty());
    post(&db, 402);
    let prepared = preview(&mut db);
    let item = reviews(&db).unwrap().pop().unwrap();
    save(&mut db, &rule).unwrap();
    assert!(!approve(&mut db, &item.id, &prepared).unwrap());
    assert!(reviews(&db).unwrap().is_empty());
    preview(&mut db);
    post(&db, 403);
    rule.require_confirmation = false;
    save(&mut db, &rule).unwrap();
    assert!(reviews(&db).unwrap().is_empty());
    assert!(next(&mut db).unwrap().is_none());
    assert!(quota_available(&db, 1, 60).unwrap());
}

#[test]
fn review_queue_is_bounded_and_decline_or_pause_never_spends_quota() {
    let mut db = store::open(Path::new(":memory:")).unwrap();
    let mut rule = setup(&db);
    rule.require_confirmation = true;
    save(&mut db, &rule).unwrap();
    for id in 500..510 {
        post(&db, id);
        preview(&mut db);
    }
    post(&db, 510);
    assert!(next(&mut db).unwrap().is_none());
    let items = reviews(&db).unwrap();
    assert_eq!(items.len(), 10);
    decline(&db, &items[0].id).unwrap();
    assert!(decline(&db, &items[0].id).is_err());
    let prepared = preview(&mut db);
    assert_eq!(prepared.work.hh_url, "https://hh.ru/vacancy/510");
    db.execute("UPDATE vacancy_search SET enabled=0 WHERE id=1", [])
        .unwrap();
    assert!(reviews(&db).unwrap().is_empty());
    assert!(pending_review(&db, &items[1].id).is_err());
    user_pause(&mut db).unwrap();
    assert!(quota_available(&db, 1, 60).unwrap());
    assert_eq!(history(&db).unwrap()[0].status, "skipped");
}

#[test]
fn v42_preserves_only_the_selected_search_and_starts_without_extra_delay() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v41.db");
    let mut db = Connection::open(&path).unwrap();
    db.execute_batch("PRAGMA foreign_keys=ON").unwrap();
    let tx = db.transaction().unwrap();
    store::migrate_through_v40(&tx, 0).unwrap();
    tx.execute_batch(include_str!("../../schema-v41.sql"))
        .unwrap();
    tx.commit().unwrap();
    setup(&db);
    add_search(&db, 2);
    post(&db, 120);
    db.execute_batch("INSERT INTO vacancy VALUES(1,'Developer','Example');
        INSERT INTO story VALUES(1,'Case','Built','Ready');
        UPDATE external_apply_rule SET enabled=1,search_id=1,resume_id=2;
        CREATE TRIGGER remove_external_apply_search BEFORE DELETE ON vacancy_search BEGIN SELECT 1; END;").unwrap();
    post(&db, 121);
    let before = store::report(&mut db, 1).unwrap();
    assert!(store::initialize(&mut db).is_err());
    assert_eq!(
        db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        41
    );
    db.execute_batch("DROP TRIGGER remove_external_apply_search")
        .unwrap();
    drop(db);
    for _ in 0..2 {
        let mut db = store::open(&path).unwrap();
        assert_eq!(store::report(&mut db, 1).unwrap(), before);
        let saved = load(&db).unwrap();
        assert!(saved.enabled);
        assert_eq!(saved.search_ids, [1]);
        assert_eq!(saved.interval_minutes, 0);
        assert_eq!(
            store::telegram_apply::load(&db).unwrap().interval_minutes,
            0
        );
    }
    let mut db = store::open(&path).unwrap();
    post_for(&db, 2, 122);
    assert_eq!(
        next(&mut db).unwrap().unwrap().hh_url,
        "https://hh.ru/vacancy/121"
    );
    assert!(next(&mut db).unwrap().is_none());
}

#[test]
fn quota_persists_until_the_next_local_day_and_sent_snapshot_restores() {
    let profile = tempfile::tempdir().unwrap();
    let path = profile.path().join("collection.db");
    let mut db = store::open(&path).unwrap();
    let rule = setup(&db);
    post(&db, 1);
    save(&mut db, &rule).unwrap();
    assert!(next(&mut db).unwrap().is_none());
    post(&db, 11);
    post(&db, 12);
    let work = next(&mut db).unwrap().unwrap();
    assert_eq!(work.application_url.as_deref(), Some(TARGET));
    assert!(reserve(&mut db, &work, "https://wrong.example.org/jobs/11").is_err());
    assert!(reserve(&mut db, &work, TARGET).unwrap());
    assert!(!reserve(&mut db, &work, TARGET).unwrap());
    drop(db);
    let mut db = store::open(&path).unwrap();
    assert!(next(&mut db).unwrap().is_none());
    finish(&mut db, &work, &Outcome::Sent).unwrap();
    finish(&mut db, &work, &Outcome::Sent).unwrap();
    let docs = store::documents::sent_versions(&db).unwrap();
    assert_eq!(docs.len(), 1);
    let apps = workspace::list_applications(&db).unwrap();
    assert_eq!(apps.len(), 1);
    assert_eq!(apps[0].status, workspace::Status::Applied);
    let card = store::vacancy_cards::list(&mut db, Some(apps[0].vacancy_id)).unwrap();
    assert!(card[0].applied);
    assert!(workspace::tracker_blocks_source(&db, &work.hh_url).unwrap());
    assert_eq!(
        store::documents::list(&db, Some(apps[0].vacancy_id)).unwrap()[0].body,
        "Developer résumé"
    );
    db.execute(
        "UPDATE external_apply_job SET attempted_at=unixepoch('now','-2 days') WHERE status='sent'",
        [],
    )
    .unwrap();
    let second = next(&mut db).unwrap().unwrap();
    assert!(!reserve(&mut db, &second, TARGET).unwrap());
    assert_eq!(history(&db).unwrap()[0].status, "skipped");
    let json = backup::export(&mut db).unwrap();
    backup::restore(&mut db, &json).unwrap();
    assert!(!load(&db).unwrap().enabled);
    assert_eq!(store::documents::sent_versions(&db).unwrap().len(), 1);
}

#[test]
fn manual_application_on_a_regional_hh_link_blocks_pending_dispatch() {
    let mut db = store::open(Path::new(":memory:")).unwrap();
    let rule = setup(&db);
    save(&mut db, &rule).unwrap();
    post(&db, 242);
    let work = next(&mut db).unwrap().unwrap();
    let draft = intake::Draft {
        url: "https://spb.hh.ru/vacancy/242?from=search".into(),
        ..work.draft.clone()
    };
    let vacancy_id = intake::save(&mut db, &draft).unwrap().id;
    workspace::save_tracked_application(
        &mut db,
        workspace::Application {
            vacancy_id,
            status: workspace::Status::Applied,
            next_action: String::new(),
        },
        None,
        None,
    )
    .unwrap();
    assert!(workspace::tracker_blocks_source(&db, &work.hh_url).unwrap());
    assert!(!reserve(&mut db, &work, TARGET).unwrap());
}

#[test]
fn paused_dismissed_and_superseded_candidates_cannot_dispatch() {
    let mut db = store::open(Path::new(":memory:")).unwrap();
    let mut rule = setup(&db);
    save(&mut db, &rule).unwrap();
    post(&db, 21);
    let work = next(&mut db).unwrap().unwrap();
    db.execute("UPDATE vacancy_search SET enabled=0 WHERE id=1", [])
        .unwrap();
    assert!(!reserve(&mut db, &work, TARGET).unwrap());
    db.execute("UPDATE vacancy_search SET enabled=1 WHERE id=1", [])
        .unwrap();
    rule.letter_provider = Some(crate::ai::Provider::Codex);
    save(&mut db, &rule).unwrap();
    assert!(!reserve(&mut db, &work, TARGET).unwrap());
    post(&db, 22);
    let work = next(&mut db).unwrap().unwrap();
    db.execute(
        "UPDATE vacancy_search_post SET draft=NULL WHERE url=?",
        [&work.hh_url],
    )
    .unwrap();
    assert!(!reserve(&mut db, &work, TARGET).unwrap());
    assert!(
        history(&db)
            .unwrap()
            .iter()
            .any(|row| row.status == "skipped")
    );
    post(&db, 23);
    let work = next(&mut db).unwrap().unwrap();
    defer(&mut db, &work, "Network").unwrap();
    assert!(next(&mut db).unwrap().is_none());
    user_pause(&mut db).unwrap();
    assert!(!reserve(&mut db, &work, TARGET).unwrap());
}

#[test]
fn changing_hh_search_filters_discards_candidates_from_the_previous_query() {
    let mut db = store::open(Path::new(":memory:")).unwrap();
    let rule = setup(&db);
    save(&mut db, &rule).unwrap();
    post(&db, 25);
    let old = next(&mut db).unwrap().unwrap();
    db.execute("UPDATE vacancy_search SET input='Design' WHERE id=1", [])
        .unwrap();
    assert!(!reserve(&mut db, &old, TARGET).unwrap());
    post(&db, 26);
    let current = next(&mut db).unwrap().unwrap();
    hh_only(&mut db, &current, "hh.ru").unwrap();
    assert_eq!(history(&db).unwrap()[0].status, "hhOnly");
    assert!(quota_available(&db, 1, 0).unwrap());
}

#[test]
fn different_saved_external_vacancy_cannot_hide_an_existing_hh_application() {
    let mut db = store::open(Path::new(":memory:")).unwrap();
    let rule = setup(&db);
    save(&mut db, &rule).unwrap();
    post(&db, 24);
    let work = next(&mut db).unwrap().unwrap();
    let hh = intake::save(&mut db, &work.draft).unwrap().id;
    let mut employer = work.draft.clone();
    employer.url = TARGET.into();
    let other = intake::save(&mut db, &employer).unwrap().id;
    assert_ne!(hh, other);
    workspace::save_application(
        &mut db,
        workspace::Application {
            vacancy_id: hh,
            status: workspace::Status::Applied,
            next_action: String::new(),
        },
    )
    .unwrap();
    assert!(!reserve(&mut db, &work, TARGET).unwrap());
    assert_eq!(history(&db).unwrap()[0].status, "skipped");
}

#[test]
fn failure_recording_confirmed_send_rolls_back_and_never_repeats_post() {
    let mut db = store::open(Path::new(":memory:")).unwrap();
    let rule = setup(&db);
    save(&mut db, &rule).unwrap();
    post(&db, 31);
    let work = next(&mut db).unwrap().unwrap();
    assert!(reserve(&mut db, &work, TARGET).unwrap());
    db.execute_batch("CREATE TRIGGER fail_doc BEFORE INSERT ON document_version BEGIN SELECT RAISE(ABORT,'fixture'); END;").unwrap();
    assert!(finish(&mut db, &work, &Outcome::Sent).is_err());
    assert_eq!(history(&db).unwrap()[0].status, "pending");
    assert!(workspace::list_applications(&db).unwrap().is_empty());
    assert!(next(&mut db).unwrap().is_none());
}

#[test]
fn migration_keeps_v22_workspace_and_starts_disabled() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v22.db");
    let mut db = store::open_v20_fixture(&path);
    db.execute_batch(include_str!("../../schema-v21.sql"))
        .unwrap();
    db.execute_batch(include_str!("../../schema-v22.sql"))
        .unwrap();
    db.execute_batch(
        "INSERT INTO vacancy(id,title,company) VALUES(1,'Role','Company');
        INSERT INTO story(id,title,action,result) VALUES(2,'Evidence','Built','Ready');",
    )
    .unwrap();
    let before = store::report(&mut db, 1).unwrap();
    drop(db);
    let mut migrated = store::open(&path).unwrap();
    assert!(!load(&migrated).unwrap().enabled);
    assert_eq!(store::report(&mut migrated, 1).unwrap(), before);
}

#[test]
fn v27_preserves_selected_search_without_replaying_preexisting_jobs() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v26.db");
    let mut db = store::open_v20_fixture(&path);
    for ddl in [
        include_str!("../../schema-v21.sql"),
        include_str!("../../schema-v22.sql"),
        include_str!("../../schema-v23.sql"),
        include_str!("../../schema-v24.sql"),
        include_str!("../../schema-v25.sql"),
        include_str!("../../schema-v26.sql"),
    ] {
        db.execute_batch(ddl).unwrap();
    }
    setup(&db);
    post(&db, 10);
    db.execute_batch(
        "UPDATE external_apply_rule SET enabled=1,search_id=1,resume_id=2,
        name='Example Candidate',email='sample@example.org'",
    )
    .unwrap();
    db.execute_batch(
        "INSERT INTO vacancy(id,title,company) VALUES(1,'Role','Company');
         INSERT INTO story(id,title,action,result) VALUES(2,'Evidence','Built','Ready');
         INSERT INTO vacancy_search(provider,input,interval_minutes,result_limit,enabled,next_at,filter)
         VALUES('lever','acme',30,20,1,0,'Backend');"
    ).unwrap();
    let before = store::report(&mut db, 1).unwrap();
    // Force a failure after replacing the search and restoring its queue.
    db.execute_batch("CREATE TABLE vacancy_inbox_v26(id INTEGER)")
        .unwrap();
    drop(db);
    assert!(store::open(&path).is_err());
    let db = Connection::open(&path).unwrap();
    assert_eq!(
        db.query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))
            .unwrap(),
        26
    );
    db.execute_batch("DROP TABLE vacancy_inbox_v26").unwrap();
    drop(db);

    for _ in 0..2 {
        let mut db = store::open(&path).unwrap();
        assert_eq!(store::report(&mut db, 1).unwrap(), before);
        assert_eq!(load(&db).unwrap().search_ids, [1]);
        assert!(next(&mut db).unwrap().is_none());
        assert_eq!(store::vacancy_searches::inbox(&db, 1).unwrap().len(), 1);
        assert_eq!(
            store::scheduled_sources::get(&db, store::scheduled_sources::Provider::Lever, 2)
                .unwrap()
                .filter,
            "Backend"
        );
    }
    let mut db = store::open(&path).unwrap();
    let mut rule = load(&db).unwrap();
    assert!(!rule.enabled);
    rule.enabled = true;
    rule.letter_provider = Some(crate::ai::Provider::Ollama);
    save(&mut db, &rule).unwrap();
    post(&db, 11);
    assert!(next(&mut db).unwrap().is_some());
}

#[test]
fn only_reviewed_profile_contacts_can_enable_an_application_and_changes_are_rechecked() {
    let mut db = store::open(Path::new(":memory:")).unwrap();
    let rule = setup(&db);
    let old = contacts(&db).unwrap().unwrap();
    assert_eq!(old.name, "Example Candidate");
    db.execute_batch(r#"UPDATE profile SET details='{"contacts":[{"kind":"email","value":"first@example.org"},{"kind":"email","primary":true,"value":"new+jobs@example.org"}]}'"#).unwrap();
    assert!(super::save(&mut db, &rule, &old).is_err());
    assert!(!load(&db).unwrap().enabled);
    save(&mut db, &rule).unwrap();
    post(&db, 51);
    let work = next(&mut db).unwrap().unwrap();
    assert_eq!(work.contacts.email, "new+jobs@example.org");
    db.execute("UPDATE profile SET name='New'", []).unwrap();
    assert!(!reserve(&mut db, &work, TARGET).unwrap());
    post(&db, 52);
    assert_eq!(next(&mut db).unwrap().unwrap().contacts.name, "New");
    for bad in [
        "mailto:me@example.org",
        "me@example.org/path",
        "me@example..org",
        "me@-example.org",
        "",
    ] {
        db.execute(
            "UPDATE profile SET details=json_set(details,'$.contacts[1].value',?1)",
            [bad],
        )
        .unwrap();
        assert!(contacts(&db).unwrap().is_none());
        assert!(super::save(&mut db, &rule, &old).is_err());
    }
    post(&db, 53);
    assert!(next(&mut db).unwrap().is_none());
    assert!(!load(&db).unwrap().enabled);
}

#[test]
fn filters_persist_and_reject_before_website_lookup_without_using_quota() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("filters.db");
    let mut db = store::open(&path).unwrap();
    let mut rule = setup(&db);
    rule.filters.key_skills.push("Rust".into());
    save(&mut db, &rule).unwrap();
    rule.filters.min_match = 101;
    assert!(save(&mut db, &rule).is_err());
    post(&db, 60);
    drop(db);
    let mut db = store::open(&path).unwrap();
    let saved = load(&db).unwrap();
    assert_eq!(saved.filters.min_match, 0);
    assert_eq!(saved.filters.key_skills, ["Rust"]);
    assert!(next(&mut db).unwrap().is_none());
    assert!(history(&db).unwrap()[0].message.contains("Rust"));
    assert!(quota_available(&db, 1, 0).unwrap());
}

#[test]
fn waiting_for_ai_does_not_spend_quota_or_exhaust_retries() {
    let mut db = store::open(Path::new(":memory:")).unwrap();
    let rule = setup(&db);
    save(&mut db, &rule).unwrap();
    post(&db, 70);
    for _ in 0..5 {
        let work = next(&mut db).unwrap().unwrap();
        assert_eq!(work.attempt, 1);
        wait_for_settings(&db, &work).unwrap();
        assert!(next(&mut db).unwrap().is_none());
        db.execute("UPDATE external_apply_job SET next_at=0", [])
            .unwrap();
    }
    let work = next(&mut db).unwrap().unwrap();
    assert_eq!(
        prepare_letter(&mut db, &work, TARGET, &work.draft)
            .unwrap()
            .profile
            .role,
        "Engineer"
    );
    assert!(quota_available(&db, 1, 0).unwrap());
    user_pause(&mut db).unwrap();
    assert!(prepare_letter(&mut db, &work, TARGET, &work.draft).is_err());
    assert!(!reserve(&mut db, &work, TARGET).unwrap());
}

#[test]
fn website_uses_the_full_description_only_for_confirmed_case_sharing() {
    for include_cases in [false, true] {
        let mut db = store::open(Path::new(":memory:")).unwrap();
        let mut rule = setup(&db);
        rule.filters.include_cases = include_cases;
        save(&mut db, &rule).unwrap();
        store::save_story(
            &mut db,
            store::Story {
                id: None,
                title: "API".into(),
                action: "Built a service".into(),
                result: "Improved latency".into(),
                skills: vec!["Rust".into()],
            },
        )
        .unwrap();
        post(&db, 80);
        let work = next(&mut db).unwrap().unwrap();
        assert_eq!(work.rule.filters.include_cases, include_cases);
        let mut vacancy = work.draft.clone();
        vacancy.description = "Rust engineer".into();
        let candidate = prepare_letter(&mut db, &work, TARGET, &vacancy).unwrap();
        assert!(candidate.is_current(&mut db, &vacancy).unwrap());
        db.execute("UPDATE story SET result='Corrected'", [])
            .unwrap();
        assert_eq!(
            candidate.is_current(&mut db, &vacancy).unwrap(),
            !include_cases
        );
        assert!(quota_available(&db, 1, 0).unwrap());
    }
}
