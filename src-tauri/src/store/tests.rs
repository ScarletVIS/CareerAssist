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
fn v36_adds_device_local_usage_without_changing_the_collection() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v35.sqlite");
    let mut db = open(&path).unwrap();
    let id = save_job(&mut db, job()).unwrap();
    save_story(&mut db, story()).unwrap();
    let before = report(&mut db, id).unwrap();
    let backup = backup::export(&mut db).unwrap();
    drop_v36_tables(&db);
    db.execute_batch("PRAGMA user_version=35; CREATE TABLE ai_token_day(conflict);")
        .unwrap();
    assert!(initialize(&mut db).is_err());
    assert_eq!(
        db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        35
    );
    assert_eq!(report(&mut db, id).unwrap(), before);
    db.execute_batch("DROP TABLE ai_token_day").unwrap();
    drop(db);

    let mut db = open(&path).unwrap();
    assert_eq!(report(&mut db, id).unwrap(), before);
    ai_usage::record(&db, Some((13, 2))).unwrap();
    assert_eq!(backup::export(&mut db).unwrap(), backup);
    backup::restore(&mut db, &backup).unwrap();
    drop(db);

    let mut db = open(&path).unwrap();
    assert_eq!(report(&mut db, id).unwrap(), before);
    let days = serde_json::to_value(ai_usage::week(&db).unwrap()).unwrap();
    assert_eq!(days[6]["inputTokens"], 13);
    assert_eq!(days[6]["outputTokens"], 2);
}

#[test]
fn v34_preserves_checked_deadlines_and_staggers_only_unchecked_telegram_channels() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v33.sqlite");
    let mut db = open(&path).unwrap();
    let id = save_job(&mut db, job()).unwrap();
    save_story(&mut db, story()).unwrap();
    let before = report(&mut db, id).unwrap();
    drop_v34_columns(&db);
    db.execute_batch(
        "PRAGMA user_version=33;
         INSERT INTO telegram_channel(channel,interval_minutes,filter,enabled,last_checked)
         VALUES('checked_jobs',60,'',1,100),('paused_jobs',60,'',0,NULL);
         WITH RECURSIVE jobs(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM jobs WHERE n<10)
         INSERT INTO telegram_channel(channel,interval_minutes,filter,enabled)
         SELECT 'new_jobs_' || n,60,'',1 FROM jobs;
         CREATE TRIGGER fail_backfill BEFORE UPDATE ON telegram_channel
         BEGIN SELECT RAISE(ABORT,'test'); END;",
    )
    .unwrap();
    assert!(initialize(&mut db).is_err());
    assert_eq!(
        db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        33
    );
    assert!(db.prepare("SELECT next_at FROM telegram_channel").is_err());
    assert_eq!(report(&mut db, id).unwrap(), before);
    db.execute_batch("DROP TRIGGER fail_backfill").unwrap();
    drop(db);
    let mut first_deadline = None;
    for _ in 0..2 {
        let mut db = open(&path).unwrap();
        assert_eq!(report(&mut db, id).unwrap(), before);
        let rows = scheduled_sources::list(&db).unwrap();
        assert_eq!(rows[0].next_run, Some(3700));
        assert_eq!(rows[1].next_run, None);
        let first = *first_deadline.get_or_insert_with(|| rows[2].next_run.unwrap());
        for (index, row) in rows[2..].iter().enumerate() {
            assert_eq!(row.next_run, Some(first + index as i64 * 360));
        }
    }
}

#[test]
fn v33_preserves_hh_history_and_report_and_reopens_the_linkedin_session() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v32.sqlite");
    let mut db = open(&path).unwrap();
    drop_v33_tables(&db);
    db.execute_batch("PRAGMA user_version=32").unwrap();
    let id = save_job(&mut db, job()).unwrap();
    save_story(&mut db, story()).unwrap();
    let before = report(&mut db, id).unwrap();
    db.execute(
        "INSERT INTO hh_thread(external_id,hh_vacancy_id,vacancy_id,title,company,status)
         VALUES('topic:7','42',?1,'Backend','Example','Read')",
        [id],
    )
    .unwrap();
    db.execute_batch(
        "INSERT INTO hh_connection VALUES(1,'hh-session',1,1,0,100,0);
         INSERT INTO hh_status_event(thread_id,status) VALUES('topic:7','Read');
         INSERT INTO hh_message(thread_id,message_id,author,body,displayed_time)
         VALUES('topic:7','9','HR','Hello','10:00');",
    )
    .unwrap();
    let history = serde_json::to_value(browser_sync::list(&db).unwrap()).unwrap();
    drop(db);

    for first in [true, false] {
        let mut db = open(&path).unwrap();
        assert_eq!(
            db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            SCHEMA_VERSION
        );
        if first {
            db.execute(
                "INSERT INTO linkedin_connection VALUES(1,'li-session',0)",
                [],
            )
            .unwrap();
        }
        assert_eq!(
            db.query_row(
                "SELECT h.profile, l.profile FROM hh_connection h CROSS JOIN linkedin_connection l",
                [],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            )
            .unwrap(),
            ("hh-session".to_owned(), "li-session".to_owned())
        );
        assert_eq!(
            serde_json::to_value(browser_sync::list(&db).unwrap()).unwrap(),
            history
        );
        assert_eq!(report(&mut db, id).unwrap(), before);
    }
}

#[test]
fn v33_failed_migration_rolls_back_tables_version_and_preserves_report() {
    let mut db = open(Path::new(":memory:")).unwrap();
    let id = save_job(&mut db, job()).unwrap();
    save_story(&mut db, story()).unwrap();
    let before = report(&mut db, id).unwrap();
    drop_v33_tables(&db);
    db.execute_batch("PRAGMA user_version=32; CREATE TABLE linkedin_retired_profile(conflict);")
        .unwrap();
    assert!(initialize(&mut db).is_err());
    assert_eq!(
        db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        32
    );
    assert!(db.prepare("SELECT * FROM linkedin_connection").is_err());
    assert_eq!(report(&mut db, id).unwrap(), before);
    db.execute_batch("DROP TABLE linkedin_retired_profile")
        .unwrap();
    initialize(&mut db).unwrap();
}

