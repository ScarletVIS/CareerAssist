use super::*;
use crate::store::{self, Job, Story};
use std::path::Path;

fn post(id: u32) -> Draft {
    Draft {
        title: format!("Демо вакансия {id}"),
        company: "Пример".into(),
        skills: vec![],
        description: String::new(),
        url: format!("https://www.linkedin.com/jobs/view/{id}"),
        application_url: None,
        published_at: None,
        metadata: None,
    }
}

#[test]
fn migrates_version_ten_and_keeps_the_report_and_cooldown_after_restart() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("workspace.sqlite");
    let mut conn = store::open(&path).unwrap();
    let id = store::save_job(
        &mut conn,
        Job {
            id: None,
            title: "Вакансия для проверки".into(),
            company: "Пример".into(),
            skills: vec!["Rust".into()],
        },
    )
    .unwrap();
    store::save_story(
        &mut conn,
        Story {
            id: None,
            title: "Пример из опыта".into(),
            action: "Автоматизировал проверку".into(),
            result: "Проверки повторяются".into(),
            skills: vec!["Rust".into()],
        },
    )
    .unwrap();
    let report = store::report(&mut conn, id).unwrap();
    // Remove later tables to reconstruct a previously installed v10 profile.
    store::drop_v11_tables(&conn);
    conn.execute_batch("PRAGMA user_version=10").unwrap();
    drop(conn);

    let mut conn = store::open(&path).unwrap();
    let schema: i64 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(schema, store::SCHEMA_VERSION);
    assert_eq!(store::report(&mut conn, id).unwrap(), report);
    let saved = save(&conn, None, "Rust", 30, 100, true, 10).unwrap();
    assert_eq!(saved.next_at, 1810);
    assert!(due(&conn, 1800).unwrap().is_empty());
    assert_eq!(due(&conn, 1810).unwrap(), [saved.id]);
    assert_eq!(block_until(&conn, 2700).unwrap(), 2700);
    assert_eq!(block_until(&conn, 2000).unwrap(), 2700);
    conn.execute(
        "UPDATE linkedin_search SET last_error=?2 WHERE id=?1",
        params![saved.id, "LinkedIn ответил HTTP 429. Повтор возможен через 24 мин. / LinkedIn returned HTTP 429. Retry in 24 min."],
    )
    .unwrap();
    drop(conn);

    let conn = store::open(&path).unwrap();
    assert_eq!(blocked_until(&conn).unwrap(), 2700);
    let searches = list(&conn).unwrap();
    assert_eq!(searches[0].next_at, 2700);
    assert!(searches[0].last_error.is_none());
    let source = store::scheduled_sources::get(
        &conn,
        store::scheduled_sources::Provider::Linkedin,
        saved.id,
    )
    .unwrap();
    assert!(source.last_error.is_none());
    assert!(due(&conn, 2699).unwrap().is_empty());
    assert!(claim(&conn, saved.id, 2699, false).unwrap().is_none());
    assert!(claim(&conn, saved.id, 2699, true).unwrap().is_some());
    assert_eq!(blocked_until(&conn).unwrap(), 2700);
    assert_eq!(due(&conn, 2700).unwrap(), [saved.id]);
}

