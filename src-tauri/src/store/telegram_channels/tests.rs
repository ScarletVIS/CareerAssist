use super::*;
use crate::store::{self, intake};
use std::path::Path;

const LONG: &str = "Rust engineer for a distributed infrastructure team. Build observable services, review system designs, and maintain reliable deployment pipelines with a small platform team.";

fn listing(channel: &str, post_id: i64, description: &str) -> Draft {
    Draft {
        title: description.lines().next().unwrap().to_owned(),
        description: description.into(),
        url: format!("https://t.me/{channel}/{post_id}"),
        company: String::new(),
        skills: Vec::new(),
        application_url: None,
        published_at: None,
        metadata: None,
    }
}

fn open() -> Connection {
    store::open(Path::new(":memory:")).unwrap()
}

#[test]
fn queued_urls_follow_the_scan_order_and_recheck_imports_and_revision_before_analysis() {
    let mut conn = open();
    let channel = "engineering_jobs";
    save(&conn, channel, 30, "", true).unwrap();
    let check = begin(&conn, channel, 1, false).unwrap().unwrap();
    let first = listing(channel, 10, "Build Rust tools.");
    let second = listing(channel, 11, "Build Android apps.");
    complete(&mut conn, &check, 2, Ok(&[second.clone(), first.clone()])).unwrap();
    let urls = pending_urls(&conn, &check, Some(2)).unwrap();
    assert_eq!(urls, [first.url.clone(), second.url.clone()]);
    assert_eq!(
        pending_urls(&conn, &check, None).unwrap(),
        [second.url.clone(), first.url.clone()]
    );
    assert!(pending_urls(&conn, &check, Some(0)).unwrap().is_empty());
    intake::save(&mut conn, &first).unwrap();
    assert!(pending_draft(&conn, &check, &urls[0]).unwrap().is_none());
    assert_eq!(
        pending_urls(&conn, &check, Some(1)).unwrap(),
        [second.url.as_str()]
    );
    assert_eq!(
        pending_draft(&conn, &check, &urls[1]).unwrap(),
        Some(second)
    );
    save(&conn, channel, 60, "", true).unwrap();
    assert!(pending_urls(&conn, &check, None).is_err());
    assert!(pending_draft(&conn, &check, &urls[1]).is_err());
}

#[test]
fn scheduled_channel_retry_leaves_a_post_pending_and_yields_to_untried_posts() {
    let mut conn = open();
    save(&conn, "@engineering_jobs", 5, "", true).unwrap();
    let check = begin(&conn, "engineering_jobs", 1_000, true)
        .unwrap()
        .unwrap();
    let first = listing("engineering_jobs", 11, "Build infrastructure in Rust.");
    let second = listing("engineering_jobs", 12, "Design media software with C++.");
    complete(
        &mut conn,
        &check,
        1_000,
        Ok(&[second.clone(), first.clone()]),
    )
    .unwrap();
    assert_eq!(
        pending_for_source(&conn, &check, 1).unwrap(),
        std::slice::from_ref(&first)
    );

    mark_schedule_attempt(&conn, &check, &first.url, 1_001).unwrap();
    assert_eq!(
        pending_for_source(&conn, &check, 1).unwrap(),
        std::slice::from_ref(&second)
    );
    assert!(is_pending(&conn, &check, &first.url).unwrap());
}