#[test]
fn linkedin_profile_retirement_is_transactional_and_local_to_the_device() {
    let mut db = open(Path::new(":memory:")).unwrap();
    let saved = backup::export(&mut db).unwrap();
    db.execute_batch(
        "INSERT INTO linkedin_connection VALUES(1,'first',0);
         UPDATE linkedin_connection SET profile='first',needs_login=1;
         UPDATE collection_restore_state SET revision=revision;",
    )
    .unwrap();
    let retired = |db: &Connection| {
        db.prepare("SELECT profile FROM linkedin_retired_profile ORDER BY profile")
            .unwrap()
            .query_map([], |r| r.get::<_, String>(0))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap()
    };
    assert!(retired(&db).is_empty());
    db.execute_batch(
        "INSERT INTO linkedin_connection VALUES(1,'second',0)
         ON CONFLICT(singleton) DO UPDATE SET profile=excluded.profile,needs_login=0;",
    )
    .unwrap();
    let tx = db.transaction().unwrap();
    tx.execute("DELETE FROM linkedin_connection", []).unwrap();
    assert_eq!(retired(&tx), ["first", "second"]);
    tx.rollback().unwrap();
    assert_eq!(retired(&db), ["first"]);
    assert_eq!(backup::export(&mut db).unwrap(), saved);
    backup::restore(&mut db, &saved).unwrap();
    assert_eq!(retired(&db), ["first", "second"]);
    assert_eq!(
        db.query_row("SELECT count(*) FROM linkedin_connection", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
}

#[test]
fn v32_preserves_the_collection_and_report_when_adding_the_hh_cache() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v31.sqlite");
    let mut db = open(&path).unwrap();
    let id = save_job(&mut db, job()).unwrap();
    save_story(&mut db, story()).unwrap();
    let before = report(&mut db, id).unwrap();
    drop_v32_tables(&db);
    db.execute_batch("PRAGMA user_version=31").unwrap();
    drop(db);

    for _ in 0..2 {
        let mut db = open(&path).unwrap();
        assert_eq!(
            db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            SCHEMA_VERSION
        );
        assert!(browser_sync::list(&db).unwrap().is_empty());
        assert_eq!(report(&mut db, id).unwrap(), before);
    }
}

#[test]
fn v31_preserves_the_detail_queue_retry_times_pause_and_report() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v30.sqlite");
    let mut db = open(&path).unwrap();
    let job_id = save_job(&mut db, job()).unwrap();
    save_story(&mut db, story()).unwrap();
    let before = report(&mut db, job_id).unwrap();
    drop_v31_columns(&db);
    db.execute_batch(
        "INSERT INTO linkedin_search(id,input,interval_minutes,result_limit,enabled,next_at)
             VALUES(1,'Rust',30,20,1,4100);
         INSERT INTO linkedin_search_post(search_id,url,has_description,draft,attempted_at)
             VALUES(1,'one',0,'{}',200),(1,'two',0,'{}',NULL),
                   (1,'three',0,'{}',100),(1,'four',0,'{}',NULL);
         UPDATE linkedin_cooldown SET blocked_until=4900,rate_limit_streak=2 WHERE id=1;
         PRAGMA user_version=30;",
    )
    .unwrap();
    drop(db);

    for _ in 0..2 {
        let mut db = open(&path).unwrap();
        let order = db
            .prepare("SELECT id,attempted_at FROM linkedin_search_post ORDER BY detail_order")
            .unwrap()
            .query_map([], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, Option<i64>>(1)?))
            })
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();
        assert_eq!(
            order,
            [(2, None), (4, None), (3, Some(100)), (1, Some(200))]
        );
        assert_eq!(linkedin_searches::blocked_until(&db).unwrap(), 4900);
        assert_eq!(linkedin_searches::rate_limit_streak(&db).unwrap(), 2);
        assert_eq!(report(&mut db, job_id).unwrap(), before);
    }
}

#[test]
fn v30_preserves_existing_linkedin_pause_and_report_without_inventing_a_streak() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v29.sqlite");
    let mut db = open(&path).unwrap();
    let job_id = save_job(&mut db, job()).unwrap();
    save_story(&mut db, story()).unwrap();
    let before = report(&mut db, job_id).unwrap();
    drop_v30_columns(&db);
    db.execute_batch(
        "UPDATE linkedin_cooldown SET blocked_until=4900 WHERE id=1;
         PRAGMA user_version=29;",
    )
    .unwrap();
    drop(db);

    for _ in 0..2 {
        let mut db = open(&path).unwrap();
        assert_eq!(
            db.query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))
                .unwrap(),
            SCHEMA_VERSION
        );
        assert_eq!(linkedin_searches::blocked_until(&db).unwrap(), 4900);
        assert_eq!(linkedin_searches::rate_limit_streak(&db).unwrap(), 0);
        assert_eq!(report(&mut db, job_id).unwrap(), before);
    }
}