#[test]
fn partial_scans_keep_the_checkpoint_and_imported_cards_leave_the_inbox() {
    let mut conn = store::open(Path::new(":memory:")).unwrap();
    let saved = save(&conn, None, "Rust", 30, 100, true, 1).unwrap();
    let id = saved.id;
    let first = claim(&conn, id, 1, true).unwrap().unwrap();
    assert!(first.checkpoint.is_empty());
    let one = post(1);
    let two = post(2);
    let saved = finish(
        &mut conn,
        &first,
        2,
        &[one.clone(), two.clone()],
        true,
        None,
    )
    .unwrap()
    .unwrap();
    assert_eq!(saved.pending, 2);
    assert_eq!(inbox(&conn, id).unwrap(), [one.clone(), two.clone()]);

    let second = claim(&conn, id, 3, true).unwrap().unwrap();
    assert_eq!(
        second.checkpoint,
        HashSet::from([one.url.clone(), two.url.clone()])
    );
    let three = post(3);
    let saved = finish(
        &mut conn,
        &second,
        4,
        &[three.clone(), two.clone()],
        false,
        Some("Пауза / Cooldown"),
    )
    .unwrap()
    .unwrap();
    assert_eq!(saved.pending, 3);
    assert_eq!(saved.last_error.as_deref(), Some("Пауза / Cooldown"));
    let third = claim(&conn, id, 5, true).unwrap().unwrap();
    assert_eq!(third.checkpoint, second.checkpoint);
    assert_eq!(third.staged, HashSet::from([three.url.clone()]));
    assert_eq!(
        inbox(&conn, id).unwrap(),
        [three.clone(), one.clone(), two.clone()]
    );

    let mut described = three;
    described.description = "Подробнее о вакансии.".into();
    finish(
        &mut conn,
        &third,
        6,
        std::slice::from_ref(&described),
        true,
        None,
    )
    .unwrap()
    .unwrap();
    let fourth = claim(&conn, id, 7, true).unwrap().unwrap();
    assert!(fourth.checkpoint.contains(&described.url));
    assert!(fourth.staged.is_empty());
    assert_eq!(inbox(&conn, id).unwrap()[0], described);
    finish(&mut conn, &fourth, 8, &[], true, None)
        .unwrap()
        .unwrap();
    assert_eq!(
        claim(&conn, id, 9, true).unwrap().unwrap().checkpoint,
        fourth.checkpoint
    );
    store::intake::save(&mut conn, &described).unwrap();
    assert_eq!(list(&conn).unwrap()[0].pending, 2);
    assert_eq!(inbox(&conn, id).unwrap(), [one, two]);
}

#[test]
fn failed_or_stale_scans_leave_saved_jobs_intact_and_checkpoints_are_bounded() {
    let mut conn = store::open(Path::new(":memory:")).unwrap();
    let id = save(&conn, None, "Rust", 30, 100, true, 1).unwrap().id;
    let stale = claim(&conn, id, 1, true).unwrap().unwrap();
    save(&conn, Some(id), "Python", 30, 100, false, 2).unwrap();
    assert!(
        finish(&mut conn, &stale, 3, &[post(1)], true, None)
            .unwrap()
            .is_none()
    );
    assert!(claim(&conn, id, 1802, false).unwrap().is_none());
    let scan = claim(&conn, id, 3, true).unwrap().unwrap();
    assert_eq!(scan.input, "Python");
    let mut invalid = post(2);
    invalid.url.clear();
    // Iteration inserts the valid card first so this also checks transactional rollback.
    assert!(finish(&mut conn, &scan, 4, &[invalid, post(1)], true, None).is_err());
    assert!(inbox(&conn, id).unwrap().is_empty());
    assert_eq!(list(&conn).unwrap()[0].next_at, 1802);

    for (start, now) in [(1, 10), (101, 20), (201, 30)] {
        let claim = claim(&conn, id, now, true).unwrap().unwrap();
        let rows: Vec<_> = (start..start + 100).map(post).collect();
        finish(&mut conn, &claim, now, &rows, true, None)
            .unwrap()
            .unwrap();
    }
    let checkpoint = claim(&conn, id, 31, true).unwrap().unwrap().checkpoint;
    assert_eq!(checkpoint.len(), CHECKPOINT_LIMIT);
    assert!(checkpoint.contains(&post(101).url));
    assert!(!checkpoint.contains(&post(100).url));
    assert_eq!(list(&conn).unwrap()[0].pending, 300);
    assert_eq!(inbox(&conn, id).unwrap().len(), INBOX_LIMIT);
    remove(&conn, id).unwrap();
    assert!(inbox(&conn, id).unwrap().is_empty());
}

