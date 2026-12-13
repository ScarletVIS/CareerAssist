use super::*;
use crate::store;

fn settings(provider: Provider, query: &str) -> Settings {
    Settings {
        id: None,
        provider,
        name: "Backend".into(),
        query: query.into(),
        filter: String::new(),
        interval: 30,
        limit: 20,
    }
}

fn posting(url: &str) -> Draft {
    Draft {
        title: "Engineer".into(),
        company: "Example".into(),
        skills: vec!["Rust".into()],
        description: "Build reliable tooling for the engineering team. Maintain public APIs and improve internal services.".into(),
        url: url.into(),
        metadata: None,
    }
}

#[test]
fn upgrades_v13_schedules_and_reopens_settings_with_pending_postings() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("scheduled.sqlite3");
    let mut old = store::open(&path).unwrap();
    store::drop_v14_columns(&old);
    old.execute_batch("PRAGMA user_version=13").unwrap();
    linkedin_searches::save(&old, None, "Rust", 60, 25, false, 0).unwrap();
    let original = posting("https://www.linkedin.com/jobs/view/42");
    let claim = linkedin_searches::claim(&old, 1, 0, true).unwrap().unwrap();
    linkedin_searches::finish(&mut old, &claim, 100, &[original], true, None).unwrap();
    telegram_channels::save(&old, "@rust_jobs", 5, "Rust", true).unwrap();
    drop(old);

    let mut db = store::open(&path).unwrap();
    let sources = list(&db).unwrap();
    assert_eq!(sources.len(), 2);
    let linkedin = get(&db, Provider::Linkedin, 1).unwrap();
    assert_eq!(
        (linkedin.mode, linkedin.pending, linkedin.limit),
        (Mode::Paused, 1, 25)
    );
    assert_eq!(linkedin.query, "Rust");
    let telegram = get(&db, Provider::Telegram, 1).unwrap();
    assert_eq!(telegram.query, "https://t.me/rust_jobs");
    assert_eq!((telegram.interval, telegram.limit), (5, 100));
    let mut edit = settings(Provider::Linkedin, &linkedin.query);
    edit.id = Some(linkedin.id);
    edit.name = "  Backend roles  ".into();
    save(&mut db, &edit, 300).unwrap();
    set_mode(&db, Provider::Linkedin, linkedin.id, Mode::Stopped, 300).unwrap();
    drop(db);

    let db = store::open(&path).unwrap();
    let linkedin = get(&db, Provider::Linkedin, 1).unwrap();
    assert_eq!(linkedin.name, "Backend roles");
    assert_eq!(
        (linkedin.mode, linkedin.pending, linkedin.limit),
        (Mode::Stopped, 1, 20)
    );
    assert!(linkedin.next_run.is_none());
    assert_eq!(due(&db, 300).unwrap(), [(Provider::Telegram, 1)]);
}