#[test]
fn v28_keeps_existing_company_search_and_match_report() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v27.sqlite");
    let mut db = open(&path).unwrap();
    let job_id = save_job(&mut db, job()).unwrap();
    save_story(&mut db, story()).unwrap();
    let before = report(&mut db, job_id).unwrap();
    drop_v29_tables(&db);
    db.execute_batch(
        "ALTER TABLE vacancy_search DROP COLUMN catalog_cursor;
         INSERT INTO vacancy_search(provider,input,interval_minutes,result_limit,enabled,next_at,filter)
         VALUES('lever','https://jobs.lever.co/example',60,20,0,9000,'Rust');
         PRAGMA user_version=27;",
    )
    .unwrap();
    drop(db);

    for _ in 0..2 {
        let mut db = open(&path).unwrap();
        assert_eq!(report(&mut db, job_id).unwrap(), before);
        assert!(
            vacancy_searches::claim(&db, 1, 9000, false)
                .unwrap()
                .is_none()
        );
        let search = vacancy_searches::claim(&db, 1, 9000, true)
            .unwrap()
            .unwrap();
        assert_eq!(search.input, "https://jobs.lever.co/example");
        assert_eq!(search.filter, "Rust");
        assert!(search.catalog_cursor.is_empty());
    }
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
fn v18_keeps_the_report_and_only_backfills_discovered_vacancies() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("inbox.sqlite3");
    let mut db = open(&path).unwrap();
    let posting = intake::Draft {
        title: "Platform engineer".into(),
        company: "Sample Workshop".into(),
        skills: vec!["Rust".into()],
        description: "Build application services.".into(),
        url: "https://www.linkedin.com/jobs/view/123".into(),
        application_url: None,
        published_at: None,
        metadata: None,
    };
    let vacancy = intake::save(&mut db, &posting).unwrap().id;
    drop_v18_tables(&db);
    db.execute_batch("PRAGMA user_version=17").unwrap();
    let manual = save_job(&mut db, job()).unwrap();
    save_story(&mut db, story()).unwrap();
    db.execute_batch(
        "INSERT INTO linkedin_search(id,input,interval_minutes,result_limit,enabled,next_at)
         VALUES(1,'platform',60,20,0,0);
         INSERT INTO linkedin_search_post(search_id,url,has_description,dismissed,draft)
         VALUES(1,'https://www.linkedin.com/jobs/view/123',1,1,'{}');",
    )
    .unwrap();
    let original = report(&mut db, vacancy).unwrap();
    drop(db);
    let mut db = open(&path).unwrap();
    assert_eq!(report(&mut db, vacancy).unwrap(), original);
    assert_eq!(
        db.query_row(
            "SELECT provider,status FROM vacancy_inbox WHERE vacancy_id=?1",
            [vacancy],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        )
        .unwrap(),
        ("linkedin".into(), "new".into()),
    );
    assert!(
        !db.query_row(
            "SELECT EXISTS(SELECT 1 FROM vacancy_inbox WHERE vacancy_id=?1)",
            [manual],
            |row| row.get::<_, bool>(0)
        )
        .unwrap()
    );
    assert!(application_replies::list(&db).unwrap().is_empty());
}

#[test]
fn v19_preserves_existing_preparation_and_reopens_saved_screening() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("interview.sqlite3");
    let mut db = open(&path).unwrap();
    drop_v19_tables(&db);
    db.execute_batch("PRAGMA user_version=18").unwrap();
    let id = save_job(&mut db, job()).unwrap();
    save_story(&mut db, story()).unwrap();
    let before = report(&mut db, id).unwrap();
    let preparation = interview::save(
        &mut db,
        id,
        None,
        vec![interview::Question {
            question: "How did you migrate the queue?".into(),
            case_ids: Vec::new(),
            answer: "I moved the events.".into(),
            ..Default::default()
        }],
    )
    .unwrap();
    drop(db);

    let mut db = open(&path).unwrap();
    assert_eq!(
        db.query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))
            .unwrap(),
        SCHEMA_VERSION
    );
    assert_eq!(report(&mut db, id).unwrap(), before);
    assert_eq!(interview::get(&db, id).unwrap(), Some(preparation));
    assert_eq!(interview::screening::get(&db, id).unwrap(), None);
    let saved =
        interview::screening::save(&mut db, id, None, "HR: Can you start on Monday?").unwrap();
    drop(db);

    let mut db = open(&path).unwrap();
    assert_eq!(interview::screening::get(&db, id).unwrap(), Some(saved));
    delete_job(&mut db, id).unwrap();
    assert_eq!(
        db.query_row("SELECT COUNT(*) FROM interview_screening", [], |row| row
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
}

fn test_wav(path: &Path) -> Vec<u8> {
    let wav = b"RIFF\x28\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x80\x3e\0\0\0\x7d\0\0\x02\0\x10\0data\x04\0\0\0\x01\0\x02\0";
    std::fs::write(path, wav).unwrap();
    wav.to_vec()
}

#[test]
fn v20_keeps_existing_screening_and_reopens_application_audio() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("audio.sqlite3");
    let wav = folder.path().join("call.wav");
    let bytes = test_wav(&wav);
    let mut db = open(&path).unwrap();
    drop_v20_tables(&db);
    db.execute_batch("PRAGMA user_version=19").unwrap();
    let id = save_job(&mut db, job()).unwrap();
    let other = save_job(&mut db, job()).unwrap();
    save_story(&mut db, story()).unwrap();
    let screening = interview::screening::save(&mut db, id, None, "A synthetic call").unwrap();
    let before = report(&mut db, id).unwrap();
    db.execute(
        "UPDATE application SET status='interview',next_action='Review' WHERE vacancy_id=?1",
        [id],
    )
    .unwrap();
    drop(db);

    let mut db = open(&path).unwrap();
    assert_eq!(report(&mut db, id).unwrap(), before);
    assert_eq!(interview::screening::get(&db, id).unwrap(), Some(screening));
    let source = interview_audio::capture_source(&db, id).unwrap();
    let first = interview_audio::save(&mut db, id, &wav, false, &source).unwrap();
    let second = interview_audio::save(&mut db, id, &wav, true, &source).unwrap();
    assert_eq!(first.bytes, bytes.len() as i64);
    assert!(second.interrupted);
    drop(db);

    let mut db = open(&path).unwrap();
    let application = workspace::list_applications(&db).unwrap().remove(0);
    assert!(matches!(application.status, workspace::Status::Interview));
    assert_eq!(application.next_action, "Review");
    let mut data = Vec::new();
    assert!(interview_audio::copy_to(&db, other, first.id, &mut data).is_err());
    assert!(interview_audio::delete(&db, other, first.id).is_err());
    interview_audio::copy_to(&db, id, first.id, &mut data).unwrap();
    assert_eq!(data, bytes);
    let first_id = first.id;
    assert_eq!(interview_audio::list(&db, id).unwrap(), [second, first]);
    interview_audio::delete(&db, id, first_id).unwrap();
    assert_eq!(interview_audio::list(&db, id).unwrap().len(), 1);
    delete_job(&mut db, id).unwrap();
    assert!(interview_audio::list(&db, id).unwrap().is_empty());
}

