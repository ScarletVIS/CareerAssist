use super::*;
use crate::store;

fn settings(provider: Provider, query: &str) -> Settings {
    Settings {
        id: None,
        provider,
        linkedin_mode: None,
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
        application_url: None,
        published_at: None,
        metadata: None,
    }
}

#[test]
fn upgrades_v13_schedules_and_reopens_settings_with_pending_postings() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("scheduled.sqlite3");
    let mut old = store::open(&path).unwrap();
    linkedin_searches::save(&old, None, "Rust", 60, 25, false, 0).unwrap();
    let original = posting("https://www.linkedin.com/jobs/view/42");
    let claim = linkedin_searches::claim(&old, 1, 0, true).unwrap().unwrap();
    linkedin_searches::finish(&mut old, &claim, 100, &[original], true, None).unwrap();
    telegram_channels::save(&old, "@rust_jobs", 5, "Rust", true).unwrap();
    store::drop_v14_columns(&old);
    old.execute_batch("PRAGMA user_version=13").unwrap();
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
fn linkedin_description_count_only_includes_reviewable_jobs_awaiting_download() {
    let mut db = store::open(std::path::Path::new(":memory:")).unwrap();
    let source = save(&mut db, &settings(Provider::Linkedin, "Rust"), 10).unwrap();
    let claim = linkedin_searches::claim(&db, source.id, 10, false)
        .unwrap()
        .unwrap();
    let mut jobs: Vec<_> = (1..=5)
        .map(|id| posting(&format!("https://www.linkedin.com/jobs/view/{id}")))
        .collect();
    for job in &mut jobs[1..] {
        job.description.clear();
    }
    linkedin_searches::finish(&mut db, &claim, 20, &jobs, true, None).unwrap();
    let initial = get(&db, Provider::Linkedin, source.id).unwrap();
    assert_eq!((initial.pending, initial.linkedin_missing), (5, Some(4)));

    linkedin_searches::dismiss(&mut db, source.id, std::slice::from_ref(&jobs[1].url)).unwrap();
    intake::save(&mut db, &jobs[2]).unwrap();
    db.execute(
        "INSERT INTO linkedin_inbox_state(url,status) VALUES(?1,'hidden')",
        [&jobs[3].url],
    )
    .unwrap();
    let until = crate::linkedin_searches::now() + 3600;
    linkedin_searches::block_until(&db, until).unwrap();
    let paused = list(&db).unwrap().pop().unwrap();
    assert_eq!((paused.pending, paused.linkedin_missing), (3, Some(1)));
    assert_eq!(paused.blocked_until, Some(until));
    assert!(paused.last_error.is_none());
    assert_eq!(serde_json::to_value(paused).unwrap()["linkedinMissing"], 1);
    let hh = save(&mut db, &settings(Provider::Hh, "Rust"), 30).unwrap();
    assert!(
        serde_json::to_value(hh)
            .unwrap()
            .get("linkedinMissing")
            .is_none()
    );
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
        queued(&db, false).unwrap(),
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
    let tx = db.transaction().unwrap();
    telegram_channels::restore(&tx, &snapshot).unwrap();
    tx.commit().unwrap();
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
    assert!(queued(&db, false).unwrap().is_empty());
}

#[test]
fn board_queue_enriches_only_dates_and_does_not_reopen_consumed_entries() {
    let mut db = store::open(std::path::Path::new(":memory:")).unwrap();
    let provider = Provider::Lever;
    let mut config = settings(provider, "https://jobs.lever.co/team");
    let id = save(&mut db, &config, 0).unwrap().id;
    let original = posting("https://jobs.lever.co/team/abc");
    let mut current = original.clone();
    let scan = |db: &mut Connection, draft: &Draft| {
        let claim = vacancy_searches::claim(db, id, 0, true).unwrap().unwrap();
        vacancy_searches::finish(db, &claim, 10, std::slice::from_ref(draft), None).unwrap();
    };
    scan(&mut db, &original);
    mark_attempt(&db, provider, id, &original.url, 9).unwrap();
    current.description.clear();
    for day in ["2026-12-01", "2026-12-02", "2026-12-02"] {
        current.published_at = Some(day.into());
        scan(&mut db, &current);
    }
    let pending = pending_board(&db, provider, id, 1).unwrap();
    assert_eq!(pending[0].published_at.as_deref(), Some("2026-12-02"));
    assert_eq!(pending[0].description, original.description);
    assert_eq!(
        db.query_row("SELECT attempted_at FROM vacancy_search_post", [], |row| {
            row.get::<_, i64>(0)
        })
        .unwrap(),
        9
    );
    config.id = Some(id);
    config.filter = "tooling".into();
    save(&mut db, &config, 20).unwrap();
    assert!(
        save_board_post(
            &mut db,
            provider,
            id,
            &original,
            &original,
            Review::default()
        )
        .unwrap()
    );
    scan(&mut db, &current);
    current.published_at = Some("2026-12-03".into());
    scan(&mut db, &current);
    assert!(pending_board(&db, provider, id, 1).unwrap().is_empty());
    assert_eq!(store::publications::history(&db, None).unwrap().len(), 3);
    assert_eq!(store::library(&mut db).unwrap().vacancies.len(), 1);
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
        assert!(
            pending_board_draft(&db, Provider::Hh, id, &original.url)
                .unwrap()
                .is_some()
        );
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
    assert!(
        pending_board_draft(&db, Provider::Hh, duplicate_source.id, &original.url)
            .unwrap()
            .is_none()
    );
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
        pending_board_urls(&db, Provider::Hh, source.id, 1).unwrap(),
        [oldest.url.as_str()]
    );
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

