use super::*;
use crate::store::{self, backup, telegram_channels as channels, workspace};
use std::path::Path;

const ACCOUNT: &str = "42111";
const TARGET: &str = "RecruiterExample";

fn save(db: &mut Connection, rule: &Rule, account_id: &str) -> Result<()> {
    let expected = revision(db)?;
    super::save(db, rule, account_id, &expected)
}

#[test]
fn account_check_cannot_overwrite_a_pause_newer_rule_or_restored_collection() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("profile.db");
    let mut db = store::open(&path).unwrap();
    let mut other = store::open(&path).unwrap();
    let mut rule = settings(&db);
    let before_pause = revision(&db).unwrap();
    pause(&mut other).unwrap();
    assert!(super::save(&mut db, &rule, ACCOUNT, &before_pause).is_err());
    assert!(!load(&db).unwrap().enabled);

    let before_save = revision(&db).unwrap();
    save(&mut other, &rule, ACCOUNT).unwrap();
    rule.letter_provider = Some(crate::ai::Provider::Claude);
    assert!(super::save(&mut db, &rule, ACCOUNT, &before_save).is_err());
    assert_eq!(
        load(&db).unwrap().letter_provider,
        Some(crate::ai::Provider::Ollama)
    );

    let before_restore = revision(&db).unwrap();
    let portable = backup::export(&mut other).unwrap();
    backup::restore(&mut other, &portable).unwrap();
    let after_restore = revision(&db).unwrap();
    assert_ne!(before_restore.collection, after_restore.collection);
    assert!(super::save(&mut db, &rule, ACCOUNT, &before_restore).is_err());
    assert!(!load(&db).unwrap().enabled);
    // Even matching rule counters on two different collections do not grant consent.
    let wrong_collection = Revision {
        rule: after_restore.rule,
        ..before_restore
    };
    assert!(super::save(&mut db, &rule, ACCOUNT, &wrong_collection).is_err());
}

fn settings(db: &Connection) -> Rule {
    db.execute("UPDATE profile SET role='Engineer'", [])
        .unwrap();
    channels::save(db, "fixture_jobs", 10, "Rust", true).unwrap();
    db.execute(
        "INSERT INTO document_version(id,kind,body) VALUES(1,'resume','Fixture résumé')",
        [],
    )
    .unwrap();
    Rule {
        enabled: true,
        channel_ids: vec![1],
        resume_id: 1,
        daily_limit: 1,
        interval_minutes: 0,
        require_confirmation: false,
        letter_provider: Some(crate::ai::Provider::Ollama),
        filters: Filters::default(),
    }
}
fn receive(db: &mut Connection, id: u32, body: &str) {
    receive_from(db, "fixture_jobs", id, body);
}

fn receive_from(db: &mut Connection, channel: &str, id: u32, body: &str) {
    let check = channels::begin(db, channel, 100, true).unwrap().unwrap();
    let draft = intake::Draft {
        url: format!("https://t.me/{channel}/{id}"),
        title: format!("Job {id}"),
        company: String::new(),
        description: body.into(),
        skills: vec![],
        application_url: None,
        published_at: None,
        metadata: None,
    };
    channels::complete(db, &check, 101, Ok(&[draft])).unwrap();
}

