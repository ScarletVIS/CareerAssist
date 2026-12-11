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
    // Remove the three v11-only tables to reconstruct a previously installed v10 profile.
    store::drop_v11_tables(&conn);
    conn.execute_batch("PRAGMA user_version=10").unwrap();
    drop(conn);

    let mut conn = store::open(&path).unwrap();
    let schema: i64 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(schema, 11);
    assert_eq!(store::report(&mut conn, id).unwrap(), report);
    let saved = save(&conn, None, "Rust", 30, 100, true, 10).unwrap();
    assert_eq!(saved.next_at, 1810);
    assert!(due(&conn, 1800).unwrap().is_empty());
    assert_eq!(due(&conn, 1810).unwrap(), [saved.id]);
    assert_eq!(block_until(&conn, 2700).unwrap(), 2700);
    assert_eq!(block_until(&conn, 2000).unwrap(), 2700);
    drop(conn);

    let conn = store::open(&path).unwrap();
    assert_eq!(blocked_until(&conn).unwrap(), 2700);
    assert_eq!(list(&conn).unwrap()[0].next_at, 2700);
    assert!(due(&conn, 2699).unwrap().is_empty());
    assert!(claim(&conn, saved.id, 2699, true).unwrap().is_none());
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