#[test]
fn channels_reopen_with_their_filter_status_and_pending_items() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("channels.sqlite3");
    let mut conn = store::open(&path).unwrap();
    let channel = save(&conn, "https://t.me/s/Engineering_Jobs/", 5, " Rust ", true).unwrap();
    assert_eq!(channel.channel, "engineering_jobs");
    assert_eq!(channel.filter, "Rust");
    assert_eq!(due(&conn, 50).unwrap(), ["engineering_jobs"]);
    assert!(save(&conn, "@engineering_jobs", 4, "", true).is_err());
    let check = begin(&conn, &channel.channel, 50, false).unwrap().unwrap();
    let post = listing(
        &channel.channel,
        100,
        "Senior RUST engineer\nBuild services.",
    );
    let excluded = listing(&channel.channel, 101, "Office manager");
    let counts = complete(&mut conn, &check, 51, Ok(&[post.clone(), excluded])).unwrap();
    assert_eq!(
        counts,
        ScanResult {
            added: 1,
            existing: 0
        }
    );
    drop(conn);

    let mut conn = store::open(&path).unwrap();
    let [channel]: [Channel; 1] = list(&conn).unwrap().try_into().unwrap();
    assert_eq!(channel.pending, 1);
    assert_eq!(channel.last_checked, Some(51));
    assert!(channel.last_error.is_none());
    assert!(due(&conn, 350).unwrap().is_empty());
    assert_eq!(due(&conn, 351).unwrap(), ["engineering_jobs"]);
    assert_eq!(
        pending(&conn, &channel.channel).unwrap(),
        std::slice::from_ref(&post)
    );
    assert!(matches!(
        finish_post(&mut conn, &check, &post, None).unwrap(),
        PostResult::Skipped
    ));
    let check = begin(&conn, &channel.channel, 351, false).unwrap().unwrap();
    let repeated = complete(&mut conn, &check, 352, Ok(&[post])).unwrap();
    assert_eq!(
        repeated,
        ScanResult {
            added: 0,
            existing: 1
        }
    );
    assert!(pending(&conn, &channel.channel).unwrap().is_empty());
}

#[test]
fn one_copy_enters_the_inbox_across_channels_and_manual_import_resolves_it() {
    let mut conn = open();
    save(&conn, "@engineering_jobs", 5, "", true).unwrap();
    save(&conn, "@platform_jobs", 5, "", true).unwrap();
    let original = listing("engineering_jobs", 12, LONG);
    let mirror = listing("platform_jobs", 20, &LONG.to_uppercase());
    let unrelated = listing("platform_jobs", 21, "Different employer and work.");
    let first = begin(&conn, "engineering_jobs", 90, true).unwrap().unwrap();
    assert_eq!(
        complete(&mut conn, &first, 91, Ok(std::slice::from_ref(&original)))
            .unwrap()
            .added,
        1
    );
    let copy = begin(&conn, "platform_jobs", 90, true).unwrap().unwrap();
    let outcome = complete(
        &mut conn,
        &copy,
        91,
        Ok(&[mirror.clone(), unrelated.clone()]),
    )
    .unwrap();
    assert_eq!(
        outcome,
        ScanResult {
            added: 1,
            existing: 1
        }
    );
    assert_eq!(pending(&conn, "platform_jobs").unwrap(), [unrelated]);
    let import = intake::save(&mut conn, &mirror).unwrap();
    assert!(!import.existing);
    assert_eq!(
        store::publications::history(&conn, Some(import.id))
            .unwrap()
            .len(),
        2
    );
    assert!(pending(&conn, "engineering_jobs").unwrap().is_empty());
    assert_eq!(list(&conn).unwrap()[0].pending, 0);
    assert!(intake::save(&mut conn, &original).unwrap().existing);
    let fifth = listing("engineering_jobs", 13, LONG);
    assert_eq!(
        complete(&mut conn, &first, 97, Ok(std::slice::from_ref(&fifth)))
            .unwrap()
            .existing,
        1
    );
    let mut edited = fifth;
    edited.description = "A new version of the published job description.".into();
    assert_eq!(
        intake::find_duplicate(&conn, &edited).unwrap(),
        Some(import.id)
    );
    let json = store::backup::export(&mut conn).unwrap();
    let mut restored = open();
    store::backup::restore(&mut restored, &json).unwrap();
    assert_eq!(
        intake::find_duplicate(&restored, &edited).unwrap(),
        Some(import.id)
    );
}