#[test]
fn failed_audio_insert_rolls_back_creation_of_a_planned_application() {
    let folder = tempfile::tempdir().unwrap();
    let wav = folder.path().join("call.wav");
    test_wav(&wav);
    let mut db = open(Path::new(":memory:")).unwrap();
    let id = save_job(&mut db, job()).unwrap();
    let source = interview_audio::capture_source(&db, id).unwrap();
    db.execute_batch(
        "CREATE TEMP TRIGGER fail_audio_save BEFORE INSERT ON interview_audio
         BEGIN SELECT RAISE(ABORT, 'Could not save audio'); END;",
    )
    .unwrap();
    assert!(interview_audio::save(&mut db, id, &wav, false, &source).is_err());
    assert!(workspace::list_applications(&db).unwrap().is_empty());
    assert!(interview_audio::list(&db, id).unwrap().is_empty());
    db.execute_batch("DROP TRIGGER fail_audio_save").unwrap();
    interview_audio::save(&mut db, id, &wav, false, &source).unwrap();
    let application = workspace::list_applications(&db).unwrap().remove(0);
    assert!(matches!(application.status, workspace::Status::Planned));
}

#[test]
fn restoring_collection_discards_local_audio_and_invalidates_in_flight_capture() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("audio.sqlite3");
    let wav = folder.path().join("call.wav");
    test_wav(&wav);
    let mut recording_profile = open(&path).unwrap();
    let id = save_job(&mut recording_profile, job()).unwrap();
    let source = interview_audio::capture_source(&recording_profile, id).unwrap();
    let saved = interview_audio::save(&mut recording_profile, id, &wav, false, &source).unwrap();
    let mut restoring_profile = open(&path).unwrap();
    let portable = backup::export(&mut restoring_profile).unwrap();
    backup::restore(&mut restoring_profile, &portable).unwrap();
    assert!(
        interview_audio::list(&recording_profile, id)
            .unwrap()
            .is_empty()
    );
    assert!(interview_audio::save(&mut recording_profile, id, &wav, false, &source).is_err());
    let source = interview_audio::capture_source(&recording_profile, id).unwrap();
    let new = interview_audio::save(&mut recording_profile, id, &wav, false, &source).unwrap();
    assert!(new.id > saved.id);
}