#[test]
fn upgrades_both_v14_queue_layouts_without_losing_postings_or_attempts() {
    for has_attempt_timestamps in [false, true] {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("v14.sqlite3");
        let mut old = store::open(&path).unwrap();
        let linkedin = save(&mut old, &settings(Provider::Linkedin, "Rust"), 10).unwrap();
        let linkedin_post = posting("https://www.linkedin.com/jobs/view/42");
        let claim = linkedin_searches::claim(&old, linkedin.id, 10, false)
            .unwrap()
            .unwrap();
        linkedin_searches::finish(
            &mut old,
            &claim,
            20,
            std::slice::from_ref(&linkedin_post),
            false,
            Some("HTTP 429"),
        )
        .unwrap();
        set_mode(&old, Provider::Linkedin, linkedin.id, Mode::Paused, 20).unwrap();
        if has_attempt_timestamps {
            record(
                &old,
                Provider::Linkedin,
                linkedin.id,
                20,
                Some(1),
                0,
                Some("HTTP 429"),
            )
            .unwrap();
        }
        let blocked_until: i64 = old
            .query_row("SELECT unixepoch()+3600", [], |row| row.get(0))
            .unwrap();
        linkedin_searches::block_until(&old, blocked_until).unwrap();

        let hh = save(&mut old, &settings(Provider::Hh, "Rust"), 10).unwrap();
        let hh_post = posting("https://hh.ru/vacancy/43");
        let claim = vacancy_searches::claim(&old, hh.id, 10, false)
            .unwrap()
            .unwrap();
        vacancy_searches::finish(&mut old, &claim, 20, std::slice::from_ref(&hh_post), None)
            .unwrap();
        let telegram = save(
            &mut old,
            &settings(Provider::Telegram, "https://t.me/rust_jobs"),
            10,
        )
        .unwrap();
        let telegram_post = Draft {
            company: String::new(),
            skills: Vec::new(),
            ..posting("https://t.me/rust_jobs/44")
        };
        let check = telegram_channels::begin(&old, "rust_jobs", 10, false)
            .unwrap()
            .unwrap();
        telegram_channels::complete(
            &mut old,
            &check,
            20,
            Ok(std::slice::from_ref(&telegram_post)),
        )
        .unwrap();

        store::drop_v15_columns(&old);
        for table in store::SCHEDULE_POST_TABLES {
            let sql = if has_attempt_timestamps {
                format!("UPDATE {table} SET attempted_at=21")
            } else {
                format!("ALTER TABLE {table} DROP COLUMN attempted_at")
            };
            old.execute(&sql, []).unwrap();
        }
        old.execute_batch("PRAGMA user_version=14").unwrap();
        drop(old);

        let db = store::open(&path).unwrap();
        assert_eq!(
            db.query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))
                .unwrap(),
            store::SCHEMA_VERSION
        );
        drop(db);
        let db = store::open(&path).unwrap();
        for table in store::SCHEDULE_POST_TABLES {
            let attempted_at: Option<i64> = db
                .query_row(&format!("SELECT attempted_at FROM {table}"), [], |row| {
                    row.get(0)
                })
                .unwrap();
            assert_eq!(attempted_at, has_attempt_timestamps.then_some(21));
        }
        let saved = get(&db, Provider::Linkedin, linkedin.id).unwrap();
        assert_eq!(saved.mode, Mode::Paused);
        assert_eq!(saved.last_run, has_attempt_timestamps.then_some(20));
        assert_eq!(saved.last_added, has_attempt_timestamps.then_some(0));
        assert_eq!(saved.last_found, None);
        assert_eq!(saved.blocked_until, Some(blocked_until));
        assert_eq!(saved.next_run, None);
        assert_eq!(saved.last_error.as_deref(), Some("HTTP 429"));
        assert_eq!(
            pending_board(&db, Provider::Linkedin, linkedin.id, 1).unwrap(),
            [linkedin_post]
        );
        assert_eq!(
            pending_board(&db, Provider::Hh, hh.id, 1).unwrap(),
            [hh_post]
        );
        assert_eq!(check.id, telegram.id);
        assert_eq!(
            telegram_channels::pending_for_source(&db, &check, 1).unwrap(),
            [telegram_post]
        );
        record(&db, Provider::Linkedin, linkedin.id, 22, Some(2), 0, None).unwrap();
        drop(db);
        let reopened = store::open(&path).unwrap();
        let saved = get(&reopened, Provider::Linkedin, linkedin.id).unwrap();
        assert_eq!((saved.last_found, saved.last_added), (Some(2), Some(0)));
    }
}

#[test]
fn unsuccessful_v15_upgrade_rolls_back_its_queue_repairs() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("invalid-v14.sqlite3");
    let db = store::open(&path).unwrap();
    store::drop_v16_tables(&db);
    db.execute_batch(
        "ALTER TABLE linkedin_search_post DROP COLUMN attempted_at;
         ALTER TABLE linkedin_search DROP COLUMN last_found;
         PRAGMA user_version=14;",
    )
    .unwrap();
    drop(db);
    assert!(store::open(&path).is_err());
    let db = Connection::open(&path).unwrap();
    assert_eq!(
        db.query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))
            .unwrap(),
        14
    );
    assert!(
        db.prepare("SELECT attempted_at FROM linkedin_search_post")
            .is_err()
    );
    assert!(
        db.prepare("SELECT last_found FROM linkedin_search")
            .is_err()
    );
}