#[test]
fn pause_error_and_stale_checks_do_not_lose_data_or_submit_old_results() {
    let mut conn = open();
    let channel = "engineering_jobs";
    save(&conn, channel, 10, "", false).unwrap();
    let entry = listing(channel, 12, "Engineer in the platform team");
    assert!(due(&conn, 50).unwrap().is_empty());
    let paused = begin(&conn, channel, 50, true).unwrap().unwrap();
    let result = complete(&mut conn, &paused, 51, Err("Network unavailable")).unwrap();
    assert_eq!(result, ScanResult::default());
    let status = &list(&conn).unwrap()[0];
    assert_eq!(status.last_checked, Some(51));
    assert_eq!(status.last_error.as_deref(), Some("Network unavailable"));
    save(&conn, channel, 5, "Engineer", true).unwrap();
    assert!(complete(&mut conn, &paused, 52, Ok(std::slice::from_ref(&entry))).is_err());
    let current = begin(&conn, channel, 53, false).unwrap().unwrap();
    let before = snapshot(&conn).unwrap();
    validate(&before, true).unwrap();
    let tx = conn.transaction().unwrap();
    restore(&tx, &before).unwrap();
    tx.commit().unwrap();
    assert!(complete(&mut conn, &current, 54, Ok(std::slice::from_ref(&entry))).is_err());
    assert_eq!(due(&conn, 54).unwrap(), [channel]);
    remove(&conn, channel).unwrap();
    save(&conn, channel, 10, "", true).unwrap();
    assert!(complete(&mut conn, &current, 55, Ok(&[entry])).is_err());
    assert!(pending(&conn, channel).unwrap().is_empty());
}

#[test]
fn malformed_fetched_batch_is_rolled_back_together() {
    let mut conn = open();
    let channel = "engineering_jobs";
    save(&conn, channel, 5, "", true).unwrap();
    let check = begin(&conn, channel, 23, true).unwrap().unwrap();
    let first = listing(channel, 12, "Platform engineer");
    let wrong = listing("design_jobs", 21, "Design work");
    assert!(complete(&mut conn, &check, 24, Ok(&[first.clone(), wrong.clone()])).is_err());
    assert_eq!(list(&conn).unwrap()[0].last_checked, None);
    assert!(pending(&conn, channel).unwrap().is_empty());
    complete(&mut conn, &check, 25, Ok(std::slice::from_ref(&first))).unwrap();
    assert_eq!(pending(&conn, channel).unwrap(), [first]);
}

#[test]
fn backup_preserves_pending_and_dismissed_url_markers() {
    let mut conn = open();
    let channel = "engineering_jobs";
    save(&conn, channel, 5, "", true).unwrap();
    let check = begin(&conn, channel, 23, true).unwrap().unwrap();
    let mut kept = listing(channel, 13, LONG);
    kept.published_at = Some("2026-12-01".into());
    let dismissed = listing(channel, 12, "Platform intern");
    let copy = listing(channel, 14, LONG);
    let drafts = [kept.clone(), dismissed.clone(), copy];
    complete(&mut conn, &check, 25, Ok(&drafts)).unwrap();
    assert!(matches!(
        finish_post(&mut conn, &check, &dismissed, None).unwrap(),
        PostResult::Skipped
    ));
    let json = store::backup::export(&mut conn).unwrap();
    remove(&conn, channel).unwrap();
    assert!(snapshot(&conn).unwrap().is_empty());
    store::backup::restore(&mut conn, &json).unwrap();
    assert_eq!(pending(&conn, channel).unwrap(), [kept]);
    let check = begin(&conn, channel, 40, true).unwrap().unwrap();
    assert_eq!(
        complete(&mut conn, &check, 41, Ok(&drafts)).unwrap(),
        ScanResult {
            added: 0,
            existing: 3
        },
    );
}