#[test]
fn replacing_a_vacancy_at_the_same_id_cannot_attach_an_in_flight_recording() {
    let folder = tempfile::tempdir().unwrap();
    let wav = folder.path().join("call.wav");
    test_wav(&wav);
    let mut db = open(Path::new(":memory:")).unwrap();
    let id = save_job(&mut db, job()).unwrap();
    let source = interview_audio::capture_source(&db, id).unwrap();
    delete_job(&mut db, id).unwrap();
    db.execute(
        "INSERT INTO vacancy(id,title,company) VALUES (?1,'Designer','Another company')",
        [id],
    )
    .unwrap();
    assert!(interview_audio::save(&mut db, id, &wav, false, &source).is_err());
    assert!(interview_audio::list(&db, id).unwrap().is_empty());
    assert!(workspace::list_applications(&db).unwrap().is_empty());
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
        application_url: None,
        published_at: None,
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

#[test]
fn v25_indexes_old_catalog_and_intake_without_changing_the_report() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("exchange.sqlite3");
    let mut db = open_v20_fixture(&path);
    for ddl in [
        include_str!("../schema-v21.sql"),
        include_str!("../schema-v22.sql"),
        include_str!("../schema-v23.sql"),
        include_str!("../schema-v24.sql"),
    ] {
        db.execute_batch(ddl).unwrap();
    }
    let a = save_job(&mut db, job()).unwrap();
    let b = save_job(&mut db, job()).unwrap();
    save_story(&mut db, story()).unwrap();
    db.execute(
        "INSERT INTO catalog_vacancy(site,remote_id,vacancy_id,description,url)
        VALUES('https://example.org', 83, ?1, 'Original', 'https://hh.ru/vacancy/101')",
        [a],
    )
    .unwrap();
    db.execute("INSERT INTO vacancy_intake(vacancy_id,title,company,skills,description,url)
        VALUES(?1, 'Backend', 'Example', '[]', 'Original', 'https://www.linkedin.com/jobs/view/221')", [b]).unwrap();
    let before = report(&mut db, a).unwrap();
    drop(db);
    for _ in 0..2 {
        let mut db = open(&path).unwrap();
        assert_eq!(report(&mut db, a).unwrap(), before);
        for (url, id) in [
            ("https://nsk.hh.ru/vacancy/101?from=search", a),
            ("https://linkedin.com/jobs/view/role-221/", b),
        ] {
            let found = catalog::existing_id(
                &db,
                "https://jobs.example",
                12,
                "Updated",
                "",
                "",
                Some(url),
            )
            .unwrap();
            assert_eq!(found, Some(id));
        }
        assert_eq!(library(&mut db).unwrap().vacancies.len(), 2);
    }
}

#[test]
fn v37_rolls_back_on_failure_and_pauses_mismatched_legacy_contacts() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v36.sqlite");
    let mut db = open(&path).unwrap();
    let id = save_job(&mut db, job()).unwrap();
    save_story(&mut db, story()).unwrap();
    let before = report(&mut db, id).unwrap();
    drop_v37_columns(&db);
    db.execute_batch("PRAGMA user_version=36;
        INSERT INTO vacancy_search(id,provider,input,contact,interval_minutes,result_limit,enabled,next_at)
        VALUES(1,'hh','Rust','',60,5,1,0);
        INSERT INTO document_version(id,kind,body) VALUES(1,'resume','Example');
        UPDATE external_apply_rule SET enabled=1,search_id=1,resume_id=1,name='Example',email='legacy@example.org',letter='Keep me';
        ALTER TABLE telegram_apply_rule ADD COLUMN filters TEXT;").unwrap();
    assert!(initialize(&mut db).is_err());
    assert_eq!(
        db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        36
    );
    assert!(
        db.query_row("SELECT enabled FROM external_apply_rule", [], |r| r
            .get::<_, bool>(0))
            .unwrap()
    );
    db.execute_batch("ALTER TABLE telegram_apply_rule DROP COLUMN filters")
        .unwrap();
    drop(db);
    for _ in 0..2 {
        let mut db = open(&path).unwrap();
        assert_eq!(report(&mut db, id).unwrap(), before);
        let rule = external_apply::load(&db).unwrap();
        assert!(!rule.enabled);
        assert_eq!(rule.letter_provider, None);
        assert_eq!(
            db.query_row("SELECT letter FROM external_apply_rule", [], |r| r
                .get::<_, String>(0))
                .unwrap(),
            "Keep me"
        );
        assert_eq!(rule.filters.min_match, 0);
        assert!(
            telegram_apply::load(&db)
                .unwrap()
                .filters
                .key_skills
                .is_empty()
        );
    }
}

#[test]
fn v38_does_not_send_legacy_rules_to_ai_or_replay_their_queue() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v37.sqlite");
    let mut db = open(&path).unwrap();
    let id = save_job(&mut db, job()).unwrap();
    save_story(&mut db, story()).unwrap();
    let before = report(&mut db, id).unwrap();
    drop_v38_columns(&db);
    db.execute_batch("PRAGMA user_version=37;
        UPDATE external_apply_rule SET enabled=1,letter='old draft';
        UPDATE telegram_apply_rule SET enabled=1,message='old message';
        INSERT INTO external_apply_job(hh_url,search_id,draft,status) VALUES('a',1,'{}','checking'),('b',1,'{}','sent');
        INSERT INTO telegram_apply_job(post_url,channel_id,title,description,status)
            VALUES('a',1,'Job','Role','queued'),('b',1,'Job','Role','pending');
        CREATE TRIGGER reject_migration BEFORE UPDATE ON telegram_apply_rule
            BEGIN SELECT RAISE(ABORT,'fixture'); END;").unwrap();
    assert!(initialize(&mut db).is_err());
    assert_eq!(
        db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        37
    );
    assert!(
        db.query_row("SELECT enabled FROM external_apply_rule", [], |r| r
            .get::<_, bool>(0))
            .unwrap()
    );
    db.execute_batch("DROP TRIGGER reject_migration").unwrap();
    drop(db);
    for _ in 0..2 {
        let mut db = open(&path).unwrap();
        assert_eq!(report(&mut db, id).unwrap(), before);
        for (table, status) in [("external", "sent"), ("telegram", "pending")] {
            let sql = format!("SELECT enabled,letter_provider FROM {table}_apply_rule");
            assert_eq!(
                db.query_row(&sql, [], |r| Ok((
                    r.get::<_, bool>(0)?,
                    r.get::<_, Option<String>>(1)?
                )))
                .unwrap(),
                (false, None)
            );
            let sql = format!("SELECT group_concat(status) FROM {table}_apply_job");
            assert_eq!(
                db.query_row(&sql, [], |r| r.get::<_, String>(0)).unwrap(),
                status
            );
        }
    }
}

#[test]
fn v39_keeps_existing_linkedin_schedules_public_and_rolls_back_migration_failures() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v38.sqlite");
    let mut db = open(&path).unwrap();
    let job_id = save_job(&mut db, job()).unwrap();
    save_story(&mut db, story()).unwrap();
    let before = report(&mut db, job_id).unwrap();
    drop_v39_columns(&db);
    db.execute_batch(
        r#"PRAGMA user_version=38;
           INSERT INTO linkedin_connection VALUES(1,'connected',0);
           INSERT INTO linkedin_search(input,interval_minutes,result_limit,enabled,next_at,checkpoint)
               VALUES('Rust',30,20,1,99,'["https://www.linkedin.com/jobs/view/123"]');
           CREATE TRIGGER pause_linkedin_on_change AFTER DELETE ON linkedin_connection
               BEGIN SELECT 1; END;"#,
    ).unwrap();
    assert!(initialize(&mut db).is_err());
    assert_eq!(
        db.query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))
            .unwrap(),
        38
    );
    assert!(
        db.prepare("SELECT linkedin_mode FROM linkedin_search")
            .is_err()
    );
    db.execute_batch("DROP TRIGGER pause_linkedin_on_change")
        .unwrap();
    drop(db);
    for _ in 0..2 {
        let mut db = open(&path).unwrap();
        assert_eq!(report(&mut db, job_id).unwrap(), before);
        let claim = linkedin_searches::claim(&db, 1, 99, false)
            .unwrap()
            .unwrap();
        assert_eq!(claim.linkedin_mode, linkedin_searches::LinkedinMode::Public);
        assert!(
            claim
                .checkpoint
                .contains("https://www.linkedin.com/jobs/view/123")
        );
        assert!(
            db.execute("UPDATE linkedin_search SET linkedin_mode='unknown'", [])
                .is_err()
        );
    }
}