#[test]
fn pause_allows_an_inflight_fetch_to_finish_and_stop_invalidates_its_claim() {
    let mut db = store::open(std::path::Path::new(":memory:")).unwrap();
    let source = save(&mut db, &settings(Provider::Linkedin, "Rust"), 100).unwrap();
    assert_eq!(due(&db, 100).unwrap(), [(Provider::Linkedin, source.id)]);
    let claim = linkedin_searches::claim(&db, source.id, 100, false)
        .unwrap()
        .unwrap();
    set_mode(&db, Provider::Linkedin, source.id, Mode::Paused, 100).unwrap();
    assert!(
        linkedin_searches::finish(
            &mut db,
            &claim,
            110,
            &[posting("https://www.linkedin.com/jobs/view/42")],
            true,
            None
        )
        .unwrap()
        .is_some()
    );
    assert!(due(&db, 2000).unwrap().is_empty());
    let forced = linkedin_searches::claim(&db, source.id, 120, true)
        .unwrap()
        .unwrap();
    set_mode(&db, Provider::Linkedin, source.id, Mode::Stopped, 120).unwrap();
    assert!(
        linkedin_searches::finish(
            &mut db,
            &forced,
            130,
            &[posting("https://www.linkedin.com/jobs/view/43")],
            true,
            None
        )
        .unwrap()
        .is_none()
    );
    assert_eq!(get(&db, Provider::Linkedin, source.id).unwrap().pending, 1);
    let active = set_mode(&db, Provider::Linkedin, source.id, Mode::Active, 2000).unwrap();
    assert_eq!(active.next_run, Some(1910));
    linkedin_searches::block_until(&db, 3000).unwrap();
    assert!(due(&db, 2000).unwrap().is_empty());
    assert_eq!(
        get(&db, Provider::Linkedin, source.id).unwrap().next_run,
        Some(3000)
    );
    assert_eq!(due(&db, 3000).unwrap(), [(Provider::Linkedin, source.id)]);
}

#[test]
fn active_queues_are_ready_before_next_fetch_and_during_source_cooldown() {
    let mut db = store::open(std::path::Path::new(":memory:")).unwrap();
    let linkedin = save(&mut db, &settings(Provider::Linkedin, "Rust"), 10).unwrap();
    let claim = linkedin_searches::claim(&db, linkedin.id, 10, false)
        .unwrap()
        .unwrap();
    linkedin_searches::finish(
        &mut db,
        &claim,
        20,
        &[posting("https://www.linkedin.com/jobs/view/42")],
        false,
        Some("HTTP 429"),
    )
    .unwrap();
    linkedin_searches::block_until(&db, 3000).unwrap();
    record(
        &db,
        Provider::Linkedin,
        linkedin.id,
        20,
        Some(1),
        0,
        Some("HTTP 429"),
    )
    .unwrap();

    let telegram = save(&mut db, &settings(Provider::Telegram, "@rust_jobs"), 10).unwrap();
    let check = telegram_channels::begin(&db, "rust_jobs", 10, false)
        .unwrap()
        .unwrap();
    telegram_channels::complete(
        &mut db,
        &check,
        20,
        Ok(&[posting("https://t.me/rust_jobs/44")]),
    )
    .unwrap();

    assert!(due(&db, 100).unwrap().is_empty());
    assert_eq!(
        queued(&db).unwrap(),
        [
            (Provider::Linkedin, linkedin.id),
            (Provider::Telegram, telegram.id)
        ]
    );
    record_queue_result(&db, Provider::Linkedin, linkedin.id, 1, None).unwrap();
    let source = get(&db, Provider::Linkedin, linkedin.id).unwrap();
    assert_eq!(
        (source.last_run, source.last_found, source.last_added),
        (Some(20), Some(1), Some(1))
    );
    assert_eq!(source.next_run, Some(3000));

    // Channels from older profiles have a last fetch but no scheduled check totals.
    record_queue_result(&db, Provider::Telegram, telegram.id, 80, None).unwrap();
    record_queue_result(&db, Provider::Telegram, telegram.id, 40, None).unwrap();
    let snapshot = telegram_channels::snapshot(&db).unwrap();
    telegram_channels::validate(&snapshot, true).unwrap();
    telegram_channels::restore(&db, &snapshot).unwrap();
    let telegram = list(&db)
        .unwrap()
        .into_iter()
        .find(|source| source.provider == Provider::Telegram)
        .unwrap();
    assert_eq!(
        (telegram.last_run, telegram.last_added),
        (Some(20), Some(40))
    );
    set_mode(&db, Provider::Linkedin, linkedin.id, Mode::Paused, 100).unwrap();
    set_mode(&db, Provider::Telegram, telegram.id, Mode::Stopped, 100).unwrap();
    assert!(queued(&db).unwrap().is_empty());
}