#[test]
fn automatic_post_outcomes_persist_and_only_unfinished_posts_retry() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("channels.sqlite3");
    let mut conn = store::open(&path).unwrap();
    let channel = "engineering_jobs";
    save(&conn, channel, 5, "", true).unwrap();
    let check = begin(&conn, channel, 25, true).unwrap().unwrap();
    let posting = listing(channel, 21, LONG);
    let unrelated = listing(channel, 22, "Join Friday's discussion about code reviews.");
    let unfinished = listing(channel, 20, "Developer for a desktop application.");
    let posts = [posting.clone(), unrelated.clone(), unfinished.clone()];
    complete(&mut conn, &check, 26, Ok(&posts)).unwrap();
    let reviewed = Draft {
        title: "Infrastructure engineer".into(),
        company: "Example Studio".into(),
        skills: vec!["Rust".into()],
        ..posting.clone()
    };
    let analysis = "Build observable services with Rust.";
    assert!(matches!(
        finish_post(
            &mut conn,
            &check,
            &posting,
            Some((
                &reviewed,
                Review {
                    analysis: Some(analysis),
                    ..Review::default()
                }
            ))
        )
        .unwrap(),
        PostResult::Imported
    ));
    assert!(matches!(
        finish_post(&mut conn, &check, &unrelated, None).unwrap(),
        PostResult::Skipped
    ));
    assert!(matches!(
        finish_post(&mut conn, &check, &posting, None).unwrap(),
        PostResult::Existing
    ));
    record_analysis_error(&conn, &check, "Model unavailable").unwrap();
    drop(conn);

    let mut conn = store::open(&path).unwrap();
    let saved = &store::library(&mut conn).unwrap().vacancies[0];
    assert_eq!(saved.title, "Infrastructure engineer");
    assert_eq!(saved.company, "Example Studio");
    assert_eq!(saved.skills, ["Rust"]);
    let source = intake::source(&conn, saved.id.unwrap()).unwrap().unwrap();
    assert_eq!(source.description, posting.description);
    assert_eq!(source.url, posting.url);
    assert_eq!(source.analysis.as_deref(), Some(analysis));
    assert_eq!(
        list(&conn).unwrap()[0].last_error.as_deref(),
        Some("Model unavailable")
    );
    let retry = begin(&conn, channel, 28, true).unwrap().unwrap();
    assert_eq!(
        complete(&mut conn, &retry, 29, Ok(&posts))
            .unwrap()
            .existing,
        3
    );
    assert_eq!(
        pending(&conn, channel).unwrap(),
        std::slice::from_ref(&unfinished)
    );
    save(&conn, channel, 15, "", true).unwrap();
    assert!(finish_post(&mut conn, &retry, &unfinished, None).is_err());
    assert_eq!(pending(&conn, channel).unwrap(), [unfinished]);
}

#[test]
fn copies_seen_before_import_keep_their_publication_days_after_restore() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("channels.sqlite3");
    let mut conn = store::open(&path).unwrap();
    let mut first = listing("engineering_jobs", 11, LONG);
    first.published_at = Some("2026-12-01".into());
    let mut repeat = listing("engineering_jobs", 12, LONG);
    repeat.published_at = Some("2026-12-02T21:05:00+07:00".into());
    let mut mirror = listing("platform_jobs", 20, &LONG.to_uppercase());
    mirror.published_at = Some("2026-12-03".into());
    for (channel, batch) in [
        ("engineering_jobs", vec![first.clone(), repeat]),
        ("platform_jobs", vec![mirror.clone()]),
    ] {
        save(&conn, channel, 5, "", true).unwrap();
        let check = begin(&conn, channel, 10, true).unwrap().unwrap();
        complete(&mut conn, &check, 11, Ok(&batch)).unwrap();
    }
    drop(conn);
    let mut conn = store::open(&path).unwrap();
    let backup = store::backup::export(&mut conn).unwrap();
    let mut restored = open();
    store::backup::restore(&mut restored, &backup).unwrap();
    assert_eq!(
        pending(&restored, "engineering_jobs").unwrap(),
        [first.clone()]
    );
    assert!(pending(&restored, "platform_jobs").unwrap().is_empty());

    restored
        .execute_batch(
            "CREATE TEMP TRIGGER reject_copy BEFORE INSERT ON vacancy_publication
         WHEN NEW.source='https://t.me/platform_jobs/20' BEGIN SELECT RAISE(ABORT,'fixture'); END;",
        )
        .unwrap();
    assert!(intake::save(&mut restored, &first).is_err());
    assert_eq!(store::backup::export(&mut restored).unwrap(), backup);
    restored.execute_batch("DROP TRIGGER reject_copy").unwrap();
    let id = intake::save(&mut restored, &first).unwrap().id;
    assert!(pending(&restored, "engineering_jobs").unwrap().is_empty());
    let history = store::publications::history(&restored, Some(id)).unwrap();
    let events = serde_json::to_value(&history).unwrap();
    assert_eq!(
        events,
        serde_json::json!([
            {"vacancyId":id,"source":mirror.url,"day":"2026-12-03","confirmed":true},
            {"vacancyId":id,"source":"https://t.me/engineering_jobs/12","day":"2026-12-02","confirmed":true},
            {"vacancyId":id,"source":first.url,"day":"2026-12-01","confirmed":true}
        ])
    );
    assert!(intake::save(&mut restored, &mirror).unwrap().existing);
    assert_eq!(
        store::publications::history(&restored, Some(id)).unwrap(),
        history
    );
}

