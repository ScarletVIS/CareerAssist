use super::*;
use std::time::{SystemTime, UNIX_EPOCH};

fn job() -> Job {
    Job {
        id: None,
        title: "Backend".into(),
        company: "Example".into(),
        skills: vec!["Базы данных".into(), "Rust".into()],
    }
}
fn story() -> Story {
    Story {
        id: None,
        title: "Перенос очереди".into(),
        action: "Перенёс события".into(),
        result: "Сократил задержку".into(),
        skills: vec!["  БАЗЫ  ДАННЫХ ".into(), "базы данных".into()],
    }
}

#[test]
fn reopen_match_edit_and_recalculate() {
    let file = std::env::temp_dir().join(format!(
        "careerassist-test-{}-{}.sqlite3",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let mut db = open(&file).unwrap();
    let job_id = save_job(&mut db, job()).unwrap();
    assert!(report(&mut db, job_id).unwrap().contains("0 из 2"));
    let story_id = save_story(&mut db, story()).unwrap();
    drop(db);
    let mut db = open(&file).unwrap();
    let mut state = library(&mut db).unwrap();
    assert_eq!(state.skills.len(), 2);
    let mut saved = state.cases.pop().unwrap();
    assert_eq!(saved.skills, ["Базы данных"]);
    assert_eq!(saved.id, Some(story_id));
    let html = report(&mut db, job_id).unwrap();
    assert!(html.contains("1 из 2"));
    assert!(html.contains("Сократил задержку"));
    saved.skills = vec!["C++".into()];
    save_story(&mut db, saved).unwrap();
    assert!(report(&mut db, job_id).unwrap().contains("0 из 2"));
    let mut vacancy = state.vacancies.pop().unwrap();
    vacancy.skills = vec!["c++".into()];
    save_job(&mut db, vacancy).unwrap();
    assert!(report(&mut db, job_id).unwrap().contains("1 из 1"));
    drop(db);
    std::fs::remove_file(file).unwrap();
}

#[test]
fn failed_edit_rolls_back_record_and_links() {
    let mut db = open(Path::new(":memory:")).unwrap();
    let id = save_job(&mut db, job()).unwrap();
    let mut bad = job();
    bad.id = Some(id);
    bad.title = "Новая роль".into();
    bad.skills = vec!["Linux".into(), " ".into()];
    assert!(save_job(&mut db, bad).is_err());
    let state = library(&mut db).unwrap();
    assert_eq!(state.vacancies[0].title, "Backend");
    assert_eq!(state.skills.len(), 2);
    assert_eq!(state.vacancies[0].skills.len(), 2);
}

#[test]
fn later_schema_is_preserved() {
    let mut db = Connection::open_in_memory().unwrap();
    db.execute_batch(&format!("PRAGMA user_version={}", SCHEMA_VERSION + 1))
        .unwrap();
    assert!(initialize(&mut db).is_err());
    assert_eq!(
        db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        SCHEMA_VERSION + 1
    );
}

#[test]
fn deleting_a_vacancy_removes_its_local_records_without_reusing_its_id() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("delete-vacancy.sqlite3");
    let mut db = open(&file).unwrap();
    let other = save_job(&mut db, job()).unwrap();
    let posting = intake::Draft {
        title: "Backend engineer".into(),
        company: "Example".into(),
        skills: vec!["Rust".into()],
        description: "Build backend services for a test application.".into(),
        url: "https://www.linkedin.com/jobs/view/123".into(),
        metadata: None,
    };
    let id = intake::save(&mut db, &posting).unwrap().id;
    let story_id = save_story(&mut db, story()).unwrap();
    drop_v14_columns(&db);
    db.execute_batch(&format!(
        "INSERT INTO application VALUES ({id}, 'applied', 'Follow up');
         INSERT INTO application_deadline VALUES ({id}, '2030-01-01');
         INSERT INTO application_event(vacancy_id,status,next_action) VALUES ({id}, 'applied', 'Follow up');
         INSERT INTO document_version VALUES (1, NULL, 'resume', 'General resume', NULL),
            (2, {id}, 'resume', 'Vacancy resume', 123);
         INSERT INTO document_source VALUES (2, 0, {story_id}, 'Experience');
         INSERT INTO vacancy_chat(vacancy_id) VALUES ({id});
         INSERT INTO chat_turn VALUES ({id}, 0, 'Question', 'Answer');
         INSERT INTO vacancy_analysis VALUES ({id}, 'Analysis');
         INSERT INTO fit_vacancy(vacancy_id,conditions) VALUES ({id}, '{{}}');
         INSERT INTO catalog_vacancy(site,remote_id,vacancy_id,description) VALUES ('https://jobs.example', 1, {id}, 'Description');
         INSERT INTO publication_pending(site,vacancy_id) VALUES ('https://other.example', {id});
         DROP TABLE vacancy_id_floor;
         PRAGMA user_version=12;"
    ))
    .unwrap();
    drop(db);

    let mut db = open(&file).unwrap();
    assert!(report(&mut db, id).unwrap().contains("Backend"));
    db.execute_batch(
        "CREATE TEMP TRIGGER fail_vacancy_delete BEFORE DELETE ON vacancy
        BEGIN SELECT RAISE(ABORT, 'Could not delete vacancy'); END;",
    )
    .unwrap();
    assert!(delete_job(&mut db, id).is_err());
    assert_eq!(
        db.query_row("SELECT count(*) FROM document_version", [], |row| row
            .get::<_, i64>(0))
            .unwrap(),
        2
    );
    assert_eq!(
        db.query_row("SELECT count(*) FROM application_event", [], |row| row
            .get::<_, i64>(0))
            .unwrap(),
        1
    );
    db.execute_batch("DROP TRIGGER fail_vacancy_delete")
        .unwrap();
    delete_job(&mut db, id).unwrap();
    drop(db);

    let mut db = open(&file).unwrap();
    assert!(report(&mut db, id).is_err());
    assert!(delete_job(&mut db, id).is_err());
    for table in [
        "vacancy_skill",
        "application",
        "application_deadline",
        "application_event",
        "document_version",
        "vacancy_chat",
        "chat_turn",
        "vacancy_analysis",
        "fit_vacancy",
        "catalog_vacancy",
        "publication_pending",
        "vacancy_intake",
        "vacancy_intake_key",
    ] {
        let count: i64 = db
            .query_row(
                &format!("SELECT count(*) FROM {table} WHERE vacancy_id=?1"),
                [id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(count, 0, "{table}");
    }
    assert_eq!(
        db.query_row("SELECT body FROM document_version", [], |row| row
            .get::<_, String>(0))
            .unwrap(),
        "General resume"
    );
    let state = library(&mut db).unwrap();
    assert_eq!(state.vacancies[0].id, Some(other));
    assert_eq!(state.cases[0].id, Some(story_id));
    assert_eq!(state.skills.len(), 2);
    assert!(intake::save(&mut db, &posting).unwrap().id > id);
}

#[test]
fn v1_database_migrates_with_existing_links_and_tracker_survives_restart() {
    use super::workspace::*;
    let file = std::env::temp_dir().join(format!(
        "careerassist-v1-{}-{}.sqlite3",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let mut old = Connection::open(&file).unwrap();
    old.execute_batch(include_str!("../schema.sql")).unwrap();
    let tx = old.transaction().unwrap();
    tx.execute(
        "INSERT INTO vacancy(title,company) VALUES ('Backend','Example')",
        [],
    )
    .unwrap();
    let job_id = tx.last_insert_rowid();
    Owner::Vacancy
        .replace_skills(&tx, job_id, &job().skills)
        .unwrap();
    tx.commit().unwrap();
    save_story(&mut old, story()).unwrap();
    drop(old);

    let mut db = open(&file).unwrap();
    assert_eq!(get_profile(&db).unwrap(), Profile::default());
    let html = report(&mut db, job_id).unwrap();
    assert!(html.contains("1 из 2"));
    assert!(html.contains("Нет данных"));
    let profile = Profile {
        name: "Kai".into(),
        role: "Developer".into(),
        skills: vec!["rust".into(), " RUST ".into()],
        ..Default::default()
    };
    save_profile(&mut db, profile).unwrap();
    let first = Application {
        vacancy_id: job_id,
        status: Status::Planned,
        next_action: String::new(),
    };
    save_application(&mut db, first).unwrap();
    let next = Application {
        vacancy_id: job_id,
        status: Status::Interview,
        next_action: "Prepare examples".into(),
    };
    save_application(&mut db, next).unwrap();
    drop(db);

    let mut db = open(&file).unwrap();
    let profile = get_profile(&db).unwrap();
    assert_eq!(profile.skills, ["Rust"]);
    assert_eq!(profile.name, "Kai");
    let html = report(&mut db, job_id).unwrap();
    assert!(html.contains("Указано в профиле"));
    assert!(html.contains("1 из 2"));
    let applications = list_applications(&db).unwrap();
    assert_eq!(applications.len(), 1);
    assert_eq!(applications[0].status, Status::Interview);
    assert_eq!(applications[0].next_action, "Prepare examples");
    save_profile(&mut db, Profile::default()).unwrap();
    assert!(report(&mut db, job_id).unwrap().contains("Нет данных"));
    drop(db);
    std::fs::remove_file(file).unwrap();
}

#[test]
fn invalid_profile_edit_preserves_text_and_links_and_missing_job_cannot_be_tracked() {
    use super::workspace::*;
    let mut db = open(Path::new(":memory:")).unwrap();
    let good = Profile {
        name: "A".into(),
        skills: vec!["Rust".into()],
        ..Default::default()
    };
    save_profile(&mut db, good).unwrap();
    let invalid = Profile {
        name: "B".into(),
        skills: vec!["SQL".into(), " ".into()],
        ..Default::default()
    };
    assert!(save_profile(&mut db, invalid).is_err());
    let stored = get_profile(&db).unwrap();
    assert_eq!(stored.name, "A");
    assert_eq!(stored.skills, ["Rust"]);
    assert!(
        save_application(
            &mut db,
            Application {
                vacancy_id: 5,
                status: Status::Applied,
                next_action: String::new()
            }
        )
        .is_err()
    );
    assert!(list_applications(&db).unwrap().is_empty());
}

#[test]
fn migration_from_v2_keeps_existing_application_without_inventing_history() {
    let mut db = Connection::open_in_memory().unwrap();
    db.execute_batch(include_str!("../schema.sql")).unwrap();
    db.execute_batch(include_str!("../schema-v2.sql")).unwrap();
    db.execute("INSERT INTO vacancy VALUES (1,'Backend','Example')", [])
        .unwrap();
    db.execute(
        "INSERT INTO application VALUES(1,'planned','Ask about salary')",
        [],
    )
    .unwrap();
    initialize(&mut db).unwrap();
    initialize(&mut db).unwrap();
    let applications = workspace::list_applications(&db).unwrap();
    assert_eq!(applications[0].next_action, "Ask about salary");
    assert_eq!(due_counts(&db).unwrap().today, 0);
    assert_eq!(
        db.query_row("SELECT count(*) FROM application_event", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
    assert_eq!(
        db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        SCHEMA_VERSION
    );
}

#[test]
fn report_and_fit_share_project_and_workplace_skills() {
    let mut db = open(Path::new(":memory:")).unwrap();
    let id = save_job(&mut db, job()).unwrap();
    for item in [
        serde_json::json!({"kind": "project", "title": "Archive", "skills": ["Rust"]}),
        serde_json::json!({"kind": "workplace", "company": "Example", "title": "Engineer",
                           "skills": ["Базы данных"]}),
    ] {
        experience::save(&mut db, serde_json::from_value(item).unwrap()).unwrap();
    }
    let actual = report(&mut db, id).unwrap();
    assert!(
        actual.contains("2 из 2")
            && actual.contains("Archive")
            && actual.contains("Engineer — Example")
    );
    let fit = serde_json::to_value(fit::get(&mut db, id).unwrap()).unwrap();
    assert_eq!(fit["coveredSkills"], 2);
    assert_eq!(fit["requiredSkills"], 2);
}

#[test]
fn failed_case_link_edit_rolls_back_text_and_skills() {
    let mut db = open(Path::new(":memory:")).unwrap();
    let id = save_story(&mut db, story()).unwrap();
    let before = backup::export(&mut db).unwrap();
    let mut changed = story();
    changed.id = Some(id);
    changed.result = "Edited result".into();
    changed.skills = vec!["SQL".into()];
    let details = experience::StoryDetails {
        project_id: Some(999),
        ..Default::default()
    };
    assert!(save_story_with_details(&mut db, changed, Some(&details)).is_err());
    assert_eq!(backup::export(&mut db).unwrap(), before);
}