#[test]
fn v40_preserves_telegram_consent_and_queue_and_rolls_back_failed_migration() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v39.sqlite");
    let mut db = open(&path).unwrap();
    let job_id = save_job(&mut db, job()).unwrap();
    save_story(&mut db, story()).unwrap();
    let before = report(&mut db, job_id).unwrap();
    drop_v40_tables(&db);
    db.execute_batch(
        r#"PRAGMA user_version=39;
           INSERT INTO telegram_channel(id,channel,interval_minutes,filter,enabled)
               VALUES(42,'fixture_jobs',60,'',1),(43,'other_jobs',60,'',1);
           INSERT INTO document_version(id,kind,body) VALUES(1,'resume','Example');
           UPDATE telegram_apply_rule SET enabled=1,channel_id=42,resume_id=1,daily_limit=7,
               letter_provider='ollama',account_id='123',filters='{"keySkills":["Rust"]}';
           INSERT INTO telegram_channel_post(channel_id,url,post_id,title,description)
               VALUES(42,'https://t.me/fixture_jobs/1',1,'Test','Rust developer');
           CREATE TRIGGER remove_telegram_apply_channel AFTER DELETE ON telegram_channel
               BEGIN SELECT 1; END;"#,
    )
    .unwrap();
    assert!(initialize(&mut db).is_err());
    assert_eq!(
        db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        39
    );
    assert_eq!(
        db.query_row("SELECT channel_id FROM telegram_apply_rule", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        42
    );
    assert_eq!(report(&mut db, job_id).unwrap(), before);
    db.execute_batch("DROP TRIGGER remove_telegram_apply_channel")
        .unwrap();
    drop(db);
    for _ in 0..2 {
        let mut db = open(&path).unwrap();
        assert_eq!(report(&mut db, job_id).unwrap(), before);
        let rule = telegram_apply::load(&db).unwrap();
        assert!(rule.enabled);
        assert_eq!(rule.channel_ids, [42]);
        assert_eq!(rule.daily_limit, 7);
        assert_eq!(rule.filters.key_skills, ["Rust"]);
        let queued = telegram_apply::next(&mut db).unwrap().unwrap();
        assert_eq!(queued.account_id, "123");
        assert_eq!(queued.post_url, "https://t.me/fixture_jobs/1");
        assert_eq!(queued.letter_provider, Some(crate::ai::Provider::Ollama));
    }
}

#[test]
fn v43_keeps_old_scope_and_enrolls_new_or_resumed_sources_without_replaying_posts() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("v42.db");
    let mut db = Connection::open(&path).unwrap();
    db.execute_batch("PRAGMA foreign_keys=ON").unwrap();
    let tx = db.transaction().unwrap();
    migrate_through_v40(&tx, 0).unwrap();
    tx.execute_batch(include_str!("../schema-v41.sql")).unwrap();
    tx.execute_batch(include_str!("../schema-v42.sql")).unwrap();
    tx.execute_batch(
        "INSERT INTO vacancy VALUES(1,'Engineer','Example');
         INSERT INTO story VALUES(1,'Case','Action','Result');
         INSERT INTO document_version(id,kind,body) VALUES(1,'resume','Example');
         INSERT INTO vacancy_search(provider,input,contact,interval_minutes,result_limit,enabled,next_at)
           VALUES('hh','Existing','',60,10,1,0),('hh','Paused','',60,10,0,0);
         INSERT INTO telegram_channel(channel,interval_minutes,filter,enabled)
           VALUES('old_jobs',60,'',1),('paused_jobs',60,'',0);
         INSERT INTO external_apply_search VALUES(1);
         INSERT INTO telegram_apply_channel VALUES(1);
         UPDATE external_apply_rule SET enabled=1,resume_id=1;
         UPDATE telegram_apply_rule SET enabled=1,resume_id=1;
         INSERT INTO vacancy_search_post(search_id,url,draft) VALUES(2,'old','{}');
         INSERT INTO telegram_channel_post(channel_id,url,post_id,title,description) VALUES(2,'old',1,'Old','Old');
         CREATE TRIGGER enroll_telegram_channel AFTER INSERT ON telegram_channel BEGIN SELECT 1; END;",
    ).unwrap();
    tx.commit().unwrap();
    let before = report(&mut db, 1).unwrap();
    assert!(initialize(&mut db).is_err());
    assert_eq!(
        db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        42
    );
    assert_eq!(report(&mut db, 1).unwrap(), before);
    db.execute_batch("DROP TRIGGER enroll_telegram_channel")
        .unwrap();
    drop(db);
    let db = open(&path).unwrap();
    let hh = external_apply::load(&db).unwrap();
    let tg = telegram_apply::load(&db).unwrap();
    assert!(!hh.require_confirmation && !tg.require_confirmation);
    assert_eq!(hh.search_ids, [1]);
    assert_eq!(tg.channel_ids, [1]);
    db.execute_batch(
        "UPDATE external_apply_rule SET require_confirmation=1;
         UPDATE telegram_apply_rule SET require_confirmation=1;
         DELETE FROM vacancy_search WHERE id=1;
         DELETE FROM telegram_channel WHERE id=1;",
    )
    .unwrap();
    assert!(external_apply::load(&db).unwrap().enabled);
    assert!(telegram_apply::load(&db).unwrap().enabled);
    db.execute_batch(
        "UPDATE vacancy_search SET enabled=1 WHERE id=2;
         UPDATE telegram_channel SET enabled=1 WHERE id=2;
         INSERT INTO vacancy_search(provider,input,contact,interval_minutes,result_limit,enabled,next_at)
           VALUES('hh','New','',60,10,1,0),('lever','Example',NULL,60,10,1,0),('hh','Off','',60,10,0,0);
         INSERT INTO telegram_channel(channel,interval_minutes,filter,enabled)
           VALUES('new_jobs',60,'',1),('off_jobs',60,'',0);
         INSERT INTO vacancy_search_post(search_id,url,draft) VALUES(2,'resumed','{}'),(3,'new','{}'),(4,'other','{}');
         INSERT INTO telegram_channel_post(channel_id,url,post_id,title,description)
           VALUES(2,'resumed',2,'Job','Demo'),(3,'new',1,'Job','Demo'),(4,'other',1,'Job','Demo');",
    ).unwrap();
    drop(db);
    let mut db = open(&path).unwrap();
    assert_eq!(report(&mut db, 1).unwrap(), before);
    let hh = external_apply::load(&db).unwrap();
    let tg = telegram_apply::load(&db).unwrap();
    assert!(hh.require_confirmation && tg.require_confirmation);
    assert_eq!(hh.search_ids, [2, 3]);
    assert_eq!(tg.channel_ids, [2, 3]);
    for (table, column) in [
        ("telegram_apply_job", "post_url"),
        ("external_apply_job", "hh_url"),
    ] {
        let sql = format!(
            "SELECT group_concat({column} ORDER BY {column}) FROM {table} WHERE status='queued'"
        );
        assert_eq!(
            db.query_row(&sql, [], |r| r.get::<_, String>(0)).unwrap(),
            "new,resumed"
        );
    }
    // Turning off approval cannot release waiting or unprepared jobs for automatic sending.
    db.execute_batch(
        "UPDATE external_apply_job SET status='checking',review_id='hh',review_data='{}' WHERE hh_url='new';
         UPDATE telegram_apply_job SET review_id='tg',review_data='{}' WHERE post_url='new';
         UPDATE external_apply_rule SET require_confirmation=0;
         UPDATE telegram_apply_rule SET require_confirmation=0;",
    ).unwrap();
    db.execute_batch(
        "INSERT INTO vacancy_search_post(search_id,url,draft) VALUES(2,'new','{}'),(3,'future','{}');",
    ).unwrap();
    for table in ["external_apply_job", "telegram_apply_job"] {
        let sql = format!(
            "SELECT count(*) FROM {table} WHERE status='skipped' AND review_id IS NULL AND review_data IS NULL"
        );
        assert_eq!(db.query_row(&sql, [], |r| r.get::<_, i64>(0)).unwrap(), 2);
    }
    let queued: String = db
        .query_row(
            "SELECT group_concat(hh_url) FROM external_apply_job WHERE status='queued'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(queued, "future");
}