#[test]
fn staged_urls_survive_restart_and_review_dismissals_do_not_lose_discovery_history() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("workspace.sqlite");
    let mut conn = store::open(&path).unwrap();
    let id = save(&conn, None, "Rust", 30, 100, true, 1).unwrap().id;
    let claim1 = claim(&conn, id, 1, true).unwrap().unwrap();
    let baseline = post(1);
    finish(
        &mut conn,
        &claim1,
        2,
        std::slice::from_ref(&baseline),
        true,
        None,
    )
    .unwrap()
    .unwrap();
    let claim2 = claim(&conn, id, 3, true).unwrap().unwrap();
    let visible = post(2);
    let reviewed = post(3);
    finish(
        &mut conn,
        &claim2,
        4,
        &[visible.clone(), reviewed.clone()],
        false,
        None,
    )
    .unwrap()
    .unwrap();
    dismiss(&mut conn, id, std::slice::from_ref(&reviewed.url)).unwrap();
    drop(conn);

    let mut conn = store::open(&path).unwrap();
    let claim3 = claim(&conn, id, 5, true).unwrap().unwrap();
    assert_eq!(claim3.checkpoint, HashSet::from([baseline.url.clone()]));
    assert_eq!(
        claim3.staged,
        HashSet::from([visible.url.clone(), reviewed.url.clone()])
    );
    assert_eq!(
        inbox(&conn, id).unwrap(),
        [visible.clone(), baseline.clone()]
    );
    finish(&mut conn, &claim3, 6, &[], true, None)
        .unwrap()
        .unwrap();
    let claim4 = claim(&conn, id, 7, true).unwrap().unwrap();
    assert!(claim4.staged.is_empty());
    assert_eq!(
        claim4.checkpoint,
        HashSet::from([
            visible.url.clone(),
            reviewed.url.clone(),
            baseline.url.clone()
        ])
    );
    assert_eq!(inbox(&conn, id).unwrap(), [visible, baseline]);
}

#[test]
fn reuses_exact_posting_descriptions_across_searches_without_overwriting_fresh_data() {
    let mut conn = store::open(Path::new(":memory:")).unwrap();
    let first = save(&conn, None, "Rust", 30, 20, true, 1).unwrap().id;
    let first_claim = claim(&conn, first, 1, true).unwrap().unwrap();
    let mut queued = post(1);
    queued.description = "Description from another search.".into();
    let mut imported = post(2);
    imported.description = "Older description.".into();
    finish(
        &mut conn,
        &first_claim,
        2,
        &[queued.clone(), imported.clone()],
        true,
        None,
    )
    .unwrap();

    imported.description = "Description saved to the collection.".into();
    store::intake::save(&mut conn, &imported).unwrap();
    let local = post(3);
    let mut reviewed = local.clone();
    reviewed.description = "Description pasted into the collection.".into();
    store::intake::save_review(
        &mut conn,
        &reviewed,
        store::intake::Review {
            original: Some(&local),
            ..Default::default()
        },
    )
    .unwrap();

    let second = save(&conn, None, "Python", 30, 20, true, 3).unwrap().id;
    let second_claim = claim(&conn, second, 3, true).unwrap().unwrap();
    let mut row = post(1);
    row.title = "Title from the current search".into();
    row.skills = vec!["Rust".into()];
    let fresh = Draft {
        description: "Fresh description from the current response.".into(),
        ..row.clone()
    };
    let foreign = Draft {
        url: "https://example.com/jobs/view/1".into(),
        ..row.clone()
    };
    let slug = Draft {
        url: "https://www.linkedin.com/jobs/view/example-1".into(),
        ..row.clone()
    };
    let absent = post(4);

    let mut rows = [
        row.clone(),
        post(2),
        post(3),
        fresh.clone(),
        foreign.clone(),
        slug.clone(),
        absent.clone(),
    ];
    reuse_descriptions(&conn, &mut rows).unwrap();
    assert_eq!(
        rows[0],
        Draft {
            description: queued.description,
            ..row
        }
    );
    assert_eq!(rows[1].description, imported.description);
    assert_eq!(rows[2].description, reviewed.description);
    assert_eq!(&rows[3..], &[fresh, foreign, slug, absent]);

    finish(&mut conn, &second_claim, 4, &rows[..1], true, None).unwrap();
    assert_eq!(inbox(&conn, second).unwrap(), rows[..1]);
}