#[test]
fn filtered_new_posts_only_and_confirmed_resume_survives_backup() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("profile.db");
    let mut db = store::open(&path).unwrap();
    let rule = settings(&db);
    receive(&mut db, 10, "Rust, old opportunity");
    save(&mut db, &rule, ACCOUNT).unwrap();
    receive(&mut db, 11, "Unrelated role");
    assert!(next(&mut db).unwrap().is_none());
    receive(&mut db, 12, "Rust role, applications to @RecruiterExample");
    let work = next(&mut db).unwrap().unwrap();
    assert!(work.post_url.ends_with("/12"));
    assert_eq!(work.account_id, ACCOUNT);
    assert_eq!(work.resume, "Fixture résumé");
    assert!(reserve(&mut db, &work, TARGET).unwrap());
    assert!(!reserve(&mut db, &work, TARGET).unwrap());
    receive(&mut db, 13, "Rust next job");
    drop(db);
    let mut db = store::open(&path).unwrap();
    assert!(next(&mut db).unwrap().is_none());
    finish(&mut db, &work, &Delivery::Sent).unwrap();
    finish(&mut db, &work, &Delivery::Sent).unwrap();
    let applications = workspace::list_applications(&db).unwrap();
    assert_eq!(applications.len(), 1);
    assert_eq!(applications[0].status, workspace::Status::Applied);
    let card = store::vacancy_cards::list(&mut db, Some(applications[0].vacancy_id)).unwrap();
    assert!(card[0].applied);
    assert!(workspace::tracker_blocks_source(&db, &work.post_url).unwrap());
    let sent = documents::list(&db, Some(applications[0].vacancy_id)).unwrap();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].body, "Fixture résumé");
    assert!(sent[0].sent_at.is_some());
    let last = history(&db).unwrap().remove(0);
    assert_eq!(last.status, "sent");
    assert_eq!(last.recipient, "recruiterexample");
    db.execute(
        "UPDATE telegram_apply_job SET attempted_at=unixepoch('now','-2 days') WHERE status='sent'",
        [],
    )
    .unwrap();
    let next_day = next(&mut db).unwrap().unwrap();
    let portable = backup::export(&mut db).unwrap();
    assert!(!portable.contains(ACCOUNT));
    backup::restore(&mut db, &portable).unwrap();
    assert!(!load(&db).unwrap().enabled);
    assert!(load(&db).unwrap().channel_ids.is_empty());
    assert!(!reserve(&mut db, &next_day, TARGET).unwrap());
    assert_eq!(documents::sent_versions(&db).unwrap().len(), 1);
}

#[test]
fn paused_or_edited_rules_and_skipped_or_manually_applied_jobs_never_send() {
    let mut db = store::open(Path::new(":memory:")).unwrap();
    let mut rule = settings(&db);
    save(&mut db, &rule, ACCOUNT).unwrap();
    receive(&mut db, 20, "Rust first");
    let first = next(&mut db).unwrap().unwrap();
    channels::save(&db, "fixture_jobs", 10, "next", true).unwrap();
    assert!(!reserve(&mut db, &first, TARGET).unwrap());
    receive(&mut db, 21, "next role");
    let work = next(&mut db).unwrap().unwrap();
    let check = channels::begin(&db, "fixture_jobs", 110, true)
        .unwrap()
        .unwrap();
    channels::finish_post(&mut db, &check, &work.draft(), None).unwrap();
    assert!(!reserve(&mut db, &work, TARGET).unwrap());
    assert_eq!(history(&db).unwrap()[0].status, "skipped");
    receive(&mut db, 22, "next role some");
    let work = next(&mut db).unwrap().unwrap();
    let vacancy_id = intake::save(&mut db, &work.draft()).unwrap().id;
    workspace::save_application(
        &mut db,
        workspace::Application {
            vacancy_id,
            status: workspace::Status::Applied,
            next_action: "".into(),
        },
    )
    .unwrap();
    assert!(!reserve(&mut db, &work, TARGET).unwrap());
    receive(&mut db, 23, "next different");
    let work = next(&mut db).unwrap().unwrap();
    rule.letter_provider = Some(crate::ai::Provider::Codex);
    save(&mut db, &rule, ACCOUNT).unwrap();
    assert!(!reserve(&mut db, &work, TARGET).unwrap());
    pause(&mut db).unwrap();
    assert!(next(&mut db).unwrap().is_none());
    save(&mut db, &rule, ACCOUNT).unwrap();
    assert!(next(&mut db).unwrap().is_none());
}