#[test]
fn upgrades_v21_scheduled_queue_cooldown_and_inbox_without_reusing_deleted_ids() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("profile.sqlite");
    let db = store::open_v20_fixture(&path);
    db.execute_batch(include_str!("../../schema-v21.sql"))
        .unwrap();
    let post = posting("https://hh.ru/vacancy/42");
    db.execute_batch(
        "INSERT INTO vacancy_search(id,provider,input,contact,interval_minutes,result_limit,enabled,next_at,last_found)
         VALUES(1,'hh','Rust','',30,20,0,3000,1),(2,'geekjob','backend',NULL,30,20,1,3000,NULL);
         DELETE FROM vacancy_search WHERE id=2;
         UPDATE vacancy_source_cooldown SET blocked_until=100 WHERE provider='hh';
         INSERT INTO vacancy(id,title,company) VALUES(1,'Engineer','Test');
         INSERT INTO vacancy_inbox(vacancy_id,provider,status) VALUES(1,'linkedin','favorite');"
    ).unwrap();
    db.execute(
        "INSERT INTO vacancy_search_post(search_id,url,draft,attempted_at) VALUES(1,?1,?2,3)",
        params![post.url, serde_json::to_string(&post).unwrap()],
    )
    .unwrap();
    drop(db);

    let mut db = store::open(&path).unwrap();
    let saved = get(&db, Provider::Hh, 1).unwrap();
    assert_eq!(
        (saved.mode, saved.last_found, saved.pending),
        (Mode::Paused, Some(1), 1)
    );
    assert!(saved.filter.is_empty());
    assert_eq!(pending_board(&db, Provider::Hh, 1, 1).unwrap(), [post]);
    assert_eq!(
        db.query_row("SELECT attempted_at FROM vacancy_search_post", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        3
    );
    assert_eq!(
        vacancy_searches::blocked_until(&db, vacancy_searches::Provider::Hh).unwrap(),
        100
    );
    assert_eq!(vacancy_inbox::favorite_ids(&db).unwrap(), [1]);
    let new_source = save(
        &mut db,
        &settings(Provider::Lever, "https://jobs.lever.co/acme"),
        100,
    )
    .unwrap();
    assert!(new_source.id > 2);
    remove(&db, Provider::Hh, 1).unwrap();
    assert_eq!(
        db.query_row("SELECT count(*) FROM vacancy_search_post", [], |r| r
            .get::<_, usize>(0))
            .unwrap(),
        0
    );
    assert_eq!(
        db.query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |r| {
            r.get::<_, usize>(0)
        })
        .unwrap(),
        0
    );
}

#[test]
fn company_schedules_reopen_and_import_filtered_postings_without_ai_or_duplicates() {
    for (provider, board, job) in [
        (
            Provider::Ashby,
            "https://jobs.ashbyhq.com/acme",
            "https://jobs.ashbyhq.com/acme/one",
        ),
        (
            Provider::Greenhouse,
            "https://job-boards.greenhouse.io/acme",
            "https://career.example/jobs/one",
        ),
        (
            Provider::Lever,
            "https://jobs.eu.lever.co/acme",
            "https://jobs.eu.lever.co/acme/one",
        ),
    ] {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("profile.sqlite");
        let mut db = store::open(&path).unwrap();
        let mut config = settings(provider, board);
        config.filter = " PHP ".into();
        let source = save(&mut db, &config, 1).unwrap();
        let claim = vacancy_searches::claim(&db, source.id, 1, false)
            .unwrap()
            .unwrap();
        assert_eq!(claim.filter, "PHP");
        let first = posting(job);
        let second = posting(&format!("{job}-two"));
        let mut still_matches = posting(&format!("{job}-three"));
        still_matches.title = "PHP and Rust".into();
        vacancy_searches::finish(
            &mut db,
            &claim,
            2,
            &[first.clone(), second.clone(), still_matches.clone()],
            None,
        )
        .unwrap();
        drop(db);

        let mut db = store::open(&path).unwrap();
        assert_eq!(queued(&db, true).unwrap(), [(provider, source.id)]);
        assert!(
            save_board_post(
                &mut db,
                provider,
                source.id,
                &first,
                &first,
                Review::default()
            )
            .unwrap()
        );
        let saved = store::library(&mut db).unwrap().vacancies.remove(0);
        let source_data = intake::source(&db, saved.id.unwrap()).unwrap().unwrap();
        assert_eq!(
            (source_data.url, source_data.description),
            (first.url.clone(), first.description)
        );
        assert!(source_data.analysis.is_none());
        assert_eq!(
            db.query_row("SELECT provider FROM vacancy_inbox", [], |row| row
                .get::<_, Provider>(0))
                .unwrap(),
            provider
        );
        config.id = Some(source.id);
        config.filter = "Rust".into();
        let updated = save(&mut db, &config, 3).unwrap();
        assert_eq!(
            (updated.id, updated.next_run, updated.pending),
            (source.id, Some(3), 1)
        );
        let next = vacancy_searches::claim(&db, updated.id, 3, false)
            .unwrap()
            .unwrap();
        assert_eq!(next.filter, "Rust");
        assert!(next.known.contains(&first.url));
        assert!(!next.known.contains(&second.url));
        assert!(next.known.contains(&still_matches.url));
        assert_eq!(
            pending_board(&db, provider, source.id, 100).unwrap(),
            [still_matches]
        );
        set_mode(&db, provider, updated.id, Mode::Paused, 4).unwrap();
        assert!(due(&db, 4).unwrap().is_empty());
    }
}