#[test]
fn scheduled_checks_retry_missing_descriptions_after_the_discovery_checkpoint() {
    use store::scheduled_sources::{Provider, pending_board, queued};

    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("linkedin.sqlite");
    let mut conn = store::open(&path).unwrap();
    let id = save(&conn, None, "Rust", 30, 20, true, 1).unwrap().id;
    let first = claim(&conn, id, 1, true).unwrap().unwrap();
    let oldest = post(1);
    let next = post(2);
    let newest = post(3);
    finish(
        &mut conn,
        &first,
        2,
        &[newest.clone(), next.clone(), oldest.clone()],
        true,
        None,
    )
    .unwrap();
    assert!(queued(&conn, false).unwrap().is_empty());
    assert!(
        pending_board(&conn, Provider::Linkedin, id, 20)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        pending_descriptions(&conn, id, 2).unwrap(),
        [oldest.clone(), next.clone()]
    );

    let second = claim(&conn, id, 3, true).unwrap().unwrap();
    let mut failed = next_detail(&conn, 3).unwrap().unwrap();
    assert_eq!(failed.draft, oldest);
    failed.draft.title = "Keep the title from the search page".into();
    assert!(finish_detail(&mut conn, &failed, 4).unwrap());
    let mut success = next_detail(&conn, 4).unwrap().unwrap();
    assert_eq!(success.draft, next);
    success.draft.description = "Build reliable tooling for the engineering team.".into();
    assert!(finish_detail(&mut conn, &success, 4).unwrap());
    let described = success.draft;
    drop(conn);

    let conn = store::open(&path).unwrap();
    let third = claim(&conn, id, 5, true).unwrap().unwrap();
    assert_eq!(third.checkpoint_order, second.checkpoint_order);
    assert_eq!(
        inbox(&conn, id).unwrap(),
        [newest.clone(), described.clone(), oldest.clone()]
    );
    assert_eq!(
        pending_descriptions(&conn, id, 2).unwrap(),
        [newest, oldest]
    );
    assert_eq!(queued(&conn, false).unwrap(), [(Provider::Linkedin, id)]);
    assert_eq!(
        pending_board(&conn, Provider::Linkedin, id, 20).unwrap(),
        [described]
    );
}

#[test]
fn a_detail_response_does_not_restore_a_dismissed_or_imported_card() {
    let mut conn = store::open(Path::new(":memory:")).unwrap();
    let id = save(&conn, None, "Rust", 30, 20, true, 1).unwrap().id;
    let first = claim(&conn, id, 1, true).unwrap().unwrap();
    let dismissed = post(1);
    let imported = post(2);
    finish(
        &mut conn,
        &first,
        2,
        &[imported.clone(), dismissed.clone()],
        true,
        None,
    )
    .unwrap();
    let mut removed = next_detail(&conn, 3).unwrap().unwrap();
    assert_eq!(removed.draft, dismissed);
    dismiss(&mut conn, id, &[dismissed.url]).unwrap();
    let mut saved = next_detail(&conn, 3).unwrap().unwrap();
    assert_eq!(saved.draft, imported);
    store::intake::save(&mut conn, &imported).unwrap();
    for request in [&mut removed, &mut saved] {
        request.draft.description = "Response arrived after review.".into();
        assert!(!detail_active(&conn, request, 4).unwrap());
        assert!(!finish_detail(&mut conn, request, 4).unwrap());
    }
    assert!(next_detail(&conn, 4).unwrap().is_none());
    let updated: i64 = conn.query_row(
        "SELECT count(*) FROM linkedin_search_post WHERE has_description=1 OR attempted_at IS NOT NULL",
        [],
        |row| row.get(0),
    ).unwrap();
    assert_eq!(updated, 0);
    assert!(inbox(&conn, id).unwrap().is_empty());
    assert!(pending_descriptions(&conn, id, 4).unwrap().is_empty());
}

#[test]
fn scan_reports_only_new_posts_still_available_for_review() {
    let mut conn = store::open(Path::new(":memory:")).unwrap();
    let id = save(&conn, None, "Rust", 30, 20, true, 1).unwrap().id;
    let first = claim(&conn, id, 1, true).unwrap().unwrap();
    let mut repeat = post(1);
    let dismissed = post(2);
    finish(
        &mut conn,
        &first,
        2,
        &[repeat.clone(), dismissed.clone()],
        true,
        None,
    )
    .unwrap();
    dismiss(&mut conn, id, std::slice::from_ref(&dismissed.url)).unwrap();
    let imported = post(3);
    store::intake::save(&mut conn, &imported).unwrap();
    let fresh = post(4);
    repeat.description = "Updated description of a known post.".into();
    let second = claim(&conn, id, 3, true).unwrap().unwrap();
    let result = finish_scan(
        &mut conn,
        &second,
        4,
        Scan {
            observed: &[],
            rows: &[repeat, dismissed, imported, fresh.clone()],
            complete: true,
            error: None,
        },
    )
    .unwrap()
    .unwrap();

    assert_eq!(result.new_urls.len(), 2);
    assert_eq!(count_reviewable(&conn, id, &result.new_urls).unwrap(), 1);
    store::intake::save(&mut conn, &fresh).unwrap();
    assert_eq!(count_reviewable(&conn, id, &result.new_urls).unwrap(), 0);
}