#[test]
fn imports_board_post_and_acknowledges_it_in_one_transaction() {
    let mut db = store::open(std::path::Path::new(":memory:")).unwrap();
    let source = save(&mut db, &settings(Provider::Hh, "Rust"), 10).unwrap();
    let duplicate_source = save(&mut db, &settings(Provider::Hh, "Backend"), 10).unwrap();
    let mut original = posting("https://hh.ru/vacancy/42");
    original.skills.push(" \t ".into());
    for id in [source.id, duplicate_source.id] {
        let claim = vacancy_searches::claim(&db, id, 10, false)
            .unwrap()
            .unwrap();
        vacancy_searches::finish(&mut db, &claim, 20, std::slice::from_ref(&original), None)
            .unwrap();
        assert!(board_post_pending(&db, Provider::Hh, id, &original.url).unwrap());
    }
    assert!(
        pending_board(&db, Provider::Geekjob, source.id, 10)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        pending_board(&db, Provider::Hh, source.id, 10)
            .unwrap()
            .as_slice(),
        std::slice::from_ref(&original)
    );
    let reviewed = Draft {
        title: "Backend engineer".into(),
        skills: vec!["Rust".into()],
        ..original.clone()
    };
    let bad_review = Draft {
        title: String::new(),
        ..reviewed.clone()
    };
    assert!(
        save_board_post(
            &mut db,
            Provider::Hh,
            source.id,
            &original,
            &bad_review,
            Review::default(),
        )
        .is_err()
    );
    assert_eq!(get(&db, Provider::Hh, source.id).unwrap().pending, 1);
    assert!(
        save_board_post(
            &mut db,
            Provider::Hh,
            source.id,
            &original,
            &reviewed,
            Review {
                analysis: Some("Build internal tools"),
                ..Default::default()
            },
        )
        .unwrap()
    );
    assert!(
        !save_board_post(
            &mut db,
            Provider::Hh,
            source.id,
            &original,
            &reviewed,
            Review::default(),
        )
        .unwrap()
    );
    assert!(!board_post_pending(&db, Provider::Hh, duplicate_source.id, &original.url).unwrap());
    record(&db, Provider::Hh, source.id, 21, Some(2), 1, None).unwrap();
    let complete = get(&db, Provider::Hh, source.id).unwrap();
    assert_eq!(
        (
            complete.pending,
            complete.last_run,
            complete.last_found,
            complete.last_added
        ),
        (0, Some(21), Some(2), Some(1))
    );
    remove(&db, Provider::Hh, source.id).unwrap();
    let vacancy = store::library(&mut db).unwrap().vacancies.remove(0);
    assert_eq!(vacancy.title, "Backend engineer");
    let vacancy_source = intake::source(&db, vacancy.id.unwrap()).unwrap().unwrap();
    assert_eq!(vacancy_source.url, original.url);
    assert_eq!(
        vacancy_source.analysis.as_deref(),
        Some("Build internal tools")
    );
}

#[test]
fn pending_board_gives_unattempted_postings_a_turn_with_limit_one() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("pending.sqlite3");
    let mut db = store::open(&path).unwrap();
    let source = save(&mut db, &settings(Provider::Hh, "Rust"), 10).unwrap();
    let newest = posting("https://hh.ru/vacancy/43");
    let oldest = posting("https://hh.ru/vacancy/42");
    let claim = vacancy_searches::claim(&db, source.id, 10, false)
        .unwrap()
        .unwrap();
    vacancy_searches::finish(&mut db, &claim, 20, &[newest.clone(), oldest.clone()], None).unwrap();
    assert_eq!(
        pending_board(&db, Provider::Hh, source.id, 1)
            .unwrap()
            .as_slice(),
        std::slice::from_ref(&oldest)
    );
    mark_attempt(&db, Provider::Hh, source.id, &oldest.url, 30).unwrap();
    drop(db);

    let db = store::open(&path).unwrap();
    assert_eq!(
        pending_board(&db, Provider::Hh, source.id, 2).unwrap(),
        [newest, oldest]
    );
    assert_eq!(get(&db, Provider::Hh, source.id).unwrap().pending, 2);
}
