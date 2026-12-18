use super::*;
use crate::store::{self, Job, Story};
use serde_json::{Value, json};
use std::path::Path;

fn conversation(source: &str) -> Chat {
    serde_json::from_value(json!({
        "source": source,
        "questions": ["What changed?"],
        "clarifications": [{"question": "Which project?", "answer": "Scheduler"}],
        "draft": {"cases": [{"title": "Job scheduling", "action": "Wrote a scheduler"}]},
        "messages": [
            {"role": "user", "text": source},
            {"role": "assistant", "text": "Which project?"},
            {"role": "user", "text": "Scheduler"},
            {"role": "assistant", "text": "What changed?"}
        ],
        "saved": null
    }))
    .unwrap()
}

fn chat_waiting_for_a_job_title(next_question: Option<&str>) -> Chat {
    let mut chat = conversation("I automated tests for the Release Pipeline at Sample Workshop.");
    let title_question = "What was your job title at Sample Workshop?";
    chat.questions = std::iter::once(title_question)
        .chain(next_question)
        .map(str::to_owned)
        .collect();
    chat.clarifications.clear();
    chat.messages.truncate(1);
    chat.messages.push(Message {
        role: Role::Assistant,
        text: title_question.into(),
    });
    chat
}

fn save_sample_workplace(db: &mut Connection, title: &str) {
    cv_import::apply(
        db,
        serde_json::from_value(json!({
            "workplaces": [{"key":"w", "title":title, "company":"Sample Workshop"}]
        }))
        .unwrap(),
    )
    .unwrap();
}

#[test]
fn resolves_the_pending_title_in_place_and_keeps_the_next_question_after_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("careerassist.sqlite3");
    let mut db = store::open(&path).unwrap();
    save_sample_workplace(&mut db, "Platform engineer");
    let next_question = "How did you measure the outcome?";
    let chat = chat_waiting_for_a_job_title(Some(next_question));
    let prior_draft = serde_json::to_value(&chat.draft).unwrap();
    let saved = save(&mut db, None, None, chat).unwrap();
    let advanced = resolve_saved_question(&mut db, saved.id, saved.revision)
        .unwrap()
        .unwrap();
    assert_ne!(advanced.revision, saved.revision);
    assert_eq!(advanced.chats[0].id, saved.id);
    assert_eq!(advanced.chat.questions, [next_question]);
    assert_eq!(
        serde_json::to_value(&advanced.chat.draft).unwrap(),
        prior_draft
    );
    assert_eq!(
        serde_json::to_value(&advanced.chat.clarifications).unwrap(),
        json!([
            {"question":"What was your job title at Sample Workshop?", "answer":"Platform engineer", "fromExperience":true}
        ])
    );
    assert_eq!(
        serde_json::to_value(&advanced.chat.messages[2..]).unwrap(),
        json!([
            {"role":"savedExperience", "text":"Platform engineer"},
            {"role":"assistant", "text":next_question}
        ])
    );
    assert!(resolve_saved_question(&mut db, saved.id, saved.revision).is_err());
    assert!(
        resolve_saved_question(&mut db, saved.id, advanced.revision)
            .unwrap()
            .is_none()
    );
    drop(db);

    let db = store::open(&path).unwrap();
    let reopened = get(&db, saved.id).unwrap();
    assert_eq!(reopened.revision, advanced.revision);
    assert_eq!(reopened.chat.questions, [next_question]);
    assert_eq!(reopened.chat.messages.len(), 4);
}

#[test]
fn keeps_the_draft_available_after_the_last_position_question() {
    let mut db = store::open(Path::new(":memory:")).unwrap();
    save_sample_workplace(&mut db, "Platform engineer");
    let saved = save(&mut db, None, None, chat_waiting_for_a_job_title(None)).unwrap();
    let advanced = resolve_saved_question(&mut db, saved.id, saved.revision)
        .unwrap()
        .unwrap();
    assert!(advanced.chat.draft.is_some());
    assert!(advanced.chat.questions.is_empty());
    assert!(matches!(
        advanced.chat.messages.last().map(|message| &message.role),
        Some(Role::SavedExperience)
    ));
}

#[test]
fn leaves_an_ambiguous_or_corrected_position_for_the_user() {
    let mut db = store::open(Path::new(":memory:")).unwrap();
    save_sample_workplace(&mut db, "Platform engineer");
    let mut corrected = chat_waiting_for_a_job_title(None);
    corrected.clarifications.push(Clarification {
        question: "What was your job title?".into(),
        answer: "Release coordinator".into(),
        from_experience: false,
    });
    let saved = save(&mut db, None, None, corrected).unwrap();
    assert!(
        resolve_saved_question(&mut db, saved.id, saved.revision)
            .unwrap()
            .is_none()
    );

    save_sample_workplace(&mut db, "Test engineer");
    let saved = save(&mut db, None, None, chat_waiting_for_a_job_title(None)).unwrap();
    assert!(
        resolve_saved_question(&mut db, saved.id, saved.revision)
            .unwrap()
            .is_none()
    );
    assert_eq!(get(&db, saved.id).unwrap().revision, saved.revision);
}