#[test]
fn v43_does_not_reactivate_rules_orphaned_before_upgrade() {
    let mut db = Connection::open_in_memory().unwrap();
    db.execute_batch("PRAGMA foreign_keys=ON").unwrap();
    let tx = db.transaction().unwrap();
    migrate_through_v40(&tx, 0).unwrap();
    tx.execute_batch(include_str!("../schema-v41.sql")).unwrap();
    tx.execute_batch(
        "INSERT INTO document_version(id,kind,body) VALUES(1,'resume','Fixture');
         INSERT INTO vacancy_search(provider,input,contact,interval_minutes,result_limit,enabled,next_at)
           VALUES('hh','Old','',60,10,1,0);
         UPDATE external_apply_rule SET enabled=1,search_id=1,resume_id=1;
         UPDATE telegram_apply_rule SET enabled=1,resume_id=1;
         DELETE FROM vacancy_search WHERE id=1;",
    ).unwrap();
    tx.commit().unwrap();
    initialize(&mut db).unwrap();
    db.execute_batch(
        "INSERT INTO vacancy_search(provider,input,contact,interval_minutes,result_limit,enabled,next_at)
           VALUES('hh','New','',60,10,1,0);
         INSERT INTO telegram_channel(channel,interval_minutes,filter,enabled) VALUES('new_jobs',60,'',1);",
    ).unwrap();
    let hh = external_apply::load(&db).unwrap();
    let tg = telegram_apply::load(&db).unwrap();
    assert!(!hh.enabled && hh.search_ids.is_empty());
    assert!(!tg.enabled && tg.channel_ids.is_empty());
}

#[test]
fn v44_preserves_v43_report_and_rolls_back_a_partial_rehearsal_schema() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v43.sqlite");
    let mut db = Connection::open(&path).unwrap();
    db.execute_batch("PRAGMA foreign_keys=ON").unwrap();
    let tx = db.transaction().unwrap();
    migrate_through_v40(&tx, 0).unwrap();
    tx.execute_batch(include_str!("../schema-v41.sql")).unwrap();
    tx.execute_batch(include_str!("../schema-v42.sql")).unwrap();
    tx.execute_batch(include_str!("../schema-v43.sql")).unwrap();
    tx.commit().unwrap();
    let id = save_job(&mut db, job()).unwrap();
    save_story(&mut db, story()).unwrap();
    let before = report(&mut db, id).unwrap();
    db.execute_batch("CREATE TABLE rehearsal_audio(conflict)")
        .unwrap();
    assert!(initialize(&mut db).is_err());
    assert_eq!(
        db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        43
    );
    assert!(db.prepare("SELECT id FROM rehearsal_session").is_err());
    assert_eq!(report(&mut db, id).unwrap(), before);
    db.execute_batch("DROP TABLE rehearsal_audio").unwrap();
    drop(db);
    for _ in 0..2 {
        let mut db = open(&path).unwrap();
        assert_eq!(
            db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            SCHEMA_VERSION
        );
        assert_eq!(report(&mut db, id).unwrap(), before);
        assert!(rehearsal::list(&db, id).unwrap().is_empty());
    }
}

#[test]
fn v45_preserves_v44_reports_and_preparation_and_rolls_back_partial_schema() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v44.sqlite");
    let mut db = Connection::open(&path).unwrap();
    db.execute_batch("PRAGMA foreign_keys=ON").unwrap();
    let tx = db.transaction().unwrap();
    migrate_through_v40(&tx, 0).unwrap();
    tx.execute_batch(include_str!("../schema-v41.sql")).unwrap();
    tx.execute_batch(include_str!("../schema-v42.sql")).unwrap();
    tx.execute_batch(include_str!("../schema-v43.sql")).unwrap();
    tx.execute_batch(include_str!("../schema-v44.sql")).unwrap();
    tx.commit().unwrap();
    let id = save_job(&mut db, job()).unwrap();
    let case_id = save_story(&mut db, story()).unwrap();
    let plan = interview::save(
        &mut db,
        id,
        None,
        vec![interview::Question {
            question: "What was the goal?".into(),
            answer: "Reduce lag.".into(),
            case_ids: vec![case_id],
            ..Default::default()
        }],
    )
    .unwrap();
    let before = report(&mut db, id).unwrap();
    db.execute_batch("CREATE INDEX interview_take_history ON vacancy(title)")
        .unwrap();
    assert!(initialize(&mut db).is_err());
    assert_eq!(
        db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        44
    );
    assert!(db.prepare("SELECT id FROM interview_take").is_err());
    assert_eq!(report(&mut db, id).unwrap(), before);
    db.execute_batch("DROP INDEX interview_take_history")
        .unwrap();
    drop(db);
    for _ in 0..2 {
        let mut db = open(&path).unwrap();
        assert_eq!(
            db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            SCHEMA_VERSION
        );
        assert_eq!(report(&mut db, id).unwrap(), before);
        assert_eq!(interview::get(&db, id).unwrap().as_ref(), Some(&plan));
        assert!(interview::takes::list(&db, id).unwrap().is_empty());
    }
}