#[test]
fn checkpoint_observations_count_only_new_publication_dates() {
    let mut conn = store::open(Path::new(":memory:")).unwrap();
    let search = save(&conn, None, "Rust", 30, 20, true, 0).unwrap();
    let mut posting = post(42);
    posting.published_at = Some("2026-12-01".into());
    let id = store::intake::save(&mut conn, &posting).unwrap().id;
    posting.published_at = Some("2026-12-02".into());
    for now in [1, 2] {
        let claim = claim(&conn, search.id, now, true).unwrap().unwrap();
        finish_scan(
            &mut conn,
            &claim,
            now,
            Scan {
                rows: &[],
                observed: std::slice::from_ref(&posting),
                complete: true,
                error: None,
            },
        )
        .unwrap();
    }
    assert_eq!(
        store::publications::history(&conn, Some(id)).unwrap().len(),
        2
    );
    assert!(inbox(&conn, search.id).unwrap().is_empty());
}

fn seed_queue(conn: &mut Connection, rows: &[Draft]) -> i64 {
    let id = save(conn, None, "Rust", 30, 20, true, 1).unwrap().id;
    let scan = claim(conn, id, 1, true).unwrap().unwrap();
    finish(conn, &scan, 2, rows, true, None).unwrap();
    id
}

#[test]
fn rate_limit_streak_survives_restart_and_collection_restore_without_shortening_the_pause() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cooldown.sqlite");
    let mut conn = store::open(&path).unwrap();
    assert_eq!(rate_limit_streak(&conn).unwrap(), 0);
    let backup = store::backup::export(&mut conn).unwrap();
    for attempt in 1..=7 {
        assert_eq!(block_until(&conn, 9001 - attempt).unwrap(), 9000);
        assert_eq!(rate_limit_streak(&conn).unwrap(), (attempt as usize).min(5));
    }
    drop(conn);

    let mut conn = store::open(&path).unwrap();
    assert_eq!(rate_limit_streak(&conn).unwrap(), 5);
    store::backup::restore(&mut conn, &backup).unwrap();
    assert_eq!(rate_limit_streak(&conn).unwrap(), 5);
    assert_eq!(blocked_until(&conn).unwrap(), 9000);
    reset_rate_limit_streak(&conn).unwrap();
    assert_eq!(rate_limit_streak(&conn).unwrap(), 0);
    assert_eq!(blocked_until(&conn).unwrap(), 9000);
    assert_eq!(block_until(&conn, 9500).unwrap(), 9500);
    assert_eq!(rate_limit_streak(&conn).unwrap(), 1);
    seed_queue(&mut conn, &[post(1)]);
    assert!(take_detail(&conn, 9499).unwrap().is_none());
    assert!(take_detail(&conn, 9500).unwrap().is_some());
    assert_eq!(blocked_until(&conn).unwrap(), 0);
    assert_eq!(rate_limit_streak(&conn).unwrap(), 1);
}

#[test]
fn invalid_streak_rolls_back_the_deadline_in_the_same_statement() {
    let conn = store::open(Path::new(":memory:")).unwrap();
    block_until(&conn, 600).unwrap();
    for invalid in [-1.0, 2.5, 6.0] {
        assert!(
            conn.execute(
                "UPDATE linkedin_cooldown SET blocked_until=300,rate_limit_streak=?1 WHERE id=1",
                [invalid],
            )
            .is_err()
        );
        assert_eq!(blocked_until(&conn).unwrap(), 600);
        assert_eq!(rate_limit_streak(&conn).unwrap(), 1);
    }
}

