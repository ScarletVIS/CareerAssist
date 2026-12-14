use super::*;
use crate::store::{self, Job, Story};
use std::path::Path;

fn vacancy(conn: &mut Connection) -> i64 {
    store::save_job(
        conn,
        Job {
            id: None,
            title: "Platform developer".into(),
            company: "Example Studio".into(),
            skills: vec!["Rust".into()],
        },
    )
    .unwrap()
}

fn question(case_ids: Vec<i64>) -> Question {
    Question {
        question: "What did you change in the release process?".into(),
        case_ids,
        answer: "I added a staging check.".into(),
        follow_up: Some("How did you verify the check worked?".into()),
        clarifications: vec![],
    }
}

#[test]
fn migration_from_v16_preserves_case_links_and_opening_saved_answers() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("interview.sqlite3");
    let mut conn = store::open(&path).unwrap();
    let id = vacancy(&mut conn);
    let case = store::save_story(
        &mut conn,
        Story {
            id: None,
            title: "Release checks".into(),
            action: "Added a staging smoke test".into(),
            result: "Caught a broken build".into(),
            skills: vec!["Rust".into()],
        },
    )
    .unwrap();
    let report_before = store::report(&mut conn, id).unwrap();
    store::drop_v17_tables(&conn);
    conn.execute_batch("PRAGMA user_version=16").unwrap();
    drop(conn);

    let mut conn = store::open(&path).unwrap();
    assert_eq!(store::report(&mut conn, id).unwrap(), report_before);
    assert_eq!(get(&conn, id).unwrap(), None);
    let saved = save(&mut conn, id, None, vec![question(vec![case])]).unwrap();
    drop(conn);

    let mut conn = store::open(&path).unwrap();
    assert_eq!(store::report(&mut conn, id).unwrap(), report_before);
    assert_eq!(get(&conn, id).unwrap(), Some(saved));
    assert_eq!(
        workspace::list_applications(&conn).unwrap(),
        [workspace::Application {
            vacancy_id: id,
            status: workspace::Status::Planned,
            next_action: String::new(),
        }]
    );
    assert_eq!(
        conn.query_row(
            "SELECT count(*) FROM application_event WHERE vacancy_id=?1",
            [id],
            |row| row.get::<_, i64>(0),
        )
        .unwrap(),
        1
    );
    store::delete_job(&mut conn, id).unwrap();
    assert!(get(&conn, id).is_err());
    let tx = conn.transaction().unwrap();
    assert!(snapshot(&tx).unwrap().is_empty());
}

#[test]
fn edits_use_revision_and_leave_status_deadline_and_history_intact() {
    let mut conn = store::open(Path::new(":memory:")).unwrap();
    let id = vacancy(&mut conn);
    let application = workspace::Application {
        vacancy_id: id,
        status: workspace::Status::Interview,
        next_action: "Meet the team".into(),
    };
    workspace::save_tracked_application(
        &mut conn,
        workspace::Application {
            vacancy_id: id,
            status: application.status,
            next_action: application.next_action.clone(),
        },
        Some("2030-01-01".into()),
    )
    .unwrap();
    let tracker = serde_json::to_value(workspace::tracker_details(&conn).unwrap()).unwrap();
    let first = save(&mut conn, id, None, vec![question(vec![])]).unwrap();
    let mut edited = question(vec![]);
    edited.clarifications.push(Clarification {
        question: edited.follow_up.take().unwrap(),
        answer: "I tested a failing container health check.".into(),
    });
    edited.answer = "I added a staging check and verified it on a failing container.".into();
    let second = save(&mut conn, id, Some(&first.revision), vec![edited.clone()]).unwrap();
    assert_ne!(first.revision, second.revision);
    assert!(save(&mut conn, id, None, vec![edited.clone()]).is_err());
    assert!(save(&mut conn, id, Some(&first.revision), vec![edited]).is_err());
    assert_eq!(get(&conn, id).unwrap(), Some(second));
    assert_eq!(workspace::list_applications(&conn).unwrap(), [application]);
    assert_eq!(
        serde_json::to_value(workspace::tracker_details(&conn).unwrap()).unwrap(),
        tracker
    );
}

#[test]
fn preparation_write_failure_does_not_create_an_application_or_event() {
    let mut conn = store::open(Path::new(":memory:")).unwrap();
    let id = vacancy(&mut conn);
    conn.execute_batch(
        "CREATE TEMP TRIGGER fail_interview BEFORE INSERT ON interview_preparation
         BEGIN SELECT RAISE(ABORT, 'Unable to save preparation'); END;",
    )
    .unwrap();
    assert!(save(&mut conn, id, None, vec![question(vec![])]).is_err());
    assert_eq!(get(&conn, id).unwrap(), None);
    assert!(workspace::list_applications(&conn).unwrap().is_empty());
    assert_eq!(
        conn.query_row("SELECT count(*) FROM application_event", [], |row| {
            row.get::<_, i64>(0)
        })
        .unwrap(),
        0
    );
}