#[test]
fn ambiguous_delivery_blocks_reposts_and_a_provider_limit_pauses_the_account() {
    let mut db = store::open(Path::new(":memory:")).unwrap();
    let mut rule = settings(&db);
    rule.daily_limit = 10;
    save(&mut db, &rule, ACCOUNT).unwrap();
    receive(&mut db, 30, "Rust developer. Apply to @RecruiterExample");
    let work = next(&mut db).unwrap().unwrap();
    assert!(reserve(&mut db, &work, TARGET).unwrap());
    finish(
        &mut db,
        &work,
        &Delivery::Uncertain("Lost acknowledgement".into()),
    )
    .unwrap();
    receive(&mut db, 31, "rust Developer. APPLY   TO @recruiterexample");
    let copy = next(&mut db).unwrap().unwrap();
    assert!(!reserve(&mut db, &copy, "@RecruiterExample").unwrap());
    receive(&mut db, 32, "Rust other position");
    let other = next(&mut db).unwrap().unwrap();
    assert!(reserve(&mut db, &other, TARGET).unwrap());
    finish(
        &mut db,
        &other,
        &Delivery::Pause("Telegram rate limit".into()),
    )
    .unwrap();
    assert!(!load(&db).unwrap().enabled);
    assert_eq!(history(&db).unwrap()[0].status, "paused");
    assert!(next(&mut db).unwrap().is_none());
    assert!(documents::sent_versions(&db).unwrap().is_empty());
}

#[test]
fn tracker_failure_after_send_never_releases_the_reservation() {
    let mut db = store::open(Path::new(":memory:")).unwrap();
    let rule = settings(&db);
    save(&mut db, &rule, ACCOUNT).unwrap();
    receive(&mut db, 33, "Rust role");
    let work = next(&mut db).unwrap().unwrap();
    assert!(reserve(&mut db, &work, TARGET).unwrap());
    db.execute_batch("CREATE TRIGGER fail_sent BEFORE INSERT ON document_version BEGIN SELECT RAISE(ABORT,'test'); END;").unwrap();
    assert!(finish(&mut db, &work, &Delivery::Sent).is_err());
    assert_eq!(history(&db).unwrap()[0].status, "pending");
    assert!(workspace::list_applications(&db).unwrap().is_empty());
    assert!(!reserve(&mut db, &work, TARGET).unwrap());
}

#[test]
fn v23_migration_preserves_collection_and_enables_no_telegram_rule() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("profile.db");
    let mut db = store::open_v20_fixture(&path);
    db.execute_batch(include_str!("../../schema-v21.sql"))
        .unwrap();
    db.execute_batch(include_str!("../../schema-v22.sql"))
        .unwrap();
    db.execute_batch(include_str!("../../schema-v23.sql"))
        .unwrap();
    db.execute_batch(
        "INSERT INTO vacancy(id,title,company) VALUES(1,'Test engineer','Acme');
        INSERT INTO story(id,title,action,result) VALUES(1,'Fixture','Built','Shipped');
        UPDATE external_apply_rule SET daily_limit=42;",
    )
    .unwrap();
    let report = store::report(&mut db, 1).unwrap();
    drop(db);
    let mut db = store::open(&path).unwrap();
    assert_eq!(store::report(&mut db, 1).unwrap(), report);
    assert_eq!(
        super::super::external_apply::load(&db).unwrap().daily_limit,
        42
    );
    assert!(!load(&db).unwrap().enabled);
}

#[test]
fn exclusions_block_a_telegram_submission_before_reserving_quota() {
    let mut db = store::open(Path::new(":memory:")).unwrap();
    let mut rule = settings(&db);
    rule.interval_minutes = 60;
    rule.filters.key_skills.push("Rust".into());
    rule.filters.exclude.push("Junior".into());
    save(&mut db, &rule, ACCOUNT).unwrap();
    receive(&mut db, 500, "Junior Rust engineer");
    let work = next(&mut db).unwrap().unwrap();
    assert!(!reserve(&mut db, &work, TARGET).unwrap());
    let entry = history(&db).unwrap().remove(0);
    assert_eq!(entry.status, "skipped");
    assert!(entry.message.contains("Junior"));
    receive(&mut db, 501, "Senior Rust engineer");
    let work = next(&mut db).unwrap().unwrap();
    assert!(reserve(&mut db, &work, TARGET).unwrap());
}