#[test]
fn v46_preserves_v45_recordings_and_reports_and_reopens_delivery() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v45.sqlite");
    let mut db = Connection::open(&path).unwrap();
    db.execute_batch("PRAGMA foreign_keys=ON").unwrap();
    let tx = db.transaction().unwrap();
    migrate_through_v40(&tx, 0).unwrap();
    tx.execute_batch(include_str!("../schema-v41.sql")).unwrap();
    tx.execute_batch(include_str!("../schema-v42.sql")).unwrap();
    tx.execute_batch(include_str!("../schema-v43.sql")).unwrap();
    tx.execute_batch(include_str!("../schema-v44.sql")).unwrap();
    tx.execute_batch(include_str!("../schema-v45.sql")).unwrap();
    tx.commit().unwrap();
    let id = save_job(&mut db, job()).unwrap();
    let case_id = save_story(&mut db, story()).unwrap();
    let plan = interview::save(
        &mut db,
        id,
        None,
        vec![interview::Question {
            question: "What did you improve?".into(),
            answer: "I reduced latency.".into(),
            case_ids: vec![case_id],
            ..Default::default()
        }],
    )
    .unwrap();
    let wav = [1_u8; 46];
    db.execute(
        "INSERT INTO interview_take(vacancy_id,question_index,path,transcript,wav)
         VALUES (?1,0,'[]','Well, I reduced latency.',?2)",
        rusqlite::params![id, &wav[..]],
    )
    .unwrap();
    let recording_id = db.last_insert_rowid();
    let before = report(&mut db, id).unwrap();
    drop(db);

    let delivery = serde_json::json!({"metrics":{"words":4},"feedback":{"pace":"Keep this pace."}});
    for reopen in [false, true] {
        let mut db = open(&path).unwrap();
        assert_eq!(
            db.query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))
                .unwrap(),
            SCHEMA_VERSION
        );
        assert_eq!(report(&mut db, id).unwrap(), before);
        assert_eq!(interview::get(&db, id).unwrap().as_ref(), Some(&plan));
        assert_eq!(
            interview::takes::speech_input(&db, id, recording_id).unwrap(),
            (wav.to_vec(), "Well, I reduced latency.".into())
        );
        let rows = interview::takes::list(&db, id).unwrap();
        let row = serde_json::to_value(&rows[0]).unwrap();
        assert_eq!(row.get("delivery"), reopen.then_some(&delivery));
        if !reopen {
            interview::takes::save_delivery(&db, id, recording_id, &delivery).unwrap();
        }
    }
}

#[test]
fn v47_migrates_delivery_claims_atomically_without_expanding_consent() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v46.sqlite");
    let mut db = open(&path).unwrap();
    drop_v47_tables(&db);
    db.execute_batch("PRAGMA user_version=46;
        INSERT INTO telegram_apply_job(post_url,channel_id,title,description,status)
        VALUES('https://t.me/example_jobs/1',1,'Engineer','Apply: https://moscow.hh.ru/vacancy/42','uncertain');
        CREATE TABLE apply_claim (conflict);").unwrap();
    let id = save_job(&mut db, job()).unwrap();
    save_story(&mut db, story()).unwrap();
    let before = report(&mut db, id).unwrap();
    assert!(initialize(&mut db).is_err());
    assert!(db.prepare("SELECT * FROM unified_apply_rule").is_err());
    assert_eq!(
        db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        46
    );
    db.execute_batch("DROP TABLE apply_claim").unwrap();
    drop(db);
    for _ in 0..2 {
        let mut db = open(&path).unwrap();
        assert_eq!(report(&mut db, id).unwrap(), before);
        assert_eq!(
            db.query_row("SELECT enabled FROM unified_apply_rule", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            0
        );
        assert_eq!(
            db.query_row(
                "SELECT count(*) FROM apply_claim WHERE identity='https://hh.ru/vacancy/42'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
            1
        );
    }
}

#[test]
fn v48_migrates_existing_reply_marks_without_changing_the_report_or_history() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v47.sqlite");
    let mut db = open(&path).unwrap();
    let id = save_job(&mut db, job()).unwrap();
    save_story(&mut db, story()).unwrap();
    workspace::save_application(
        &mut db,
        workspace::Application {
            vacancy_id: id,
            status: workspace::Status::Applied,
            next_action: "Wait".into(),
        },
    )
    .unwrap();
    let before = report(&mut db, id).unwrap();
    let history = serde_json::to_value(workspace::tracker_details(&db).unwrap()).unwrap();
    drop_v48_columns(&db);
    db.execute_batch(
        "PRAGMA user_version=47; ALTER TABLE application_event ADD COLUMN reply TEXT;",
    )
    .unwrap();
    db.execute(
        "INSERT INTO application_reply(vacancy_id,received_at) VALUES (?1,42)",
        [id],
    )
    .unwrap();
    assert!(initialize(&mut db).is_err());
    assert_eq!(
        db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        47
    );
    assert!(db.prepare("SELECT details FROM application_reply").is_err());
    db.execute_batch("ALTER TABLE application_event DROP COLUMN reply")
        .unwrap();
    drop(db);

    for _ in 0..2 {
        let mut db = open(&path).unwrap();
        assert_eq!(report(&mut db, id).unwrap(), before);
        assert_eq!(
            serde_json::to_value(workspace::tracker_details(&db).unwrap()).unwrap(),
            history
        );
        assert_eq!(
            serde_json::to_value(application_replies::list(&db).unwrap()).unwrap(),
            serde_json::json!([{"vacancyId":id,"receivedAt":42,"kind":"received"}])
        );
    }
}
