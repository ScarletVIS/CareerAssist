use super::*;
use crate::store::{open, report};
use serde_json::{Value, json};
use std::path::Path;

fn database() -> Connection {
    open(Path::new(":memory:")).unwrap()
}

fn example() -> Value {
    json!({
        "version": 1,
        "skills": [{"id": 10, "name":"Rust"}, {"id": 90, "name":"Сети"}, {"id": 130, "name":"SQL"}],
        "vacancies": [{"id":7, "title":"Platform", "company":"Demo", "skillIds":[10,130]}],
        "cases": [{"id":8, "title":"Migration", "action":"Measured", "result":"Faster", "skillIds":[10]}],
        "profile": {"name":"Demo","role":"Engineer","location":"","workFormat":"","summary":"Example profile","skills":["SQL"]},
        "applications": [{"vacancyId":7,"status":"interview","nextAction":"Prepare example"}]
    })
}

#[test]
fn round_trip_preserves_ids_links_unused_skills_profile_and_tracker() {
    let mut source = database();
    let counts = restore(&mut source, &example().to_string()).unwrap();
    assert_eq!(
        counts,
        Summary {
            vacancies: 1,
            cases: 1,
            experience: 0,
            skills: 3,
            applications: 1,
            documents: 0
        }
    );
    let snapshot = export(&mut source).unwrap();
    let report_before = report(&mut source, 7).unwrap();
    let data: Value = serde_json::from_str(&snapshot).unwrap();
    assert_eq!(data["version"], VERSION);
    let mut expected = example();
    let added = data["vacancies"][0]["addedAt"].as_i64().unwrap();
    assert!(added > 0);
    expected["vacancies"][0]["addedAt"] = json!(added);
    for key in ["skills", "vacancies", "cases", "profile", "applications"] {
        assert_eq!(data[key], expected[key], "{key}");
    }
    assert_eq!(inspect(&snapshot).unwrap(), counts);
    let mut dest = database();
    restore(&mut dest, &snapshot).unwrap();
    assert_eq!(export(&mut dest).unwrap(), snapshot);
    assert_eq!(report(&mut dest, 7).unwrap(), report_before);
}

#[test]
fn empty_library_and_copy_without_workspace_fields_can_be_restored() {
    let mut db = database();
    let empty_copy = export(&mut db).unwrap();
    restore(&mut db, &example().to_string()).unwrap();
    let mut legacy = example();
    legacy.as_object_mut().unwrap().remove("applications");
    legacy.as_object_mut().unwrap().remove("profile");
    restore(&mut db, &legacy.to_string()).unwrap();
    let after: Value = serde_json::from_str(&export(&mut db).unwrap()).unwrap();
    assert_eq!(after["applications"], json!([]));
    assert_eq!(after["profile"]["skills"], json!([]));
    restore(&mut db, &empty_copy).unwrap();
    assert_eq!(export(&mut db).unwrap(), empty_copy);
}

#[test]
fn interview_backup_preserves_answers_and_invalidates_old_revisions() {
    let mut db = database();
    restore(&mut db, &example().to_string()).unwrap();
    let mut old: Value = serde_json::from_str(&export(&mut db).unwrap()).unwrap();
    old["version"] = json!(10);
    let questions = vec![
        interview::Question {
            question: "What did you measure?".into(),
            case_ids: vec![8, 999],
            answer: "I compared time before and after the migration.".into(),
            follow_up: None,
            clarifications: vec![interview::Clarification {
                question: "What did you compare?".into(),
                answer: "Time per operation.".into(),
            }],
            ..Default::default()
        },
        interview::Question {
            kind: interview::QuestionKind::Technical,
            topic: "Transactions".into(),
            question: "What is a dirty read?".into(),
            answer: "Reading uncommitted changes.".into(),
            reference_answer: "The other transaction could still roll back.".into(),
            ..Default::default()
        },
    ];
    let original = interview::save(&mut db, 7, None, questions.clone()).unwrap();
    let snapshot = export(&mut db).unwrap();
    let json: Value = serde_json::from_str(&snapshot).unwrap();
    assert_eq!(json["interviewPreparations"][0]["vacancyId"], 7);
    let stored = &json["interviewPreparations"][0]["questions"];
    assert!(stored[0].get("kind").is_none());
    assert_eq!(stored[1]["kind"], "technical");
    assert_eq!(stored[1]["referenceAnswer"], questions[1].reference_answer);
    assert!(json["interviewPreparations"][0].get("revision").is_none());

    restore(&mut db, &snapshot).unwrap();
    let restored = interview::get(&db, 7).unwrap().unwrap();
    assert_eq!(restored.questions, questions);
    assert_ne!(restored.revision, original.revision);
    assert!(interview::save(&mut db, 7, Some(&original.revision), questions).is_err());
    assert_eq!(export(&mut db).unwrap(), snapshot);

    let mut invalid = json;
    invalid["interviewPreparations"][0]["vacancyId"] = json!(7_000);
    assert!(restore(&mut db, &invalid.to_string()).is_err());
    assert_eq!(export(&mut db).unwrap(), snapshot);
    restore(&mut db, &old.to_string()).unwrap();
    assert_eq!(interview::get(&db, 7).unwrap(), None);
}