#[test]
fn repeated_telegram_posts_extend_the_history_without_reopening_the_vacancy() {
    let mut conn = open();
    let channel = "engineering_jobs";
    save(&conn, channel, 5, "", true).unwrap();
    let mut first = listing(channel, 11, LONG);
    first.published_at = Some("2026-12-01".into());
    let id = intake::save(&mut conn, &first).unwrap().id;
    let mut next = listing(channel, 12, LONG);
    next.published_at = Some("2026-12-02".into());
    for now in [10, 20] {
        let check = begin(&conn, channel, now, true).unwrap().unwrap();
        let counts = complete(&mut conn, &check, now, Ok(std::slice::from_ref(&next))).unwrap();
        assert_eq!(
            counts,
            ScanResult {
                added: 0,
                existing: 1
            }
        );
    }
    assert_eq!(
        store::publications::history(&conn, Some(id)).unwrap().len(),
        2
    );
    assert!(pending(&conn, channel).unwrap().is_empty());
    assert!(store::vacancy_inbox::snapshot(&conn).unwrap().is_empty());
}

#[test]
fn an_unrelated_review_link_cannot_claim_a_pending_post_as_a_republication() {
    let mut db = open();
    let channel = "engineering_jobs";
    save(&db, channel, 5, "", true).unwrap();
    let check = begin(&db, channel, 5, true).unwrap().unwrap();
    let first = listing(channel, 42, LONG);
    let other = listing(channel, 43, "A completely separate role");
    let id = intake::save(&mut db, &first).unwrap().id;
    complete(&mut db, &check, 6, Ok(std::slice::from_ref(&other))).unwrap();
    let duplicate = intake::save_review(
        &mut db,
        &Draft {
            url: other.url.clone(),
            ..first.clone()
        },
        Review {
            original: Some(&first),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(duplicate.id, id);
    assert_eq!(
        store::publications::history(&db, Some(id)).unwrap().len(),
        1
    );
    assert_eq!(find_duplicate(&db, &other).unwrap(), None);
    assert!(is_pending(&db, &check, &other.url).unwrap());
}

#[test]
fn telegram_filter_validation_counts_displayed_separators_and_rejects_other_controls() {
    let db = open();
    let longest = format!("Go\x1f{}", "я".repeat(195));
    save(&db, "example_jobs", 60, &longest, true).unwrap();
    let mut backup = snapshot(&db).unwrap();
    validate(&backup, true).unwrap();
    for invalid in [
        &format!("{longest}я")[..],
        "Go\x1f\x1fRust",
        "Go\x1f ",
        "\x1fGo",
        "Go\x1fRu\x1est",
        "Go\x1fRust\n",
        "Go\tRust",
    ] {
        assert!(save(&db, "example_jobs", 60, invalid, true).is_err());
        backup.channels[0].filter = invalid.into();
        assert!(validate(&backup, true).is_err());
    }
}

const TALANTO: &str = "https://talanto.work/jobs/ed45de2c-a54f-4343-93e2-004f3b10d1dc";

fn linked_pair() -> (Draft, Draft) {
    let mut telegram = listing(
        "example_jobs",
        756,
        "PHP Developer\nCompany: https://example.org/\nОткликнуться: https://www.talanto.work/jobs/ED45DE2C-A54F-4343-93E2-004F3B10D1DC/?ref=telegram#apply",
    );
    telegram.published_at = Some("2026-12-16".into());
    let board = Draft {
        title: "PHP Developer".into(),
        company: "Example".into(),
        url: TALANTO.into(),
        description: "Build PHP services and maintain a PostgreSQL database.".into(),
        published_at: Some("2026-12-15".into()),
        skills: vec!["PHP".into()],
        metadata: None,
        application_url: None,
    };
    (telegram, board)
}

#[test]
fn talanto_and_telegram_resolve_both_pending_queues_in_either_order() {
    use store::{
        scheduled_sources::{self, Provider},
        vacancy_searches as searches,
    };
    for telegram_first in [false, true] {
        let mut db = open();
        let (post, board) = linked_pair();
        save(&db, "example_jobs", 30, "", true).unwrap();
        let check = begin(&db, "example_jobs", 1, true).unwrap().unwrap();
        complete(&mut db, &check, 2, Ok(std::slice::from_ref(&post))).unwrap();
        let search = searches::save(
            &db,
            None,
            &searches::Settings {
                provider: searches::Provider::Talanto,
                input: "PHP",
                interval_minutes: 30,
                limit: 10,
                enabled: true,
            },
            0,
        )
        .unwrap();
        let claim = searches::claim(&db, search.id, 1, true).unwrap().unwrap();
        searches::finish(&mut db, &claim, 2, std::slice::from_ref(&board), None).unwrap();
        assert_eq!(pending_urls(&db, &check, None).unwrap().len(), 1);
        assert_eq!(searches::inbox(&db, search.id).unwrap().len(), 1);
        if telegram_first {
            assert!(matches!(
                finish_post(&mut db, &check, &post, Some((&post, Review::default()))).unwrap(),
                PostResult::Imported
            ));
            assert!(
                !scheduled_sources::save_board_post(
                    &mut db,
                    Provider::Talanto,
                    search.id,
                    &board,
                    &board,
                    Review::default()
                )
                .unwrap()
            );
        } else {
            assert!(
                scheduled_sources::save_board_post(
                    &mut db,
                    Provider::Talanto,
                    search.id,
                    &board,
                    &board,
                    Review::default()
                )
                .unwrap()
            );
            assert!(matches!(
                finish_post(&mut db, &check, &post, Some((&post, Review::default()))).unwrap(),
                PostResult::Existing
            ));
        }
        assert!(pending_urls(&db, &check, None).unwrap().is_empty());
        assert!(searches::inbox(&db, search.id).unwrap().is_empty());
        assert!(
            scheduled_sources::list(&db)
                .unwrap()
                .iter()
                .all(|s| s.pending == 0)
        );
        let id = intake::find_duplicate(&db, &post).unwrap().unwrap();
        assert_eq!(intake::find_duplicate(&db, &board).unwrap(), Some(id));
        assert_eq!(store::library(&mut db).unwrap().vacancies.len(), 1);
        assert!(
            intake::source(&db, id)
                .unwrap()
                .unwrap()
                .description
                .contains(&board.description)
        );
        let data = store::backup::export(&mut db).unwrap();
        let mut restored = open();
        store::backup::restore(&mut restored, &data).unwrap();
        assert!(intake::save(&mut restored, &post).unwrap().existing);
        assert!(intake::save(&mut restored, &board).unwrap().existing);
        let history =
            serde_json::to_value(store::publications::history(&restored, Some(id)).unwrap())
                .unwrap();
        assert_eq!(history.as_array().unwrap().len(), 2);
        assert_eq!(history[0]["source"], post.url);
        assert_eq!(history[0]["day"], "2026-12-16");
        assert_eq!(history[1]["source"], board.url);
        assert_eq!(history[1]["day"], "2026-12-15");
    }
}

#[test]
fn talanto_link_migration_rolls_back_then_enriches_without_losing_edits() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v34.sqlite");
    let mut db = store::open(&path).unwrap();
    let (post, board) = linked_pair();
    let id = intake::save(&mut db, &post).unwrap().id;
    store::save_job(
        &mut db,
        store::Job {
            id: Some(id),
            title: "Edited".into(),
            company: "My employer".into(),
            skills: vec!["SQL".into()],
        },
    )
    .unwrap();
    store::save_story(
        &mut db,
        store::Story {
            id: None,
            title: "SQL story".into(),
            action: "Built".into(),
            result: "Shipped".into(),
            skills: vec!["SQL".into()],
        },
    )
    .unwrap();
    let report = store::report(&mut db, id).unwrap();
    store::drop_v35_columns(&db);
    db.execute("DELETE FROM vacancy_exchange_key WHERE value=?1", [TALANTO])
        .unwrap();
    db.execute_batch(
        "PRAGMA user_version=34;
        CREATE TRIGGER fail_index BEFORE INSERT ON vacancy_exchange_key
        BEGIN SELECT RAISE(ABORT,'test'); END;",
    )
    .unwrap();
    assert!(store::initialize(&mut db).is_err());
    assert_eq!(
        db.query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))
            .unwrap(),
        34
    );
    assert!(
        db.prepare("SELECT posting_key FROM telegram_channel_post")
            .is_err()
    );
    assert_eq!(store::report(&mut db, id).unwrap(), report);
    db.execute_batch("DROP TRIGGER fail_index").unwrap();
    drop(db);
    let mut db = store::open(&path).unwrap();
    assert_eq!(intake::find_duplicate(&db, &board).unwrap(), Some(id));
    assert_eq!(
        store::publications::history(&db, Some(id)).unwrap().len(),
        1
    );
    let tx = db.transaction().unwrap();
    store::publications::observe_known(&tx, &board).unwrap();
    tx.commit().unwrap();
    drop(db);
    let mut db = store::open(&path).unwrap();
    let source = intake::source(&db, id).unwrap().unwrap();
    assert!(source.description.starts_with(&post.description));
    assert!(source.description.ends_with(&board.description));
    assert_eq!(source.url, post.url);
    assert!(!intake::save(&mut db, &board).unwrap().description_updated);
    assert!(store::report(&mut db, id).unwrap().contains("Shipped"));
    let job = store::library(&mut db).unwrap().vacancies.pop().unwrap();
    assert_eq!(job.title, "Edited");
    assert_eq!(job.skills, ["SQL"]);
}