#[test]
fn telegram_interval_between_channels_survives_restart_and_rechecks_before_sending() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("profile.db");
    let mut db = store::open(&path).unwrap();
    let mut rule = settings(&db);
    channels::save(&db, "more_jobs", 10, "", true).unwrap();
    rule.channel_ids.push(2);
    rule.daily_limit = 10;
    rule.interval_minutes = 2 * 24 * 60;
    save(&mut db, &rule, ACCOUNT).unwrap();
    receive(&mut db, 1, "Rust developer");
    receive_from(&mut db, "more_jobs", 2, "Second opening");
    let first = next(&mut db).unwrap().unwrap();
    assert!(reserve(&mut db, &first, TARGET).unwrap());
    assert!(next(&mut db).unwrap().is_none());
    finish(&mut db, &first, &Delivery::Sent).unwrap();
    drop(db);

    let mut db = store::open(&path).unwrap();
    let saved = load(&db).unwrap();
    let mut json = serde_json::to_value(&saved).unwrap();
    assert_eq!(json["intervalMinutes"], rule.interval_minutes);
    json.as_object_mut().unwrap().remove("intervalMinutes");
    assert_eq!(
        serde_json::from_value::<Rule>(json)
            .unwrap()
            .interval_minutes,
        0
    );
    assert!(next(&mut db).unwrap().is_none());
    db.execute(
        "UPDATE telegram_apply_job SET attempted_at=unixepoch('now','-2 days') WHERE status='sent'",
        [],
    )
    .unwrap();
    let second = next(&mut db).unwrap().unwrap();
    assert_eq!(second.channel_id, 2);
    prepare_letter(&mut db, &second, TARGET).unwrap();
    // A competing reservation during letter generation blocks the send even across midnight.
    db.execute(
        "INSERT INTO telegram_apply_job(post_url,channel_id,title,description,status,attempted_at)
         VALUES('https://t.me/fixture_jobs/3',1,'Example','Another job','uncertain',unixepoch('now','-1 day'))",
        [],
    )
    .unwrap();
    assert!(!reserve(&mut db, &second, TARGET).unwrap());
    assert!(prepare_letter(&mut db, &second, TARGET).is_err());
    assert!(next(&mut db).unwrap().is_none());
    rule.interval_minutes = 0;
    save(&mut db, &rule, ACCOUNT).unwrap();
    let ready = next(&mut db).unwrap().unwrap();
    assert_eq!(ready.post_url, second.post_url);
    assert!(reserve(&mut db, &ready, TARGET).unwrap());
}

#[test]
fn telegram_interval_validation_and_failed_save_preserve_queue_until_restore() {
    let mut db = store::open(Path::new(":memory:")).unwrap();
    let mut rule = settings(&db);
    assert_eq!(load(&db).unwrap().interval_minutes, 0);
    rule.interval_minutes = 10_080;
    save(&mut db, &rule, ACCOUNT).unwrap();
    receive(&mut db, 1, "Rust developer");
    let before = revision(&db).unwrap();
    let work = next(&mut db).unwrap().unwrap();
    for invalid in [-1, 10_081] {
        rule.interval_minutes = invalid;
        assert!(save(&mut db, &rule, ACCOUNT).is_err());
    }
    db.execute_batch(
        "CREATE TRIGGER fail_interval BEFORE UPDATE ON telegram_apply_rule
         BEGIN SELECT RAISE(ABORT,'test'); END;",
    )
    .unwrap();
    rule.interval_minutes = 30;
    rule.enabled = false;
    rule.channel_ids.clear();
    assert!(save(&mut db, &rule, ACCOUNT).is_err());
    db.execute_batch("DROP TRIGGER fail_interval").unwrap();
    assert!(revision(&db).unwrap() == before);
    assert_eq!(load(&db).unwrap().interval_minutes, 10_080);
    assert_eq!(next(&mut db).unwrap().unwrap().post_url, work.post_url);
    let portable = backup::export(&mut db).unwrap();
    backup::restore(&mut db, &portable).unwrap();
    assert_eq!(load(&db).unwrap().interval_minutes, 0);
}