#[test]
fn screening_backup_preserves_transcript_and_analysis_and_accepts_v12() {
    let mut db = database();
    restore(&mut db, &example().to_string()).unwrap();
    let mut old: Value = serde_json::from_str(&export(&mut db).unwrap()).unwrap();
    old["version"] = json!(12);
    let transcript = "HR: Please send your portfolio by Thursday.";
    let analysis = json!({
        "summary": "HR asked for a portfolio.",
        "questions": [],
        "agreements": [],
        "improvements": [],
        "nextSteps": ["Send the portfolio by Thursday."],
    });
    let source = screening::begin_analysis(&mut db, 7, None).unwrap();
    let original = screening::finish_analysis(
        &mut db,
        7,
        None,
        transcript,
        &source,
        serde_json::from_value(analysis.clone()).unwrap(),
    )
    .unwrap();
    let snapshot = export(&mut db).unwrap();
    let json: Value = serde_json::from_str(&snapshot).unwrap();
    assert_eq!(
        json["interviewScreenings"],
        json!([{
            "vacancyId": 7,
            "transcript": transcript,
            "analysis": analysis,
        }])
    );
    restore(&mut db, &snapshot).unwrap();
    assert_ne!(
        screening::get(&db, 7).unwrap().unwrap().revision,
        original.revision
    );
    assert!(screening::save(&mut db, 7, Some(&original.revision), transcript).is_err());
    assert_eq!(export(&mut db).unwrap(), snapshot);

    let mut invalid = json;
    invalid["interviewScreenings"][0]["vacancyId"] = json!(99);
    assert!(restore(&mut db, &invalid.to_string()).is_err());
    assert_eq!(export(&mut db).unwrap(), snapshot);
    restore(&mut db, &old.to_string()).unwrap();
    assert_eq!(screening::get(&db, 7).unwrap(), None);
}

#[test]
fn restore_from_another_connection_invalidates_in_flight_first_screening_analysis() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("screening.sqlite3");
    let mut analysis_db = open(&path).unwrap();
    let mut other_db = open(&path).unwrap();
    let backup = example().to_string();
    restore(&mut other_db, &backup).unwrap();
    let source = screening::begin_analysis(&mut analysis_db, 7, None).unwrap();
    restore(&mut other_db, &backup).unwrap();
    let result = json!({
        "summary": "They discussed Rust services.",
        "questions": [],
        "agreements": [],
        "improvements": [],
        "nextSteps": [],
    });
    let transcript = "HR: Have you used Rust for services?";
    let error = screening::finish_analysis(
        &mut analysis_db,
        7,
        None,
        transcript,
        &source,
        serde_json::from_value(result.clone()).unwrap(),
    )
    .unwrap_err();
    assert!(error.to_string().contains("local collection has changed"));
    assert_eq!(screening::get(&analysis_db, 7).unwrap(), None);

    let new_source = screening::begin_analysis(&mut analysis_db, 7, None).unwrap();
    other_db
        .execute(
            "UPDATE application SET next_action='Send portfolio' WHERE vacancy_id=7",
            [],
        )
        .unwrap();
    screening::finish_analysis(
        &mut analysis_db,
        7,
        None,
        transcript,
        &new_source,
        serde_json::from_value(result).unwrap(),
    )
    .unwrap();
    assert_eq!(
        workspace::list_applications(&other_db).unwrap()[0].next_action,
        "Send portfolio"
    );
}