#[test]
fn search_request_cooldown_does_not_rotate_the_description_queue_on_restart() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("queue.sqlite");
    let mut conn = store::open(&path).unwrap();
    let id = seed_queue(&mut conn, &(1..=20).rev().map(post).collect::<Vec<_>>());
    let initial = claim(&conn, id, 2, true).unwrap().unwrap();
    let mut clock = 3;
    for n in 1..=20 {
        let mut detail = next_detail(&conn, clock).unwrap().unwrap();
        assert_eq!(detail.search_id, id);
        assert_eq!(detail.draft.url, post(n).url);
        if n == 7 {
            seed_queue(&mut conn, &[post(21)]);
            let until = clock + 240;
            block_until(&conn, until).unwrap();
            assert!(!detail_active(&conn, &detail, clock).unwrap());
            assert!(!finish_detail(&mut conn, &detail, clock).unwrap());
            drop(conn);
            conn = store::open(&path).unwrap();
            assert!(next_detail(&conn, until - 1).unwrap().is_none());
            assert_eq!(
                inbox(&conn, id)
                    .unwrap()
                    .iter()
                    .filter(|job| !job.description.is_empty())
                    .count(),
                6
            );
            clock = until;
            detail = next_detail(&conn, clock).unwrap().unwrap();
            assert_eq!(detail.draft.url, post(n).url);
        }
        detail.draft.description = format!("Details for {n}");
        assert!(finish_detail(&mut conn, &detail, clock).unwrap());
        assert!(!finish_detail(&mut conn, &detail, clock).unwrap());
        clock += 60;
    }
    assert_eq!(next_detail(&conn, clock).unwrap().unwrap().draft, post(21));
    assert!(
        inbox(&conn, id)
            .unwrap()
            .iter()
            .all(|job| !job.description.is_empty())
    );
    let after = claim(&conn, id, clock, true).unwrap().unwrap();
    assert_eq!(initial.revision, after.revision);
    assert_eq!(initial.checkpoint_order, after.checkpoint_order);
    assert_eq!(search(&conn, id).unwrap().next_at, 1802);
}

#[test]
fn detail_429_moves_all_copies_behind_waiting_jobs_but_ahead_of_later_arrivals() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("rotate.sqlite");
    let mut conn = store::open(&path).unwrap();
    let id = seed_queue(&mut conn, &[post(2), post(1)]);
    let other = seed_queue(&mut conn, &[post(3), post(1)]);
    let initial = claim(&conn, id, 3, true).unwrap().unwrap();
    let original = take_detail(&conn, 3).unwrap().unwrap();
    assert_eq!(original.draft, post(1));
    defer_rate_limited_detail(&mut conn, &original, 300).unwrap();
    drop(conn);

    let mut conn = store::open(&path).unwrap();
    assert!(take_detail(&conn, 299).unwrap().is_none());
    assert_eq!(rate_limit_streak(&conn).unwrap(), 1);
    assert!(!detail_active(&conn, &original, 300).unwrap());
    for n in [2, 3, 1] {
        seed_queue(&mut conn, &[post(n + 10)]);
        let mut detail = take_detail(&conn, 300).unwrap().unwrap();
        assert_eq!(detail.draft, post(n));
        assert_eq!(detail.attempted_at, None);
        detail.draft.description = format!("Details for {n}");
        assert!(finish_detail(&mut conn, &detail, 300).unwrap());
    }
    let cached = take_detail(&conn, 301).unwrap().unwrap();
    assert_eq!(cached.search_id, other);
    assert_eq!(cached.draft.description, "Details for 1");
    assert!(finish_detail(&mut conn, &cached, 301).unwrap());
    assert_eq!(next_detail(&conn, 301).unwrap().unwrap().draft, post(12));
    let after = claim(&conn, id, 301, true).unwrap().unwrap();
    assert_eq!(initial.revision, after.revision);
    assert_eq!(initial.checkpoint_order, after.checkpoint_order);
    assert_eq!(search(&conn, id).unwrap().next_at, 1802);
}

#[test]
fn repeated_429s_cycle_through_every_distinct_url_and_keep_the_retry_timestamp() {
    let mut conn = store::open(Path::new(":memory:")).unwrap();
    seed_queue(&mut conn, &(1..=20).rev().map(post).collect::<Vec<_>>());
    seed_queue(&mut conn, &[post(1), post(7)]);
    for i in 0..40 {
        let now = 10 + 60 * i;
        let detail = take_detail(&conn, now).unwrap().unwrap();
        assert_eq!(detail.draft, post((i % 20 + 1) as u32));
        assert_eq!(detail.attempted_at, None);
        defer_rate_limited_detail(&mut conn, &detail, now + 60).unwrap();
        assert!(take_detail(&conn, now + 59).unwrap().is_none());
    }
    assert_eq!(rate_limit_streak(&conn).unwrap(), 5);
}