#[test]
fn telegram_ai_preparation_checks_filters_and_rechecks_before_sending() {
    let mut db = store::open(Path::new(":memory:")).unwrap();
    let mut rule = settings(&db);
    rule.filters.exclude.push("intern".into());
    save(&mut db, &rule, ACCOUNT).unwrap();
    receive(&mut db, 700, "Rust intern");
    let work = next(&mut db).unwrap().unwrap();
    assert!(prepare_letter(&mut db, &work, TARGET).is_err());
    assert_eq!(history(&db).unwrap()[0].status, "skipped");
    receive(&mut db, 701, "Rust developer");
    let work = next(&mut db).unwrap().unwrap();
    assert_eq!(
        prepare_letter(&mut db, &work, TARGET).unwrap().profile.role,
        "Engineer"
    );
    assert!(next(&mut db).unwrap().is_some());
    pause(&mut db).unwrap();
    assert!(prepare_letter(&mut db, &work, TARGET).is_err());
    assert!(!reserve(&mut db, &work, TARGET).unwrap());
}

#[test]
fn selected_channels_share_quota_and_repost_protection_across_restarts() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("profile.db");
    let mut db = store::open(&path).unwrap();
    let mut rule = settings(&db);
    channels::save(&db, "more_jobs", 10, "", true).unwrap();
    rule.channel_ids.push(2);
    save(&mut db, &rule, ACCOUNT).unwrap();
    receive(&mut db, 1, "Rust developer. Apply to @RecruiterExample");
    receive_from(
        &mut db,
        "more_jobs",
        2,
        "rust Developer. APPLY   TO @recruiterexample",
    );
    receive_from(&mut db, "more_jobs", 3, "Second opening");
    drop(db);

    let mut db = store::open(&path).unwrap();
    let saved = load(&db).unwrap();
    assert!(saved.enabled);
    assert_eq!(saved.channel_ids, [1, 2]);
    assert_eq!(
        serde_json::to_value(&saved).unwrap()["channelIds"],
        serde_json::json!([1, 2])
    );
    let first = next(&mut db).unwrap().unwrap();
    assert_eq!(first.channel_id, 1);
    assert!(reserve(&mut db, &first, TARGET).unwrap());
    finish(&mut db, &first, &Delivery::Uncertain("Timeout".into())).unwrap();
    assert!(next(&mut db).unwrap().is_none());
    rule.daily_limit = 2;
    save(&mut db, &rule, ACCOUNT).unwrap();
    let copy = next(&mut db).unwrap().unwrap();
    assert_eq!(copy.channel_id, 2);
    assert!(!reserve(&mut db, &copy, TARGET).unwrap());
    let other = next(&mut db).unwrap().unwrap();
    assert!(other.post_url.ends_with("/more_jobs/3"));
    assert!(reserve(&mut db, &other, TARGET).unwrap());
}