#[test]
fn inbox_and_reply_marks_round_trip_and_reject_dangling_applications() {
    let mut db = database();
    restore(&mut db, &example().to_string()).unwrap();
    let mut legacy: Value = serde_json::from_str(&export(&mut db).unwrap()).unwrap();
    legacy["version"] = json!(11);
    db.execute_batch(
        "INSERT INTO vacancy_inbox(vacancy_id,provider,status) VALUES (7,'linkedin','favorite');
         INSERT INTO application_reply(vacancy_id,received_at) VALUES (7,42);",
    )
    .unwrap();
    let saved = export(&mut db).unwrap();
    let mut invalid: Value = serde_json::from_str(&saved).unwrap();
    invalid["applicationReplies"][0]["vacancyId"] = json!(98);
    assert!(restore(&mut db, &invalid.to_string()).is_err());
    assert_eq!(export(&mut db).unwrap(), saved);
    let mut target = database();
    restore(&mut target, &saved).unwrap();
    assert_eq!(export(&mut target).unwrap(), saved);
    restore(&mut target, &legacy.to_string()).unwrap();
    assert!(application_replies::list(&target).unwrap().is_empty());
    assert!(vacancy_inbox::snapshot(&target).unwrap().is_empty());
}

#[test]
fn channels_and_repeated_analysis_round_trip_with_the_original_vacancy_id() {
    let mut source = database();
    restore(&mut source, &example().to_string()).unwrap();
    let mut v8: Value = serde_json::from_str(&export(&mut source).unwrap()).unwrap();
    v8["version"] = json!(8);
    vacancy_analysis::save(&mut source, 7, "Use Rust for platform work.", None).unwrap();
    telegram_channels::save(&source, "@example_jobs", 60, "rust", true).unwrap();
    let check = telegram_channels::begin(&source, "example_jobs", 1000, false)
        .unwrap()
        .unwrap();
    let post = intake::Draft {
        title: "Rust engineer".into(),
        company: String::new(),
        skills: Vec::new(),
        description: "Maintain the Rust release tools used by the platform team.".into(),
        url: "https://t.me/example_jobs/40".into(),
        application_url: None,
        published_at: None,
        metadata: None,
    };
    telegram_channels::complete(&mut source, &check, 1001, Ok(std::slice::from_ref(&post)))
        .unwrap();
    let backup = export(&mut source).unwrap();

    let mut dest = database();
    restore(&mut dest, &backup).unwrap();
    assert_eq!(export(&mut dest).unwrap(), backup);
    assert_eq!(
        vacancy_analysis::get(&dest, 7).unwrap().as_deref(),
        Some("Use Rust for platform work.")
    );
    assert_eq!(
        telegram_channels::pending(&dest, "example_jobs").unwrap(),
        [post]
    );
    restore(&mut dest, &v8.to_string()).unwrap();
    assert!(vacancy_analysis::get(&dest, 7).unwrap().is_none());
    assert!(telegram_channels::list(&dest).unwrap().is_empty());
}