#[test]
fn catalog_links_hide_only_matching_queue_entries_and_recheck_in_flight_saves() {
    let mut db = store::open(std::path::Path::new(":memory:")).unwrap();
    for (provider, url, other, shared) in [
        (
            Provider::Linkedin,
            "https://www.linkedin.com/jobs/view/42",
            "https://www.linkedin.com/jobs/view/43",
            "https://www.linkedin.com/jobs/search-results/?currentJobId=42&trackingId=abc",
        ),
        (
            Provider::Hh,
            "https://hh.ru/vacancy/42",
            "https://hh.ru/vacancy/43",
            "https://krsk.hh.ru/vacancy/42?from=search",
        ),
    ] {
        let source = save(&mut db, &settings(provider, "Rust"), 10).unwrap();
        let rows = [posting(url), posting(other)];
        let id = source.id;
        if provider == Provider::Linkedin {
            let claim = linkedin_searches::claim(&db, id, 10, false)
                .unwrap()
                .unwrap();
            linkedin_searches::finish(&mut db, &claim, 20, &rows, true, None).unwrap();
        } else {
            let claim = vacancy_searches::claim(&db, id, 10, false)
                .unwrap()
                .unwrap();
            vacancy_searches::finish(&mut db, &claim, 20, &rows, None).unwrap();
        }
        assert_eq!(get(&db, provider, id).unwrap().pending, 2);
        let job = store::Job {
            id: None,
            title: "Engineer".into(),
            company: "Example".into(),
            skills: vec!["Rust".into()],
        };
        let saved = store::catalog::import(
            &mut db,
            "https://jobs.example",
            42,
            job,
            "Shared posting",
            Some(shared),
        )
        .unwrap();
        assert_eq!(get(&db, provider, id).unwrap().pending, 1);
        assert!(
            pending_board_draft(&db, provider, id, url)
                .unwrap()
                .is_none()
        );
        assert_eq!(
            pending_board(&db, provider, id, 10).unwrap(),
            [rows[1].clone()]
        );
        assert!(
            !save_board_post(&mut db, provider, id, &rows[0], &rows[0], Review::default()).unwrap()
        );
        let inbox = if provider == Provider::Linkedin {
            assert_eq!(
                linkedin_searches::count_reviewable(&db, id, &[url.into()]).unwrap(),
                0
            );
            linkedin_searches::inbox(&db, id).unwrap()
        } else {
            vacancy_searches::inbox(&db, id).unwrap()
        };
        assert_eq!(inbox, [rows[1].clone()]);
        store::delete_job(&mut db, saved.id).unwrap();
        assert_eq!(get(&db, provider, id).unwrap().pending, 2);
    }
}

#[test]
fn upgrades_v40_without_replaying_jobs_or_changing_reports_and_favorites() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("v40.sqlite");
    let mut db = Connection::open(&path).unwrap();
    db.execute_batch("PRAGMA foreign_keys=ON").unwrap();
    let tx = db.transaction().unwrap();
    store::migrate_through_v40(&tx, 0).unwrap();
    tx.commit().unwrap();
    db.execute_batch(
        "INSERT INTO vacancy VALUES(1,'Engineer','Example');
         INSERT INTO skill VALUES(1,'SQL','sql');
         INSERT INTO vacancy_skill VALUES(1,1);
         INSERT INTO story VALUES(1,'Case','Action','Result');
         INSERT INTO story_skill VALUES(1,1);
         UPDATE vacancy_age SET added_at=1;
         INSERT INTO vacancy_inbox VALUES(1,'talanto','favorite');
         INSERT INTO vacancy_listing VALUES(1,'example','engineer','','himalayas.app','intake','web:himalayas.app');
         INSERT INTO vacancy(id,title,company) VALUES(2,'Rust','Example');
         INSERT INTO vacancy_intake(vacancy_id,title,company,skills,description,url)
            VALUES(2,'Rust','Example','[]','Apply: https://himalayas.app/companies/example/jobs/rust','http://t.me/example_jobs/123');
         INSERT INTO telegram_channel(id,channel,interval_minutes,filter,enabled)
            VALUES(1,'example_jobs',60,'',0);
         INSERT INTO telegram_channel_post(channel_id,url,post_id,title,description)
            VALUES(1,'https://t.me/example_jobs/124',124,'Rust','Apply: https://himalayas.app/companies/example/jobs/rust');
         INSERT INTO vacancy_search(id,provider,input,contact,interval_minutes,result_limit,enabled,next_at,catalog_cursor)
            VALUES(1,'hh','Rust','',30,20,1,100,'cursor');
         INSERT INTO vacancy_search_post(search_id,url,draft) VALUES(1,'https://hh.ru/vacancy/42','{}');
         INSERT INTO document_version(id,kind,body) VALUES(1,'resume','Example');
         UPDATE external_apply_rule SET enabled=1,search_id=1,resume_id=1;
         CREATE TABLE vacancy_inbox_v40(conflict INTEGER);"
    ).unwrap();
    let before = store::report(&mut db, 1).unwrap();
    // Fail late in the migration, after the schedule and queue have been rebuilt.
    assert!(store::initialize(&mut db).is_err());
    assert_eq!(
        db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        40
    );
    db.execute_batch("DROP TABLE vacancy_inbox_v40").unwrap();
    drop(db);
    for _ in 0..2 {
        let mut db = store::open(&path).unwrap();
        assert_eq!(store::report(&mut db, 1).unwrap(), before);
        assert_eq!(vacancy_inbox::favorite_ids(&db).unwrap(), [1]);
        assert_eq!(get(&db, Provider::Hh, 1).unwrap().pending, 1);
        assert!(
            db.query_row(
                "SELECT NOT EXISTS(SELECT 1 FROM archived_vacancy)
                AND NOT EXISTS(SELECT 1 FROM pragma_foreign_key_check)
                AND NOT EXISTS(SELECT 1 FROM external_apply_job)
                AND EXISTS(SELECT 1 FROM external_apply_rule WHERE enabled=1 AND search_id=1)
                AND EXISTS(SELECT 1 FROM vacancy_search WHERE catalog_cursor='cursor')
                AND EXISTS(SELECT 1 FROM vacancy_exchange_key WHERE vacancy_id=2 AND kind='url'
                    AND value='https://himalayas.app/companies/example/jobs/rust')
                AND EXISTS(SELECT 1 FROM telegram_channel_post WHERE post_id=124 AND dismissed=1)
                AND EXISTS(SELECT 1 FROM vacancy_listing WHERE source_key='himalayas')",
                [],
                |r| r.get::<_, bool>(0)
            )
            .unwrap()
        );
        assert_eq!(
            vacancy_searches::blocked_until(&db, vacancy_searches::Provider::Himalayas).unwrap(),
            0
        );
    }
}

