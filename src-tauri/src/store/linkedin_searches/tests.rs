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
    let mut no_description = oldest.clone();
    no_description.title = "Keep the title from the search page".into();
    let mut described = next;
    described.description = "Build reliable tooling for the engineering team.".into();
    finish_scan(
        &mut conn,
        &second,
        4,
        Scan {
            observed: &[],
            rows: &[],
            detail_attempts: &[no_description, described.clone()],
            complete: true,
            error: None,
        },
    )
    .unwrap();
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
    let second = claim(&conn, id, 3, true).unwrap().unwrap();
    let mut attempts = pending_descriptions(&conn, id, 4).unwrap();
    assert_eq!(attempts.len(), 2);
    dismiss(&mut conn, id, &[dismissed.url]).unwrap();
    store::intake::save(&mut conn, &imported).unwrap();
    for draft in &mut attempts {
        draft.description = "Response arrived after review.".into();
    }
    finish_scan(
        &mut conn,
        &second,
        4,
        Scan {
            observed: &[],
            rows: &[],
            detail_attempts: &attempts,
            complete: true,
            error: None,
        },
    )
    .unwrap();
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
            detail_attempts: &[],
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
                detail_attempts: &[],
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