#[test]
fn a_lone_429_retries_immediately_after_the_pause_even_if_previously_attempted() {
    let mut conn = store::open(Path::new(":memory:")).unwrap();
    let id = seed_queue(&mut conn, &[post(1)]);
    let unavailable = take_detail(&conn, 3).unwrap().unwrap();
    assert!(finish_detail(&mut conn, &unavailable, 4).unwrap());
    let retry = take_detail(&conn, 1804).unwrap().unwrap();
    defer_rate_limited_detail(&mut conn, &retry, 1900).unwrap();
    assert!(take_detail(&conn, 1899).unwrap().is_none());
    let ready = take_detail(&conn, 1900).unwrap().unwrap();
    assert_eq!(ready.draft, post(1));
    assert_eq!(ready.attempted_at, Some(4));
    remove(&conn, id).unwrap();
    defer_rate_limited_detail(&mut conn, &ready, 2000).unwrap();
    assert_eq!(rate_limit_streak(&conn).unwrap(), 2);
    assert_eq!(blocked_until(&conn).unwrap(), 2000);
}

#[test]
fn failed_queue_rotation_rolls_back_both_the_pause_and_streak() {
    let mut conn = store::open(Path::new(":memory:")).unwrap();
    seed_queue(&mut conn, &[post(2), post(1)]);
    let first = next_detail(&conn, 3).unwrap().unwrap();
    conn.execute_batch(
        "CREATE TRIGGER refuse_rotation BEFORE UPDATE OF detail_order ON linkedin_search_post
         BEGIN SELECT RAISE(ABORT, 'test'); END;",
    )
    .unwrap();
    assert!(defer_rate_limited_detail(&mut conn, &first, 1900).is_err());
    assert_eq!(rate_limit_streak(&conn).unwrap(), 0);
    assert_eq!(blocked_until(&conn).unwrap(), 0);
    assert!(detail_active(&conn, &first, 4).unwrap());
}

#[test]
fn inactive_hidden_or_changed_sources_cannot_accept_in_flight_details() {
    use store::scheduled_sources::{Mode, Provider, set_mode};
    let mut conn = store::open(Path::new(":memory:")).unwrap();
    let id = seed_queue(&mut conn, &[post(1)]);
    let mut request = next_detail(&conn, 3).unwrap().unwrap();
    request.draft.description = "Old response".into();
    for mode in [Mode::Paused, Mode::Stopped] {
        set_mode(&conn, Provider::Linkedin, id, mode, 4).unwrap();
        assert!(!finish_detail(&mut conn, &request, 5).unwrap());
        assert!(next_detail(&conn, 5).unwrap().is_none());
        set_mode(&conn, Provider::Linkedin, id, Mode::Active, 6).unwrap();
    }
    assert!(!finish_detail(&mut conn, &request, 7).unwrap());
    let current = next_detail(&conn, 7).unwrap().unwrap();
    conn.execute(
        "INSERT INTO linkedin_inbox_state(url,status) VALUES(?,'hidden')",
        [&post(1).url],
    )
    .unwrap();
    assert!(next_detail(&conn, 8).unwrap().is_none());
    assert!(!finish_detail(&mut conn, &current, 8).unwrap());
    conn.execute(
        "UPDATE linkedin_inbox_state SET status='favorite' WHERE url=?",
        [&post(1).url],
    )
    .unwrap();
    assert!(next_detail(&conn, 9).unwrap().is_some());
    remove(&conn, id).unwrap();
    assert!(!finish_detail(&mut conn, &current, 9).unwrap());
}