#[test]
fn talanto_reopens_queue_rejects_other_hosts_and_remembers_reviewed_urls() {
    check_catalog_queue(
        Provider::Talanto,
        "Rust",
        posting("https://talanto.work/jobs/01234567-89ab-4cde-b012-3456789abcde"),
        "https://talanto.work.example/jobs/01234567-89ab-4cde-b012-3456789abcde",
    );
}

#[test]
fn himalayas_reopens_queue_rejects_other_hosts_and_remembers_reviewed_urls() {
    let url = "https://himalayas.app/companies/example/jobs/rust-engineer";
    let row = Draft {
        skills: vec![],
        application_url: Some(format!("{url}?utm_source=api")),
        metadata: Some(intake::Metadata {
            work_format: "remote".into(),
            ..Default::default()
        }),
        ..posting(url)
    };
    check_catalog_queue(
        Provider::Himalayas,
        "https://himalayas.app/jobs",
        row,
        "https://himalayas.app.example/companies/example/jobs/rust-engineer",
    );
}

fn check_catalog_queue(provider: Provider, query: &str, row: Draft, invalid: &str) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("catalog.sqlite");
    let mut db = store::open(&path).unwrap();
    let id = save(&mut db, &settings(provider, query), 10).unwrap().id;
    let claim = vacancy_searches::claim(&db, id, 10, false)
        .unwrap()
        .unwrap();
    let wrong = posting(invalid);
    assert!(vacancy_searches::finish(&mut db, &claim, 20, &[wrong, row.clone()], None).is_err());
    assert_eq!(get(&db, provider, id).unwrap().pending, 0);
    vacancy_searches::finish(&mut db, &claim, 20, std::slice::from_ref(&row), None).unwrap();
    drop(db);

    let mut db = store::open(&path).unwrap();
    assert!(provider.can_import_without_ai());
    assert_eq!(queued(&db, true).unwrap(), [(provider, id)]);
    assert_eq!(
        pending_board(&db, provider, id, 1).unwrap(),
        std::slice::from_ref(&row)
    );
    assert!(save_board_post(&mut db, provider, id, &row, &row, Review::default()).unwrap());
    let next = vacancy_searches::claim(&db, id, 2000, false)
        .unwrap()
        .unwrap();
    assert!(next.known.contains(&row.url));
    vacancy_searches::finish(&mut db, &next, 2001, &[row], None).unwrap();
    assert_eq!(get(&db, provider, id).unwrap().pending, 0);
    assert_eq!(
        db.query_row("SELECT provider FROM vacancy_inbox", [], |r| r
            .get::<_, Provider>(0))
            .unwrap(),
        provider
    );
}