#[test]
fn saved_chat_links_transcribed_project_and_fills_missing_case_links() {
    let mut db = store::open(Path::new(":memory:")).unwrap();
    cv_import::apply(
        &mut db,
        serde_json::from_value(json!({
            "workplaces":[
                {"key":"old","company":"Example","title":"Backend developer","endMonth":"2022-12"},
                {"key":"w","company":"Example","title":"Backend developer","startMonth":"2023-01","ongoing":true}
            ],
            "projects":[
                {"key":"p","title":"Grill 1","workplaceKey":"w"},
                {"key":"q","title":"Grill 1","workplaceKey":"old"}
            ]
        }))
        .unwrap(),
    )
    .unwrap();
    let (employer, project):(i64,i64) = db.query_row(
        "SELECT w.id,p.id FROM experience_entry w JOIN experience_entry p ON p.workplace_id=w.id WHERE w.ongoing=1",
        [], |row| Ok((row.get(0)?,row.get(1)?))).unwrap();
    let review = |db: &mut Connection, draft: Value| {
        let mut chat =
            conversation("В Example на последней должности на проекте гриль 1 я настроил сборку");
        chat.clarifications.clear();
        chat.draft = Some(serde_json::from_value(draft).unwrap());
        let saved = save(db, None, None, chat).unwrap();
        serde_json::to_value(matches(db, saved.id, saved.revision).unwrap()).unwrap()
    };
    let found = review(
        &mut db,
        json!({
            "workplaces":[{"key":"w","company":"example","title":"Backend developer"}],
            "projects":[{"key":"p","title":"гриль 1","workplaceKey":"w"}],
            "cases":[{"title":"Build","projectKey":"p"}]
        }),
    );
    assert_eq!(found["workplaces"]["w"], employer);
    assert_eq!(found["projects"]["p"], project);
    for kind in ["cases", "achievements"] {
        let missing = review(&mut db, json!({kind:[{"title":"Build"}]}));
        let selected = missing["choices"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["id"] == project)
            .unwrap();
        assert_eq!(
            missing["suggestedLinks"][kind]["0"]["projectKey"],
            selected["key"]
        );
    }
    let mut earlier = conversation("В Example в 2022 году на проекте гриль 1 я настроил сборку");
    earlier.clarifications.clear();
    earlier.draft = Some(
        serde_json::from_value(json!({
            "projects":[{"key":"p","title":"гриль 1"}],
            "cases":[{"title":"Build"}]
        }))
        .unwrap(),
    );
    let saved = save(&mut db, None, None, earlier).unwrap();
    let prior = serde_json::to_value(matches(&mut db, saved.id, saved.revision).unwrap()).unwrap();
    let older = prior["choices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["kind"] == "project" && c["id"] != project)
        .unwrap();
    assert_eq!(prior["projects"]["p"], older["id"]);
    assert_eq!(
        prior["suggestedLinks"]["cases"]["0"]["projectKey"],
        older["key"]
    );
    let mixed = review(
        &mut db,
        json!({"cases":[{"title":"Build"}],"achievements":[{"title":"Unrelated certificate"}]}),
    );
    assert!(mixed.get("suggestedLinks").is_none());
    let other = review(
        &mut db,
        json!({
            "projects":[{"key":"p","title":"Grill 10"}],
            "cases":[{"title":"Another project","projectKey":"p"}]
        }),
    );
    assert_eq!(other["projects"], json!({}));
    assert!(other.get("suggestedLinks").is_none());
}

#[test]
fn a_project_without_a_draft_owner_cannot_fall_back_to_another_company() {
    let mut db = store::open(Path::new(":memory:")).unwrap();
    cv_import::apply(
        &mut db,
        serde_json::from_value(json!({
            "workplaces":[
                {"key":"w","company":"Example","title":"Engineer"},
                {"key":"w2","company":"Example","title":"Lead"},
                {"key":"other","company":"Other","title":"Engineer"}
            ],
            "projects":[{"key":"p","title":"Grill 1","workplaceKey":"other"}]
        }))
        .unwrap(),
    )
    .unwrap();
    for name in ["Example", "Unknown"] {
        let mut chat = conversation(&format!("В {name} на проекте гриль 1 я настроил сборку"));
        chat.clarifications.clear();
        chat.draft = Some(
            serde_json::from_value(json!({
                "projects":[{"key":"p","title":"гриль 1"}],
                "cases":[{"title":"Build","projectKey":"p"}]
            }))
            .unwrap(),
        );
        let saved = save(&mut db, None, None, chat).unwrap();
        assert!(
            matches(&mut db, saved.id, saved.revision)
                .unwrap()
                .projects
                .is_empty()
        );
    }
}

#[test]
fn removing_a_new_workplace_does_not_attach_the_case_to_another_employer() {
    let mut db = store::open(Path::new(":memory:")).unwrap();
    let existing = json!({
        "workplaces": [{"key":"w", "title":"Engineer", "company":"Other employer"}],
        "projects": [{"key":"p", "title":"Scheduler", "workplaceKey":"w"}]
    });
    cv_import::apply(&mut db, serde_json::from_value(existing).unwrap()).unwrap();
    let original_project: i64 = db
        .query_row(
            "SELECT id FROM experience_entry WHERE kind='project'",
            [],
            |row| row.get(0),
        )
        .unwrap();

    let mut chat = conversation("I worked on scheduling");
    chat.draft = Some(
        serde_json::from_value(json!({
            "workplaces": [{"key":"w", "title":"Engineer", "company":"New employer"}],
            "projects": [{"key":"p", "title":"Scheduler", "workplaceKey":"w"}],
            "cases": [{"title":"Improved scheduling", "projectKey":"p"}]
        }))
        .unwrap(),
    );
    let saved = save(&mut db, None, None, chat).unwrap();
    let confirmed = matches(&mut db, saved.id, saved.revision).unwrap();
    assert!(confirmed.projects.is_empty());

    let selected = serde_json::from_value(json!({
        "projects": [{"key":"p", "title":"Scheduler"}],
        "cases": [{"title":"Improved scheduling", "projectKey":"p"}]
    }))
    .unwrap();
    apply(
        &mut db,
        saved.id,
        saved.revision,
        selected,
        Tab::Cases,
        Some(&confirmed),
    )
    .unwrap();
    let attached: i64 = db
        .query_row("SELECT project_id FROM story_detail", [], |row| row.get(0))
        .unwrap();
    assert_ne!(attached, original_project);
    assert_eq!(
        db.query_row(
            "SELECT count(*) FROM experience_entry WHERE kind='project'",
            [],
            |row| row.get::<_, i64>(0)
        )
        .unwrap(),
        2
    );
}

#[test]
fn migrates_v15_and_reopens_conversation_without_changing_existing_data() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("careerassist.sqlite3");
    let mut legacy = store::open(&path).unwrap();
    let vacancy = store::save_job(
        &mut legacy,
        Job {
            id: None,
            title: "Software engineer".into(),
            company: "Example".into(),
            skills: vec!["Rust".into()],
        },
    )
    .unwrap();
    store::save_story(
        &mut legacy,
        Story {
            id: None,
            title: "Release process".into(),
            action: "Automated the build".into(),
            result: "Faster releases".into(),
            skills: vec!["Rust".into()],
        },
    )
    .unwrap();
    let brief = store::report(&mut legacy, vacancy).unwrap();
    let vacancy_chat = store::chat::history(&mut legacy, vacancy).unwrap();
    store::chat::append_turn(
        &mut legacy,
        vacancy,
        &vacancy_chat.revision,
        "Which skill fits?",
        "Rust fits.",
    )
    .unwrap();
    store::drop_v16_tables(&legacy);
    legacy.execute_batch("PRAGMA user_version=15").unwrap();
    drop(legacy);

    let mut db = store::open(&path).unwrap();
    assert!(list(&db).unwrap().is_empty());
    assert_eq!(store::report(&mut db, vacancy).unwrap(), brief);
    let chat = conversation("I worked on\na scheduler");
    let expected = serde_json::to_value(&chat).unwrap();
    let saved = save(&mut db, None, None, chat).unwrap();
    assert_eq!(saved.chats[0].title, "I worked on a scheduler");
    drop(db);

    let mut reopened = store::open(&path).unwrap();
    let result = get(&reopened, saved.id).unwrap();
    assert_eq!(result.revision, saved.revision);
    assert_eq!(serde_json::to_value(result.chat).unwrap(), expected);
    assert_eq!(store::report(&mut reopened, vacancy).unwrap(), brief);
    let original_chat = store::chat::history(&mut reopened, vacancy).unwrap();
    assert_eq!(original_chat.messages[1].text, "Rust fits.");
}