#[test]
fn an_unavailable_job_is_deferred_across_searches_then_reused_from_cache() {
    let mut conn = store::open(Path::new(":memory:")).unwrap();
    let id = seed_queue(&mut conn, &[post(2), post(1)]);
    let second = seed_queue(&mut conn, &[post(1)]);
    let failed = next_detail(&conn, 3).unwrap().unwrap();
    assert_eq!(failed.draft, post(1));
    assert!(finish_detail(&mut conn, &failed, 4).unwrap());
    let mut other = next_detail(&conn, 5).unwrap().unwrap();
    assert_eq!(other.draft, post(2));
    other.draft.description = "Available".into();
    assert!(finish_detail(&mut conn, &other, 6).unwrap());
    assert!(next_detail(&conn, 1803).unwrap().is_none());
    assert!(!finish_detail(&mut conn, &failed, 1804).unwrap());
    let mut retry = next_detail(&conn, 1804).unwrap().unwrap();
    assert_eq!(retry.search_id, id);
    retry.draft.description = "Retrieved after retry".into();
    assert!(finish_detail(&mut conn, &retry, 1805).unwrap());
    let cached = next_detail(&conn, 1805).unwrap().unwrap();
    assert_eq!(cached.search_id, second);
    assert_eq!(cached.draft.description, retry.draft.description);
    assert!(finish_detail(&mut conn, &cached, 1805).unwrap());
    assert!(next_detail(&conn, 1806).unwrap().is_none());
}

#[test]
fn a_corrupt_draft_or_cache_does_not_block_other_jobs() {
    let mut conn = store::open(Path::new(":memory:")).unwrap();
    let id = seed_queue(&mut conn, &[post(3), post(2), post(1)]);
    let second = seed_queue(&mut conn, &[post(3)]);
    conn.execute(
        "UPDATE linkedin_search_post SET draft='{}' WHERE search_id=?1 AND url=?2",
        params![id, post(1).url],
    )
    .unwrap();
    conn.execute(
        "UPDATE linkedin_search_post SET draft=?1 WHERE search_id=?2 AND url=?3",
        params![serde_json::to_string(&post(4)).unwrap(), id, post(2).url],
    )
    .unwrap();
    conn.execute(
        "UPDATE linkedin_search_post SET draft='{}',has_description=1 WHERE search_id=?1",
        [second],
    )
    .unwrap();
    let detail = next_detail(&conn, 3).unwrap().unwrap();
    assert_eq!(detail.draft, post(3));
}

#[test]
fn unavailable_public_detail_does_not_delay_a_connected_lookup_of_the_same_url() {
    let mut db = store::open(Path::new(":memory:")).unwrap();
    db.execute("INSERT INTO linkedin_connection VALUES(1,'test',0)", [])
        .unwrap();
    for mode in [
        LinkedinMode::Public,
        LinkedinMode::Account,
        LinkedinMode::Recommendations,
    ] {
        let query = if mode == LinkedinMode::Recommendations {
            ""
        } else {
            "Rust"
        };
        let source = save_with_mode(&db, None, query, 30, 20, true, 1, Some(mode)).unwrap();
        let scan = claim(&db, source.id, 2, true).unwrap().unwrap();
        finish(&mut db, &scan, 3, &[post(123)], true, None).unwrap();
    }
    for expected in [LinkedinMode::Public, LinkedinMode::Account] {
        let detail = next_detail(&db, 4).unwrap().unwrap();
        assert_eq!(detail.linkedin_mode, expected);
        assert!(finish_detail(&mut db, &detail, 4).unwrap());
    }
    assert!(next_detail(&db, 5).unwrap().is_none());
}

#[test]
fn busy_profile_allows_public_details_but_respects_the_shared_deadline() {
    let mut db = store::open(Path::new(":memory:")).unwrap();
    db.execute("INSERT INTO linkedin_connection VALUES(1,'test',0)", [])
        .unwrap();
    for mode in [LinkedinMode::Account, LinkedinMode::Public] {
        let source = save_with_mode(&db, None, "Rust", 30, 20, true, 1, Some(mode)).unwrap();
        let scan = claim(&db, source.id, 2, true).unwrap().unwrap();
        finish(&mut db, &scan, 3, &[post(123)], true, None).unwrap();
    }
    block_until(&db, 10).unwrap();
    assert!(take_public_detail(&db, 9).unwrap().is_none());
    assert_eq!(blocked_until(&db).unwrap(), 10);
    let public = take_public_detail(&db, 10).unwrap().unwrap();
    assert_eq!(public.linkedin_mode, LinkedinMode::Public);
    assert_eq!(blocked_until(&db).unwrap(), 0);
    finish_detail(&mut db, &public, 11).unwrap();
    assert!(take_public_detail(&db, 11).unwrap().is_none());
    assert_eq!(
        take_detail(&db, 11).unwrap().unwrap().linkedin_mode,
        LinkedinMode::Account
    );
}