#[test]
fn three_hundred_channels_share_the_interval_and_manual_checks_can_run_early() {
    let mut db = store::open(std::path::Path::new(":memory:")).unwrap();
    let mut batch = (0..300)
        .map(|index| TelegramSource {
            channel: format!("demo_jobs_{index}"),
            name: format!("Demo {index}"),
        })
        .collect::<Vec<_>>();
    batch.push(TelegramSource {
        channel: "demo_jobs_42".into(),
        name: "Duplicate".into(),
    });
    let added = add_telegram_sources(&mut db, &batch, "", 60, 5).unwrap();
    assert_eq!(added.len(), 300);
    let first = added[0].next_run.unwrap();
    for (index, item) in added.iter().enumerate() {
        assert_eq!(item.next_run, Some(first + index as i64 * 12));
        assert_eq!(item.last_run, None);
    }
    assert_eq!(
        due(&db, first).unwrap(),
        [(Provider::Telegram, added[0].id)]
    );
    assert_eq!(telegram_channels::due(&db, first).unwrap(), ["demo_jobs_0"]);
    assert_eq!(due(&db, first + 12).unwrap().len(), 2);
    assert_eq!(due(&db, first + 3599).unwrap().len(), 300);
    let channel = "demo_jobs_299";
    assert!(
        telegram_channels::begin(&db, channel, first, false)
            .unwrap()
            .is_none()
    );
    let manual = telegram_channels::begin(&db, channel, first, true)
        .unwrap()
        .unwrap();
    telegram_channels::complete(&mut db, &manual, first, Ok(&[])).unwrap();
    assert_eq!(
        get(&db, Provider::Telegram, manual.id).unwrap().next_run,
        Some(first + 3600)
    );
    let saved = store::backup::export(&mut db).unwrap();
    store::backup::restore(&mut db, &saved).unwrap();
    let restored = list(&db).unwrap();
    assert_eq!(restored.len(), 300);
    assert_eq!(
        restored.iter().filter(|s| s.last_run.is_none()).count(),
        299
    );
    assert_eq!(
        restored.iter().filter(|s| s.next_run.is_some()).count(),
        300
    );
}

#[test]
fn telegram_queue_error_before_refetch_keeps_backup_restorable() {
    let mut db = store::open(std::path::Path::new(":memory:")).unwrap();
    let mut input = settings(Provider::Telegram, "demo_jobs");
    let item = save(&mut db, &input, 100).unwrap();
    let check = telegram_channels::begin(&db, "demo_jobs", 100, false)
        .unwrap()
        .unwrap();
    let post = posting("https://t.me/demo_jobs/1");
    telegram_channels::complete(&mut db, &check, 101, Ok(&[post])).unwrap();
    input.id = Some(item.id);
    input.filter = "tooling".into();
    assert_eq!(save(&mut db, &input, 102).unwrap().pending, 1);

    record_queue_result(&db, Provider::Telegram, item.id, 0, Some("AI")).unwrap();
    let backup = store::backup::export(&mut db).unwrap();
    let mut restored = store::open(std::path::Path::new(":memory:")).unwrap();
    store::backup::restore(&mut restored, &backup).unwrap();
    let source = list(&restored).unwrap().pop().unwrap();
    assert_eq!(source.filter, "tooling");
    assert_eq!(source.pending, 1);
    assert_eq!(
        due(&restored, 103).unwrap(),
        [(Provider::Telegram, source.id)]
    );
}

#[test]
fn telegram_failed_fetch_retries_in_five_minutes_even_after_ai_and_reopen() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("retry.sqlite3");
    let mut db = store::open(&path).unwrap();
    let mut input = settings(Provider::Telegram, "demo_jobs");
    let item = save(&mut db, &input, 100).unwrap();
    let check = telegram_channels::begin(&db, "demo_jobs", 100, false)
        .unwrap()
        .unwrap();
    telegram_channels::complete(&mut db, &check, 101, Err("Unavailable")).unwrap();
    record_queue_result(&db, Provider::Telegram, item.id, 0, Some("AI")).unwrap();
    record_queue_result(&db, Provider::Telegram, item.id, 0, None).unwrap();
    assert_eq!(
        get(&db, Provider::Telegram, item.id)
            .unwrap()
            .last_error
            .as_deref(),
        Some("Unavailable")
    );
    input.id = Some(item.id);
    input.interval = 60;
    assert_eq!(save(&mut db, &input, 102).unwrap().next_run, Some(401));
    set_mode(&db, Provider::Telegram, item.id, Mode::Paused, 103).unwrap();
    assert!(due(&db, 500).unwrap().is_empty());
    set_mode(&db, Provider::Telegram, item.id, Mode::Active, 104).unwrap();
    drop(db);
    let mut db = store::open(&path).unwrap();
    assert_eq!(
        get(&db, Provider::Telegram, item.id).unwrap().next_run,
        Some(401)
    );
    assert!(due(&db, 400).unwrap().is_empty());
    assert!(
        telegram_channels::begin(&db, "demo_jobs", 400, false)
            .unwrap()
            .is_none()
    );
    assert_eq!(due(&db, 401).unwrap(), [(Provider::Telegram, item.id)]);
    let retry = telegram_channels::begin(&db, "demo_jobs", 401, false)
        .unwrap()
        .unwrap();
    telegram_channels::complete(&mut db, &retry, 402, Ok(&[])).unwrap();
    telegram_channels::record_analysis_error(&db, &retry, "AI").unwrap();
    assert_eq!(
        get(&db, Provider::Telegram, item.id).unwrap().next_run,
        Some(4002)
    );
    input.interval = 10;
    assert_eq!(save(&mut db, &input, 403).unwrap().next_run, Some(1002));
    input.filter = "Rust".into();
    assert!(save(&mut db, &input, 403).unwrap().next_run.is_none());
    assert_eq!(due(&db, 403).unwrap(), [(Provider::Telegram, item.id)]);
}