#[test]
fn telegram_schedule_round_trip_preserves_stop_and_retry_state_and_accepts_v9() {
    use crate::store::scheduled_sources::{self as scheduled, Mode, Provider, Settings};

    let mut source = database();
    let channel = scheduled::save(
        &mut source,
        &Settings {
            id: None,
            provider: Provider::Telegram,
            linkedin_mode: None,
            name: "Rust vacancies".into(),
            query: "https://t.me/example_jobs".into(),
            filter: "Rust".into(),
            interval: 60,
            limit: 7,
        },
        1000,
    )
    .unwrap();
    let check = telegram_channels::begin(&source, "example_jobs", 1000, false)
        .unwrap()
        .unwrap();
    let post = intake::Draft {
        title: "Rust engineer".into(),
        company: String::new(),
        skills: Vec::new(),
        description: "Maintain the Rust release tools used by the platform team.".into(),
        url: "https://t.me/example_jobs/40".into(),
        application_url: None,
        published_at: None,
        metadata: None,
    };
    telegram_channels::complete(&mut source, &check, 1001, Ok(std::slice::from_ref(&post)))
        .unwrap();
    telegram_channels::mark_schedule_attempt(&source, &check, &post.url, 1002).unwrap();
    scheduled::record(
        &source,
        Provider::Telegram,
        channel.id,
        1003,
        Some(3),
        2,
        None,
    )
    .unwrap();
    scheduled::set_mode(&source, Provider::Telegram, channel.id, Mode::Stopped, 1004).unwrap();
    let backup = export(&mut source).unwrap();

    let mut target = database();
    restore(&mut target, &backup).unwrap();
    assert_eq!(export(&mut target).unwrap(), backup);
    let restored = scheduled::list(&target).unwrap().remove(0);
    assert_eq!(restored.name, "Rust vacancies");
    assert_eq!(restored.mode, Mode::Stopped);
    assert_eq!(restored.limit, 7);
    assert_eq!(
        (restored.last_run, restored.last_added),
        (Some(1003), Some(2))
    );

    let mut invalid: Value = serde_json::from_str(&backup).unwrap();
    invalid["telegramChannels"]["channels"][0]["schedule"]["resultLimit"] = json!(101);
    assert!(restore(&mut target, &invalid.to_string()).is_err());
    assert_eq!(export(&mut target).unwrap(), backup);

    let mut legacy: Value = serde_json::from_str(&backup).unwrap();
    legacy["version"] = json!(9);
    let channel = &mut legacy["telegramChannels"]["channels"][0];
    channel.as_object_mut().unwrap().remove("schedule");
    channel["posts"][0]
        .as_object_mut()
        .unwrap()
        .remove("attemptedAt");
    restore(&mut target, &legacy.to_string()).unwrap();
    let restored = scheduled::list(&target).unwrap().remove(0);
    assert_eq!(restored.mode, Mode::Paused);
    assert_eq!(restored.limit, 100);
    assert_eq!(restored.last_run, Some(1001));
    assert_eq!(
        telegram_channels::pending(&target, "example_jobs").unwrap(),
        [post]
    );
}

#[test]
fn invalid_json_references_and_versions_leave_data_untouched() {
    let mut db = database();
    restore(&mut db, &example().to_string()).unwrap();
    let before = export(&mut db).unwrap();
    for (pointer, replacement) in [
        ("/version", json!(VERSION + 1)),
        ("/skills/1/id", json!(10)),
        ("/cases/0/id", json!(9_007_199_254_740_993_i64)),
        ("/skills/1/name", json!("RUST")),
        ("/cases/0/skillIds", json!([11])),
        ("/vacancies/0/skillIds", json!([10, 10])),
        ("/vacancies/0/title", json!(" ")),
        ("/profile/skills", json!(["unknown"])),
        ("/applications/0/vacancyId", json!(11)),
        ("/applications/0/status", json!("invalid")),
    ] {
        let mut data = example();
        *data.pointer_mut(pointer).unwrap() = replacement;
        let input = data.to_string();
        assert!(inspect(&input).is_err(), "{pointer}");
        assert!(restore(&mut db, &input).is_err(), "{pointer}");
    }
    for input in ["", "{", "null", "{}"] {
        assert!(inspect(input).is_err());
        assert!(restore(&mut db, input).is_err());
    }
    assert_eq!(export(&mut db).unwrap(), before);
}

#[test]
fn write_failure_rolls_back_replacement() {
    let mut db = database();
    restore(&mut db, &example().to_string()).unwrap();
    let before = export(&mut db).unwrap();
    db.execute_batch("CREATE TRIGGER fail_restore BEFORE INSERT ON story BEGIN SELECT RAISE(ABORT, 'simulated write failure'); END").unwrap();
    let mut replacement = example();
    replacement["vacancies"][0]["title"] = json!("Changed");
    assert!(restore(&mut db, &replacement.to_string()).is_err());
    assert_eq!(export(&mut db).unwrap(), before);
}