#[test]
fn talanto_roundups_and_numbered_positions_do_not_alias_a_single_job() {
    let mut db = open();
    let (mut post, board) = linked_pair();
    let id = intake::save(&mut db, &board).unwrap().id;
    post.url.push_str("?n=2");
    assert_ne!(intake::save(&mut db, &post).unwrap().id, id);
    post.url = "https://t.me/example_jobs/757".into();
    post.description
        .push_str("\nhttps://talanto.work/jobs/ed45de2c-a54f-4343-93e2-004f3b10d1dd");
    assert_ne!(intake::save(&mut db, &post).unwrap().id, id);
}

#[test]
fn talanto_legacy_tracking_events_restore_as_one_confirmed_publication() {
    let mut db = open();
    let (_, board) = linked_pair();
    let id = intake::save(&mut db, &board).unwrap().id;
    let mut backup: serde_json::Value =
        serde_json::from_str(&store::backup::export(&mut db).unwrap()).unwrap();
    let events = backup["publicationHistory"].as_array_mut().unwrap();
    events.push(serde_json::json!({
        "vacancyId":id,
        "source":format!("{TALANTO}?ref=telegram"),
        "day":"2026-12-15",
        "confirmed":false,
    }));
    events.push(serde_json::json!({
        "vacancyId":id,
        "source":format!("{TALANTO}#apply"),
        "day":"2026-12-14",
        "confirmed":false,
    }));
    store::backup::restore(&mut db, &backup.to_string()).unwrap();
    let events =
        serde_json::to_value(store::publications::history(&db, Some(id)).unwrap()).unwrap();
    assert_eq!(events.as_array().unwrap().len(), 1);
    assert_eq!(events[0]["source"], TALANTO);
    assert_eq!(events[0]["confirmed"], true);
    assert_eq!(events[0]["day"], "2026-12-15");
}

#[test]
fn hidden_destination_cannot_qualify_a_post_for_automatic_applications() {
    let body = "Analyst\nПодробнее ⟨https://example.org/jobs/php-123⟩";
    assert!(!matches_filter(body, "php"));
    assert!(matches_filter(body, "analyst"));
    assert!(matches_filter(
        "PHP Engineer\nПодробнее ⟨https://example.org/jobs/123⟩",
        "php"
    ));
}