#[test]
fn telegram_directory_creates_only_new_sources_and_preserves_existing_settings_on_reopen() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("directory.sqlite3");
    let mut db = store::open(&path).unwrap();
    let old = save(&mut db, &settings(Provider::Telegram, "@some_jobs"), 0).unwrap();
    set_mode(&db, Provider::Telegram, old.id, Mode::Stopped, 10).unwrap();
    let batch =
        ["Some_Jobs", "design_jobs", "Design_Jobs", "qa_jobs"].map(|channel| TelegramSource {
            channel: channel.into(),
            name: format!("Jobs • {channel}"),
        });
    let added = add_telegram_sources(&mut db, &batch, "Go | QA", 90, 5).unwrap();
    assert_eq!(added.len(), 2);
    assert_eq!(added[0].query, "https://t.me/design_jobs");
    assert_eq!(added[1].name, "Jobs • qa_jobs");
    assert!(
        add_telegram_sources(&mut db, &batch, "other", 5, 1)
            .unwrap()
            .is_empty()
    );
    drop(db);

    let db = store::open(&path).unwrap();
    let rows = list(&db).unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].mode, Mode::Stopped);
    assert_eq!(rows[0].name, old.name);
    assert_eq!(rows[0].filter, old.filter);
    assert_eq!(rows[0].interval, old.interval);
    for row in &rows[1..] {
        assert_eq!(row.mode, Mode::Active);
        assert_eq!(row.filter, "Go\x1fQA");
        assert_eq!((row.interval, row.limit), (90, 5));
    }
}

#[test]
fn telegram_directory_rejects_invalid_settings_and_rolls_back_the_whole_batch() {
    let mut db = store::open(std::path::Path::new(":memory:")).unwrap();
    let batch = ["valid_jobs", "https://t.me/channel/5"].map(|channel| TelegramSource {
        channel: channel.into(),
        name: channel.into(),
    });
    assert!(add_telegram_sources(&mut db, &[], "", 60, 20).is_err());
    assert!(add_telegram_sources(&mut db, &batch[..1], "", 4, 20).is_err());
    assert!(add_telegram_sources(&mut db, &batch[..1], "", 60, 101).is_err());
    assert!(add_telegram_sources(&mut db, &batch[..1], "a\nb", 60, 20).is_err());
    assert!(add_telegram_sources(&mut db, &batch, "", 60, 20).is_err());
    assert!(list(&db).unwrap().is_empty());
}

#[test]
fn telegram_alternatives_filter_new_and_queued_posts_consistently() {
    let mut db = store::open(std::path::Path::new(":memory:")).unwrap();
    let mut config = settings(Provider::Telegram, "@test_jobs");
    config.filter = "Go\x1fАналитик\x1fC++".into();
    let saved = save(&mut db, &config, 0).unwrap();
    let check = telegram_channels::begin(&db, "test_jobs", 1, false)
        .unwrap()
        .unwrap();
    let drafts: Vec<_> = [
        "#GO разработчик",
        "АНАЛИТИК данных",
        "Django Engineer",
        "C++ Developer",
        "Google Developer",
    ]
    .iter()
    .enumerate()
    .map(|(i, text)| {
        let mut draft = posting(&format!("https://t.me/test_jobs/{}", i + 1));
        draft.description = text.to_string();
        draft
    })
    .collect();
    let counts = telegram_channels::complete(&mut db, &check, 2, Ok(&drafts)).unwrap();
    assert_eq!(counts.added, 3);
    let repeat = telegram_channels::complete(&mut db, &check, 3, Ok(&drafts)).unwrap();
    assert_eq!((repeat.added, repeat.existing), (0, 3));
    record(
        &db,
        Provider::Telegram,
        saved.id,
        3,
        Some(repeat.existing),
        0,
        None,
    )
    .unwrap();
    assert_eq!(
        get(&db, Provider::Telegram, saved.id).unwrap().last_found,
        Some(3)
    );
    config.id = Some(saved.id);
    config.filter = "QA\x1fgo".into();
    let updated = save(&mut db, &config, 4).unwrap();
    assert_eq!(updated.pending, 1);
    assert_eq!(
        (updated.last_run, updated.last_found, updated.last_added),
        (None, None, None)
    );
    assert_eq!(
        telegram_channels::pending(&db, "test_jobs").unwrap()[0].description,
        "#GO разработчик"
    );
    telegram_channels::save(&db, "test_jobs", 30, "QA\x1fРусский", true).unwrap();
    assert_eq!(get(&db, Provider::Telegram, saved.id).unwrap().pending, 0);
    assert!(telegram_channels::matches_filter("Django", "go"));
    assert!(telegram_channels::matches_filter("Developer", ""));
    assert!(!telegram_channels::matches_filter(
        "Developer",
        "devel|oper"
    ));
}

#[test]
fn telegram_backup_keeps_literal_pipes_distinct_from_directory_alternatives() {
    let mut db = store::open(std::path::Path::new(":memory:")).unwrap();
    let mut legacy = settings(Provider::Telegram, "existing_jobs");
    legacy.filter = "Go | Python".into();
    save(&mut db, &legacy, 0).unwrap();
    let entries = [TelegramSource {
        channel: "directory_jobs".into(),
        name: "Directory".into(),
    }];
    let added = add_telegram_sources(&mut db, &entries, "Go | Python", 60, 10).unwrap();
    assert_eq!(added[0].filter, "Go\x1fPython");
    let snapshot = store::backup::export(&mut db).unwrap();
    let mut restored = store::open(std::path::Path::new(":memory:")).unwrap();
    store::backup::restore(&mut restored, &snapshot).unwrap();
    for (channel, filter, expected) in [
        ("existing_jobs", "Go | Python", 1),
        ("directory_jobs", "Go\x1fPython", 2),
    ] {
        let check = telegram_channels::begin(&restored, channel, 1, false)
            .unwrap()
            .unwrap();
        assert_eq!(
            get(&restored, Provider::Telegram, check.id).unwrap().filter,
            filter
        );
        let mut one = posting(&format!("https://t.me/{channel}/1"));
        one.description = "Python developer".into();
        let mut both = posting(&format!("https://t.me/{channel}/2"));
        both.description = "Go | Python developer".into();
        let scan = telegram_channels::complete(&mut restored, &check, 2, Ok(&[one, both])).unwrap();
        assert_eq!(scan.added + scan.existing, expected);
    }
}