#[test]
fn keeps_the_twenty_last_changed_chats_and_rejects_conflicting_updates() {
    let mut db = store::open(Path::new(":memory:")).unwrap();
    let sample = "Р".repeat(81);
    let first = save(&mut db, None, None, conversation(&sample)).unwrap();
    assert_eq!(first.chats[0].title, format!("{}…", "Р".repeat(80)));
    let second = save(&mut db, None, None, conversation("Second chat")).unwrap();
    for number in 3..=20 {
        save(&mut db, None, None, conversation(&format!("Chat {number}"))).unwrap();
    }

    let mut updated_chat = get(&db, first.id).unwrap().chat;
    updated_chat.questions = vec!["Was it your work?".into()];
    let updated = save(&mut db, Some(first.id), Some(first.revision), updated_chat).unwrap();
    assert_eq!(updated.id, first.id);
    assert_eq!(updated.chats[0].id, first.id);
    assert!(
        save(
            &mut db,
            Some(first.id),
            Some(first.revision),
            conversation(&sample)
        )
        .is_err()
    );
    assert!(save(&mut db, Some(first.id), None, conversation(&sample)).is_err());
    assert!(
        save(
            &mut db,
            None,
            Some(first.revision),
            conversation("New chat")
        )
        .is_err()
    );

    let latest = save(&mut db, None, None, conversation("Chat 21")).unwrap();
    assert_eq!(latest.chats.len(), HISTORY_LIMIT as usize);
    assert_eq!(latest.chats[0].id, latest.id);
    assert_eq!(latest.chats[1].id, first.id);
    assert!(get(&db, second.id).is_err());
    assert!(
        save(
            &mut db,
            Some(second.id),
            Some(second.revision),
            conversation("Second chat")
        )
        .is_err()
    );
    assert_eq!(
        get(&db, first.id).unwrap().chat.questions,
        ["Was it your work?"]
    );

    db.execute_batch(
        "CREATE TEMP TRIGGER fail_pruning BEFORE DELETE ON experience_chat
         BEGIN SELECT RAISE(ABORT, 'Prune failed'); END;",
    )
    .unwrap();
    assert!(save(&mut db, None, None, conversation("Failed chat")).is_err());
    let chats = list(&db).unwrap();
    assert_eq!(chats.len(), HISTORY_LIMIT as usize);
    assert_eq!(chats[0].id, latest.id);
}

