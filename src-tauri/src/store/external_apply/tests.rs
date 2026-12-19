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
        search_id: 1,
        resume_id: 2,
        daily_limit: 1,
        origins: vec!["https://careers.example.org/".into()],
        filters: Filters::default(),
        letter_provider: Some(crate::ai::Provider::Ollama),
    }
}

fn post(db: &Connection, id: i64) {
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
        "INSERT INTO vacancy_search_post(search_id,url,draft) VALUES(1,?1,?2)",
        params![draft.url, serde_json::to_string(&draft).unwrap()],
    )
    .unwrap();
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
    assert!(quota_available(&db, 1).unwrap());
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
        assert_eq!(load(&db).unwrap().search_id, 1);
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
    assert!(quota_available(&db, 1).unwrap());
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
    assert!(quota_available(&db, 1).unwrap());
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
        assert!(quota_available(&db, 1).unwrap());
    }
}