#[test]
fn captcha_pauses_only_the_affected_search_and_survives_analysis_and_restart() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("schedules.db");
    let mut db = store::open(&path).unwrap();
    let hh = save(&mut db, &settings(Provider::Hh, "Rust"), 10).unwrap();
    let other = save(&mut db, &settings(Provider::Hh, "Python"), 10).unwrap();
    let li = save(&mut db, &settings(Provider::Linkedin, "SQL"), 10).unwrap();
    let claim = vacancy_searches::claim(&db, hh.id, 10, false)
        .unwrap()
        .unwrap();
    vacancy_searches::finish(&mut db, &claim, 11, &[], Some(crate::headhunter::CAPTCHA)).unwrap();
    let claim = linkedin_searches::claim(&db, li.id, 10, false)
        .unwrap()
        .unwrap();
    let job = posting("https://www.linkedin.com/jobs/view/34");
    linkedin_searches::finish(
        &mut db,
        &claim,
        11,
        &[job],
        false,
        Some(crate::linkedin::CAPTCHA),
    )
    .unwrap();
    record_queue_result(&db, Provider::Hh, hh.id, 1, None).unwrap();
    record(
        &db,
        Provider::Linkedin,
        li.id,
        12,
        Some(1),
        0,
        Some("AI error"),
    )
    .unwrap();
    drop(db);
    let mut db = store::open(&path).unwrap();
    assert_eq!(due(&db, 10000).unwrap(), [(Provider::Hh, other.id)]);
    assert!(queued(&db, false).unwrap().is_empty());
    let hh_id = hh.id;
    for (source, error) in [
        (hh, crate::headhunter::CAPTCHA),
        (li, crate::linkedin::CAPTCHA),
    ] {
        let current = get(&db, source.provider, source.id).unwrap();
        assert_eq!(current.mode, Mode::Paused);
        assert_eq!(current.last_error.as_deref(), Some(error));
        assert!(current.next_run.is_none());
        if source.provider == Provider::Linkedin {
            assert_eq!(current.pending, 1);
        }
        let resumed = set_mode(&db, source.provider, source.id, Mode::Active, 10001).unwrap();
        assert!(resumed.last_error.is_none());
    }
    let claim = vacancy_searches::claim(&db, hh_id, 10002, false)
        .unwrap()
        .unwrap();
    vacancy_searches::finish(&mut db, &claim, 10003, &[], None).unwrap();
    assert!(get(&db, Provider::Hh, hh_id).unwrap().last_error.is_none());
}

#[test]
fn changing_linkedin_access_resets_scan_state_but_keeps_the_inbox() {
    use linkedin_searches as li;
    let mut db = store::open(std::path::Path::new(":memory:")).unwrap();
    let mut edit = settings(Provider::Linkedin, "Rust");
    let id = save(&mut db, &edit, 10).unwrap().id;
    let mut job = posting("https://www.linkedin.com/jobs/view/42");
    job.description.clear();
    let claim = li::claim(&db, id, 10, false).unwrap().unwrap();
    li::finish(&mut db, &claim, 11, &[job], true, None).unwrap();
    let stale = li::claim(&db, id, 12, true).unwrap().unwrap();
    let stale_detail = li::next_detail(&db, 12).unwrap().unwrap();
    assert_eq!(stale.checkpoint.len(), 1);
    edit.id = Some(id);
    edit.linkedin_mode = Some(LinkedinMode::Account);
    assert!(save(&mut db, &edit, 12).is_err());
    assert_eq!(li::mode(&db, id).unwrap(), LinkedinMode::Public);
    db.execute("INSERT INTO linkedin_connection VALUES(1,'profile',0)", [])
        .unwrap();
    let account = save(&mut db, &edit, 13).unwrap();
    assert_eq!(account.pending, 1);
    assert_eq!(account.next_run, Some(13));
    assert_eq!(
        serde_json::to_value(&account).unwrap()["linkedinMode"],
        "account"
    );
    assert!(
        li::finish(&mut db, &stale, 14, &[], true, None)
            .unwrap()
            .is_none()
    );
    assert!(!li::finish_detail(&mut db, &stale_detail, 14).unwrap());
    let current = li::claim(&db, id, 14, false).unwrap().unwrap();
    assert_eq!(current.linkedin_mode, LinkedinMode::Account);
    assert!(current.checkpoint.is_empty() && current.staged.is_empty());
    edit.linkedin_mode = None;
    edit.name = "Updated name".into();
    assert_eq!(
        save(&mut db, &edit, 15).unwrap().linkedin_mode,
        LinkedinMode::Account
    );
    let detail = li::next_detail(&db, 16).unwrap().unwrap();
    assert_eq!(detail.linkedin_mode, LinkedinMode::Account);
    let login = crate::linkedin_browser::LOGIN;
    assert!(li::pause_detail_for_login(&mut db, &detail, 16, login).unwrap());
    assert!(!li::pause_detail_for_login(&mut db, &detail, 17, login).unwrap());
    assert!(li::next_detail(&db, 17).unwrap().is_none());
    record_queue_result(&db, Provider::Linkedin, id, 0, None).unwrap();
    record(&db, Provider::Linkedin, id, 17, None, 0, Some("late")).unwrap();
    let paused = get(&db, Provider::Linkedin, id).unwrap();
    assert_eq!(paused.mode, Mode::Paused);
    assert_eq!(paused.last_error.as_deref(), Some(login));
    db.execute("UPDATE linkedin_connection SET needs_login=1", [])
        .unwrap();
    assert!(set_mode(&db, Provider::Linkedin, id, Mode::Active, 17).is_err());
    db.execute("UPDATE linkedin_connection SET needs_login=0", [])
        .unwrap();
    let active = set_mode(&db, Provider::Linkedin, id, Mode::Active, 18).unwrap();
    assert!(active.last_error.is_none());
    assert_eq!(li::next_detail(&db, 18).unwrap().unwrap().search_id, id);
    edit.linkedin_mode = Some(LinkedinMode::Public);
    assert_eq!(save(&mut db, &edit, 19).unwrap().pending, 1);
    assert!(!li::pause_detail_for_login(&mut db, &detail, 19, login).unwrap());
    li::pause_for_login(&db, id, login).unwrap();
    assert_eq!(get(&db, Provider::Linkedin, id).unwrap().mode, Mode::Active);
}