#[test]
fn applying_reviewed_experience_and_marking_the_chat_saved_commit_together() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("careerassist.sqlite3");
    let mut db = store::open(&path).unwrap();
    let saved = save(&mut db, None, None, conversation("I worked on scheduling")).unwrap();
    let reviewed = || {
        serde_json::from_value(json!({
            "profile": {"name":"Should not be imported"},
            "cases": [{"title": "Improved scheduling", "action": "Wrote a scheduler", "skills": ["Rust"]}]
        }))
        .unwrap()
    };
    db.execute_batch(
        "CREATE TEMP TRIGGER fail_chat_write BEFORE UPDATE ON experience_chat
         BEGIN SELECT RAISE(ABORT, 'Chat write failed'); END;",
    )
    .unwrap();
    assert!(
        apply(
            &mut db,
            saved.id,
            saved.revision,
            reviewed(),
            Tab::Cases,
            None
        )
        .is_err()
    );
    assert!(store::library(&mut db).unwrap().skills.is_empty());
    assert!(store::library(&mut db).unwrap().cases.is_empty());
    let unchanged = get(&db, saved.id).unwrap();
    assert_eq!(unchanged.revision, saved.revision);
    assert!(unchanged.chat.saved.is_none());

    db.execute_batch("DROP TRIGGER fail_chat_write").unwrap();
    let result = apply(
        &mut db,
        saved.id,
        saved.revision,
        reviewed(),
        Tab::Cases,
        None,
    )
    .unwrap();
    assert!(
        apply(
            &mut db,
            saved.id,
            result.revision,
            reviewed(),
            Tab::Cases,
            None
        )
        .is_err()
    );
    drop(db);

    let mut db = store::open(&path).unwrap();
    let library = store::library(&mut db).unwrap();
    assert_eq!(library.cases.len(), 1);
    assert_eq!(library.cases[0].title, "Improved scheduling");
    assert!(store::workspace::get_profile(&db).unwrap().name.is_empty());
    let snapshot = get(&db, saved.id).unwrap();
    let value: Value = serde_json::to_value(snapshot.chat).unwrap();
    assert_eq!(snapshot.revision, result.revision);
    assert_eq!(
        value["saved"],
        json!({"tab":"cases", "added":1, "existing":0})
    );
}