#[test]
fn phase_two_backup_preserves_sent_text_deadline_history_and_fit() {
    let mut db = database();
    restore(&mut db, &example().to_string()).unwrap();
    workspace::save_tracked_application(
        &mut db,
        Application {
            vacancy_id: 7,
            status: workspace::Status::Interview,
            next_action: "Meet team".into(),
        },
        Some("2020-02-29".into()),
        None,
    )
    .unwrap();
    let version = documents::save(
        &mut db,
        serde_json::from_value(json!({
            "vacancyId":7, "kind":"resume", "body":"Measured the outcome", "caseIds":[8]
        }))
        .unwrap(),
    )
    .unwrap();
    documents::mark_sent(&mut db, 7, version.id).unwrap();
    db.execute("UPDATE story SET title='Revised example' WHERE id=8", [])
        .unwrap();
    fit::save(
        &db,
        None,
        &serde_json::from_value(json!({"months":36})).unwrap(),
    )
    .unwrap();
    fit::save(
        &db,
        Some(7),
        &serde_json::from_value(json!({"months":48})).unwrap(),
    )
    .unwrap();
    let snapshot = export(&mut db).unwrap();
    let raw: Value = serde_json::from_str(&snapshot).unwrap();
    assert_eq!(raw["documents"][0]["sources"][0]["title"], "Migration");
    assert!(raw["documents"][0]["sentAt"].is_number());
    assert_eq!(raw["tracker"]["events"].as_array().unwrap().len(), 1);
    assert_eq!(raw["fit"]["vacancies"][0]["conditions"]["months"], 48);

    restore(&mut db, &example().to_string()).unwrap();
    assert_eq!(inspect(&export(&mut db).unwrap()).unwrap().documents, 0);
    assert_eq!(super::super::due_counts(&db).unwrap().overdue, 0);
    restore(&mut db, &snapshot).unwrap();
    assert_eq!(super::super::due_counts(&db).unwrap().overdue, 1);
    assert_eq!(export(&mut db).unwrap(), snapshot);
    for path in [
        "/documents/0/sources/0/id",
        "/tracker/events/0/vacancyId",
        "/fit/vacancies/0/vacancyId",
    ] {
        let mut bad = raw.clone();
        *bad.pointer_mut(path).unwrap() = json!(999);
        assert!(inspect(&bad.to_string()).is_err(), "{path}");
        assert!(restore(&mut db, &bad.to_string()).is_err(), "{path}");
    }
    let mut incomplete = raw;
    incomplete.as_object_mut().unwrap().remove("documents");
    assert!(restore(&mut db, &incomplete.to_string()).is_err());
    assert_eq!(export(&mut db).unwrap(), snapshot);
}

#[test]
fn v4_restores_imported_vacancy_without_skills_and_replaces_new_experience() {
    let mut db = database();
    let draft = serde_json::from_value(json!({
        "title":"Analyst", "company":"Sample", "skills":[], "description":"Research",
        "url":"https://example.org/job"
    }))
    .unwrap();
    intake::save(&mut db, &draft).unwrap();
    let mut old: Value = serde_json::from_str(&export(&mut db).unwrap()).unwrap();
    old["version"] = json!(4);
    old.as_object_mut().unwrap().remove("publicationHistory");
    old.as_object_mut().unwrap().remove("experience");

    experience::save(
        &mut db,
        serde_json::from_value(json!({
            "kind":"project", "title":"Example project", "skills":["SQL"]
        }))
        .unwrap(),
    )
    .unwrap();
    assert_eq!(inspect(&export(&mut db).unwrap()).unwrap().experience, 1);
    let restored = restore(&mut db, &old.to_string()).unwrap();
    assert_eq!((restored.vacancies, restored.experience), (1, 0));
    let upgraded: Value = serde_json::from_str(&export(&mut db).unwrap()).unwrap();
    assert_eq!(upgraded["intakeSources"], old["intakeSources"]);
    assert_eq!(upgraded["experience"]["entries"], json!([]));
}