#[test]
fn linkedin_recommendations_survive_restart_and_pause_for_login_or_profile_change() {
    use linkedin_searches as li;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("schedules.sqlite");
    let mut db = store::open(&path).unwrap();
    let mut request = settings(Provider::Linkedin, "");
    assert!(save(&mut db, &request, 1).is_err());
    request.linkedin_mode = Some(LinkedinMode::Recommendations);
    assert!(save(&mut db, &request, 1).is_err());
    db.execute("INSERT INTO linkedin_connection VALUES(1,'first',0)", [])
        .unwrap();
    let id = save(&mut db, &request, 1).unwrap().id;
    request.query = "Rust".into();
    assert!(save(&mut db, &request, 1).is_err());
    request.linkedin_mode = None;
    let public = save(&mut db, &request, 1).unwrap().id;
    request.id = Some(id);
    request.linkedin_mode = Some(LinkedinMode::Account);
    assert!(save(&mut db, &request, 1).is_err());
    li::block_until(&db, 9).unwrap();
    drop(db);

    let mut db = store::open(&path).unwrap();
    assert!(due(&db, 8).unwrap().is_empty());
    assert_eq!(due(&db, 9).unwrap().len(), 2);
    let claim = li::claim(&db, id, 9, false).unwrap().unwrap();
    assert!(claim.input.is_empty());
    assert_eq!(claim.linkedin_mode, LinkedinMode::Recommendations);
    let login = crate::linkedin_browser::LOGIN;
    li::finish(&mut db, &claim, 10, &[], false, Some(login)).unwrap();
    let paused = get(&db, Provider::Linkedin, id).unwrap();
    assert_eq!(paused.mode, Mode::Paused);
    assert_eq!(paused.last_error.as_deref(), Some(login));
    for sql in [
        "UPDATE linkedin_connection SET profile='second'",
        "UPDATE collection_restore_state SET revision='restored'",
    ] {
        set_mode(&db, Provider::Linkedin, id, Mode::Active, 2000).unwrap();
        let stale = li::claim(&db, id, 2000, false).unwrap().unwrap();
        db.execute(sql, []).unwrap();
        assert!(
            li::finish(&mut db, &stale, 2000, &[], true, None)
                .unwrap()
                .is_none()
        );
        assert_eq!(get(&db, Provider::Linkedin, id).unwrap().mode, Mode::Paused);
        assert_eq!(due(&db, 2000).unwrap(), [(Provider::Linkedin, public)]);
    }
    assert!(set_mode(&db, Provider::Linkedin, id, Mode::Active, 2000).is_err());
}

#[test]
fn linkedin_editor_can_reactivate_a_stopped_account_schedule_without_changing_its_mode() {
    let mut db = store::open(std::path::Path::new(":memory:")).unwrap();
    db.execute("INSERT INTO linkedin_connection VALUES(1,'profile',0)", [])
        .unwrap();
    let mut request = settings(Provider::Linkedin, "Rust");
    request.linkedin_mode = Some(LinkedinMode::Account);
    let id = save(&mut db, &request, 0).unwrap().id;
    set_mode(&db, Provider::Linkedin, id, Mode::Stopped, 1).unwrap();
    linkedin_searches::save_with_mode(&db, Some(id), "Rust", 30, 20, false, 2, None).unwrap();
    assert_eq!(
        get(&db, Provider::Linkedin, id).unwrap().mode,
        Mode::Stopped
    );
    linkedin_searches::save_with_mode(&db, Some(id), "Rust", 30, 20, true, 3, None).unwrap();
    let resumed = get(&db, Provider::Linkedin, id).unwrap();
    assert_eq!(resumed.mode, Mode::Active);
    assert_eq!(resumed.linkedin_mode, LinkedinMode::Account);
    assert_eq!(due(&db, 1803).unwrap(), [(Provider::Linkedin, id)]);
}