#[test]
fn invalid_sets_roll_back_and_removing_a_channel_only_discards_its_queue() {
    let mut db = store::open(Path::new(":memory:")).unwrap();
    let mut rule = settings(&db);
    channels::save(&db, "more_jobs", 10, "", true).unwrap();
    channels::save(&db, "paused_jobs", 10, "", false).unwrap();
    rule.channel_ids.push(2);
    save(&mut db, &rule, ACCOUNT).unwrap();
    receive(&mut db, 1, "Rust first");
    receive_from(&mut db, "more_jobs", 2, "Second");
    let first = next(&mut db).unwrap().unwrap();
    let before = revision(&db).unwrap();
    for invalid in [vec![], vec![1], vec![1, 1], vec![2, 99], vec![1, 3]] {
        rule.channel_ids = invalid;
        assert!(save(&mut db, &rule, ACCOUNT).is_err());
        assert_eq!(load(&db).unwrap().channel_ids, [1, 2]);
        assert!(before == revision(&db).unwrap());
        assert_eq!(next(&mut db).unwrap().unwrap().post_url, first.post_url);
    }
    channels::save(&db, "fixture_jobs", 10, "Rust", false).unwrap();
    rule.channel_ids = vec![2];
    save(&mut db, &rule, ACCOUNT).unwrap();
    assert!(!reserve(&mut db, &first, TARGET).unwrap());
    channels::save(&db, "fixture_jobs", 10, "Rust", true).unwrap();
    assert_eq!(load(&db).unwrap().channel_ids, [1, 2]);
    let second = next(&mut db).unwrap().unwrap();
    assert_eq!(second.channel_id, 2);
    receive(&mut db, 3, "Rust third");
    channels::remove(&db, "more_jobs").unwrap();
    assert!(!reserve(&mut db, &second, TARGET).unwrap());
    let remaining = load(&db).unwrap();
    assert!(remaining.enabled);
    assert_eq!(remaining.channel_ids, [1]);
    assert!(next(&mut db).unwrap().unwrap().post_url.ends_with("/3"));
    channels::remove(&db, "fixture_jobs").unwrap();
    assert!(load(&db).unwrap().enabled);
    assert!(load(&db).unwrap().channel_ids.is_empty());
    assert_eq!(
        db.query_row("SELECT count(*) FROM telegram_apply_job", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
}

#[test]
fn telegram_case_consent_uses_only_visible_requirements_and_detects_edits() {
    let mut db = store::open(Path::new(":memory:")).unwrap();
    let mut rule = settings(&db);
    rule.filters.include_cases = true;
    save(&mut db, &rule, ACCOUNT).unwrap();
    for skill in ["Rust", "Kafka"] {
        store::save_story(
            &mut db,
            store::Story {
                id: None,
                title: skill.into(),
                action: format!("Used {skill}"),
                result: "OK".into(),
                skills: vec![skill.into()],
            },
        )
        .unwrap();
    }
    receive(&mut db, 900, "Rust role ⟨https://example.org/Kafka⟩ @Kafka");
    let work = next(&mut db).unwrap().unwrap();
    let candidate = prepare_letter(&mut db, &work, TARGET).unwrap();
    db.execute("UPDATE story SET result='Updated' WHERE title='Kafka'", [])
        .unwrap();
    assert!(candidate.is_current(&mut db, &work.draft()).unwrap());
    db.execute("UPDATE story SET result='Updated' WHERE title='Rust'", [])
        .unwrap();
    assert!(!candidate.is_current(&mut db, &work.draft()).unwrap());
    assert_eq!(next(&mut db).unwrap().unwrap().post_url, work.post_url);
}

#[test]
fn enabled_without_schedules_picks_up_new_and_resumed_channels_only_while_enabled() {
    let mut db = store::open(Path::new(":memory:")).unwrap();
    let mut rule = settings(&db);
    channels::save(&db, "fixture_jobs", 10, "Rust", false).unwrap();
    rule.channel_ids.clear();
    save(&mut db, &rule, ACCOUNT).unwrap();
    assert!(load(&db).unwrap().enabled);
    assert!(next(&mut db).unwrap().is_none());
    channels::save(&db, "new_jobs", 10, "", true).unwrap();
    let added = db.last_insert_rowid();
    assert!(save(&mut db, &rule, ACCOUNT).is_err());
    assert_eq!(load(&db).unwrap().channel_ids, [added]);
    receive_from(&mut db, "new_jobs", 1, "New job");
    assert_eq!(next(&mut db).unwrap().unwrap().channel_id, added);
    channels::save(&db, "fixture_jobs", 10, "Rust", true).unwrap();
    assert_eq!(load(&db).unwrap().channel_ids, [1, added]);
    pause(&mut db).unwrap();
    channels::save(&db, "later_jobs", 10, "", true).unwrap();
    assert_eq!(load(&db).unwrap().channel_ids, [1, added]);
}

const CAPTION: &str = "I build services.\n\nRust developer\n\nhttps://t.me/fixture_jobs/1";

fn review_rule(db: &mut Connection) -> Rule {
    let mut rule = settings(db);
    rule.require_confirmation = true;
    save(db, &rule, ACCOUNT).unwrap();
    rule
}

fn stage_next(db: &mut Connection) -> String {
    let work = next(db).unwrap().unwrap();
    let username = crate::telegram_apply::recipient_for(&work).unwrap();
    let candidate = prepare_letter(db, &work, &username).unwrap();
    assert!(!reserve(db, &work, &username).unwrap());
    stage_review(db, &work, &username, CAPTION, &candidate).unwrap();
    skip(db, &work, "late failure").unwrap();
    reviews(db)
        .unwrap()
        .into_iter()
        .find(|item| item.url == work.post_url)
        .unwrap()
        .id
}

#[test]
fn review_survives_restart_uses_the_exact_message_and_reserves_once_on_approval() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("profile.db");
    let mut db = store::open(&path).unwrap();
    review_rule(&mut db);
    receive(&mut db, 1, "Rust developer\nApply: @RecruiterExample");
    let id = stage_next(&mut db);
    assert!(history(&db).unwrap().is_empty());
    assert!(next(&mut db).unwrap().is_none());
    drop(db);

    let mut db = store::open(&path).unwrap();
    assert!(load(&db).unwrap().require_confirmation);
    let shown = reviews(&db).unwrap().remove(0);
    assert_eq!(shown.id, id);
    assert_eq!(shown.recipient, "@recruiterexample");
    assert_eq!(shown.message, CAPTION);
    assert_eq!(shown.resume, "Fixture résumé");
    assert!(shown.contacts.contains(ACCOUNT));
    receive(&mut db, 2, "Rust engineer\nApply: @OtherRecruiter");
    let later = stage_next(&mut db);
    let ready = approve(&mut db, &id).unwrap();
    assert_eq!(ready.message, shown.message);
    assert_eq!(ready.work.resume, shown.resume);
    assert_eq!(ready.recipient, "recruiterexample");
    assert_eq!(history(&db).unwrap()[0].status, "pending");
    assert!(approve(&mut db, &id).is_err());
    assert!(decline(&db, &id).is_err());
    assert!(approve(&mut db, &later).is_err());
    assert_eq!(reviews(&db).unwrap()[0].id, later);
    finish(&mut db, &ready.work, &Delivery::Sent).unwrap();
    assert_eq!(workspace::list_applications(&db).unwrap().len(), 1);
    assert!(approve(&mut db, &id).is_err());
    decline(&db, &later).unwrap();
    assert!(approve(&mut db, &later).is_err());
    assert!(reviews(&db).unwrap().is_empty());
    assert!(next(&mut db).unwrap().is_none());
}

#[test]
fn changed_application_inputs_invalidate_the_preview_before_reservation() {
    for change in [
        "UPDATE profile SET role='Updated'",
        "UPDATE document_version SET body='Changed résumé'",
        "UPDATE telegram_apply_rule SET account_id='777'",
        "UPDATE telegram_apply_job SET description='Rust developer'||char(10)||'Apply: @other_recipient'",
        "UPDATE telegram_channel_post SET description='Applications closed'",
        "UPDATE telegram_apply_job SET review_data=json_set(review_data,'$.message','Edited')",
    ] {
        let mut db = store::open(Path::new(":memory:")).unwrap();
        review_rule(&mut db);
        receive(&mut db, 1, "Rust developer\nApply: @RecruiterExample");
        let id = stage_next(&mut db);
        db.execute(change, []).unwrap();
        assert!(edit_review(&mut db, &id, "Fresh text").is_err(), "{change}");
        assert!(approve(&mut db, &id).is_err(), "{change}");
        assert!(reviews(&db).unwrap().is_empty(), "{change}");
        assert_eq!(history(&db).unwrap()[0].status, "skipped", "{change}");
    }
}

#[test]
fn changing_settings_never_turns_a_waiting_preview_into_an_automatic_send() {
    let mut db = store::open(Path::new(":memory:")).unwrap();
    let mut rule = review_rule(&mut db);
    receive(&mut db, 1, "Rust developer\nApply: @RecruiterExample");
    let id = stage_next(&mut db);
    rule.daily_limit = 2;
    save(&mut db, &rule, ACCOUNT).unwrap();
    assert!(approve(&mut db, &id).is_err());
    let refreshed = stage_next(&mut db);
    assert_ne!(id, refreshed);
    receive(&mut db, 2, "Rust engineer\nApply: @SecondRecruiter");
    rule.require_confirmation = false;
    save(&mut db, &rule, ACCOUNT).unwrap();
    assert!(approve(&mut db, &refreshed).is_err());
    assert!(next(&mut db).unwrap().is_none());
    assert!(reviews(&db).unwrap().is_empty());
    receive(&mut db, 3, "Rust analyst\nApply: @ThirdRecruiter");
    assert!(!next(&mut db).unwrap().unwrap().require_confirmation);
}

#[test]
fn review_generation_stops_at_ten_until_a_preview_is_declined_or_its_channel_pauses() {
    let mut db = store::open(Path::new(":memory:")).unwrap();
    review_rule(&mut db);
    for id in 1..=10 {
        receive(
            &mut db,
            id,
            &format!("Rust role {id}\nApply: @RecruiterExample"),
        );
        stage_next(&mut db);
    }
    channels::save(&db, "more_jobs", 10, "", true).unwrap();
    receive_from(
        &mut db,
        "more_jobs",
        11,
        "Another job\nApply: @MoreRecruiter",
    );
    assert_eq!(reviews(&db).unwrap().len(), 10);
    assert!(next(&mut db).unwrap().is_none());
    channels::save(&db, "fixture_jobs", 10, "Rust", false).unwrap();
    assert!(reviews(&db).unwrap().is_empty());
    let id = stage_next(&mut db);
    pause(&mut db).unwrap();
    assert!(approve(&mut db, &id).is_err());
    assert!(reviews(&db).unwrap().is_empty());
}

#[test]
fn edited_telegram_caption_survives_restart_and_only_the_last_id_can_send() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("profile.db");
    let mut db = store::open(&path).unwrap();
    review_rule(&mut db);
    receive(&mut db, 1, "Rust developer\nApply: @RecruiterExample");
    let id = stage_next(&mut db);
    let shown = reviews(&db).unwrap().remove(0);
    assert_eq!((shown.min_length, shown.max_length), (1, 1024));
    assert_eq!(edit_review(&mut db, &id, CAPTION).unwrap(), id);
    let edited = edit_review(&mut db, &id, "Первая правка").unwrap();
    assert_ne!(id, edited);
    assert!(approve(&mut db, &id).is_err());
    assert!(edit_review(&mut db, &id, "Late edit").is_err());
    assert!(decline(&db, &id).is_err());
    let text = "Здравствуйте!\n\nПрикладываю резюме.\nКонтакт: @example";
    let final_id = edit_review(&mut db, &edited, text).unwrap();
    assert_ne!(edited, final_id);
    assert!(next(&mut db).unwrap().is_none());
    assert!(history(&db).unwrap().is_empty());
    drop(db);

    let mut db = store::open(&path).unwrap();
    let saved = reviews(&db).unwrap().remove(0);
    assert_eq!(saved.id, final_id);
    assert_eq!(saved.message, text);
    assert_eq!(saved.resume, shown.resume);
    assert_eq!(saved.recipient, shown.recipient);
    assert_eq!(saved.contacts, shown.contacts);
    assert!(approve(&mut db, &edited).is_err());
    let approved = approve(&mut db, &final_id).unwrap();
    assert_eq!(approved.message, text);
    assert_eq!(approved.recipient, "recruiterexample");
    assert!(edit_review(&mut db, &final_id, "Too late").is_err());
    assert!(approve(&mut db, &final_id).is_err());
}

#[test]
fn telegram_caption_edits_count_utf16_and_reject_invalid_changes_atomically() {
    let mut db = store::open(Path::new(":memory:")).unwrap();
    review_rule(&mut db);
    receive(&mut db, 1, "Rust developer\nApply: @RecruiterExample");
    let id = stage_next(&mut db);
    let limit = "📝".repeat(512);
    for invalid in ["", " \t\n", "One\0two", &format!("{limit}!")] {
        assert!(edit_review(&mut db, &id, invalid).is_err());
        let original = reviews(&db).unwrap().remove(0);
        assert_eq!(original.id, id);
        assert_eq!(original.message, CAPTION);
    }
    let edited = edit_review(&mut db, &id, &limit).unwrap();
    assert_eq!(approve(&mut db, &edited).unwrap().message, limit);
}
