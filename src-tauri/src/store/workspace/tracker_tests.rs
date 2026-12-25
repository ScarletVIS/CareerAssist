use super::*;

fn item(status: Status) -> Application {
    Application {
        vacancy_id: 1,
        status,
        next_action: "Call".into(),
    }
}

#[test]
fn due_date_and_history_survive_reopen_retry_and_clear() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite");
    // A v2 application had no dates or recorded history.
    {
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(include_str!("../../schema.sql"))
            .unwrap();
        conn.execute_batch(include_str!("../../schema-v2.sql"))
            .unwrap();
        conn.execute("INSERT INTO vacancy VALUES(1,'Developer','Company')", [])
            .unwrap();
        write_application(&conn, &item(Status::Planned)).unwrap();
    }
    let mut conn = crate::store::open(&path).unwrap();
    assert!(tracker_details(&conn).unwrap().events.is_empty());
    for _ in 0..2 {
        save_tracked_application(
            &mut conn,
            item(Status::Planned),
            Some("2028-02-29".into()),
            None,
        )
        .unwrap();
    }
    save_application(&mut conn, item(Status::Applied)).unwrap();
    for invalid in [
        "2027-02-29",
        "2028-04-31",
        "0000-01-01",
        "2028-1-1",
        "2028-02-29T00:00",
    ] {
        assert!(
            save_tracked_application(&mut conn, item(Status::Offer), Some(invalid.into()), None)
                .is_err()
        );
    }
    drop(conn);
    let mut conn = crate::store::open(&path).unwrap();
    let tracker = tracker_details(&conn).unwrap();
    assert_eq!(tracker.deadlines[0].due_date, "2028-02-29");
    assert_eq!(tracker.events.len(), 2);
    assert_eq!(tracker.events[1].status, Status::Applied);
    assert_eq!(tracker.events[1].due_date.as_deref(), Some("2028-02-29"));
    save_tracked_application(&mut conn, item(Status::Applied), None, None).unwrap();
    let tracker = tracker_details(&conn).unwrap();
    assert!(tracker.deadlines.is_empty());
    assert!(tracker.events[2].due_date.is_none());
    // Roll back both the new status and the date if recording the event fails.
    conn.execute_batch(
        "CREATE TRIGGER fail_event BEFORE INSERT ON application_event
        BEGIN SELECT RAISE(ABORT, 'test error'); END;",
    )
    .unwrap();
    assert!(
        save_tracked_application(
            &mut conn,
            item(Status::Closed),
            Some("2028-03-01".into()),
            None
        )
        .is_err()
    );
    assert_eq!(list_applications(&conn).unwrap(), [item(Status::Applied)]);
    assert!(tracker_details(&conn).unwrap().deadlines.is_empty());
}

#[test]
fn backup_rejects_invalid_deadlines_and_orphaned_events() {
    use crate::store::{backup, open};
    use serde_json::{Value, json};
    use std::path::Path;

    let mut conn = open(Path::new(":memory:")).unwrap();
    let old = json!({"version":1,"skills":[{"id":1,"name":"Rust"}],
        "vacancies":[{"id":1,"title":"Developer","company":"","skillIds":[1]}],"cases":[]});
    backup::restore(&mut conn, &old.to_string()).unwrap();
    for state in [Status::Planned, Status::Applied] {
        save_tracked_application(&mut conn, item(state), Some("2028-02-29".into()), None).unwrap();
    }
    let saved = backup::export(&mut conn).unwrap();

    let mut data: Value = serde_json::from_str(&saved).unwrap();
    assert_eq!(data["tracker"]["events"][0]["status"], "planned");
    assert_eq!(data["tracker"]["events"][1]["status"], "applied");
    data["tracker"]["deadlines"][0]["dueDate"] = json!("2027-02-29");
    assert!(backup::inspect(&data.to_string()).is_err());
    data["tracker"]["deadlines"][0]["dueDate"] = json!("2028-02-29");
    data["tracker"]["events"][1]["vacancyId"] = json!(999);
    assert!(backup::restore(&mut conn, &data.to_string()).is_err());
    assert_eq!(saved, backup::export(&mut conn).unwrap());
}

#[test]
fn reply_changes_share_the_application_event_and_roll_back_together() {
    use crate::store::{backup, open};
    use serde_json::{Value, json};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("replies.sqlite");
    let mut conn = open(&path).unwrap();
    let seed = json!({"version":1,"skills":[{"id":1,"name":"Rust"}],
        "vacancies":[{"id":1,"title":"Developer","company":"","skillIds":[1]}],"cases":[],
        "applications":[{"vacancyId":1,"status":"applied","nextAction":"Wait"}]});
    backup::restore(&mut conn, &seed.to_string()).unwrap();
    let mut legacy: Value = serde_json::from_str(&backup::export(&mut conn).unwrap()).unwrap();
    legacy["version"] = json!(16);
    legacy["applicationReplies"] = json!([{"vacancyId":1,"receivedAt":42}]);
    backup::restore(&mut conn, &legacy.to_string()).unwrap();

    let due = Some("2028-02-29".to_owned());
    let invite = json!({"kind":"invitation","stage":"technical","note":"Bring examples"});
    for _ in 0..2 {
        save_tracked_application(
            &mut conn,
            item(Status::Interview),
            due.clone(),
            Some(serde_json::from_value(invite.clone()).unwrap()),
        )
        .unwrap();
    }
    application_replies::set(&mut conn, 1, true).unwrap();
    drop(conn);
    let mut conn = open(&path).unwrap();
    let saved = backup::export(&mut conn).unwrap();
    let mut data: Value = serde_json::from_str(&saved).unwrap();
    assert_eq!(
        data["applicationReplies"],
        json!([{"vacancyId":1,"receivedAt":42,
        "kind":"invitation","stage":"technical","note":"Bring examples"}])
    );
    let events = data["tracker"]["events"].as_array().unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["reply"], invite);
    assert_eq!(events[0]["status"], "interview");
    assert_eq!(events[0]["dueDate"], "2028-02-29");
    backup::restore(&mut conn, &saved).unwrap();
    assert_eq!(backup::export(&mut conn).unwrap(), saved);

    data["tracker"]["events"][0]["reply"]["note"] = json!("X".repeat(2001));
    assert!(backup::restore(&mut conn, &data.to_string()).is_err());
    assert!(serde_json::from_value::<Details>(json!({"kind":"unknown"})).is_err());
    assert!(serde_json::from_value::<Details>(json!({"kind":"other","stage":"x"})).is_err());
    conn.execute_batch(
        "CREATE TRIGGER fail_event BEFORE INSERT ON application_event
        BEGIN SELECT RAISE(ABORT, 'test error'); END;",
    )
    .unwrap();
    let rejection = serde_json::from_value(json!({"kind":"rejection"})).unwrap();
    assert!(
        save_tracked_application(&mut conn, item(Status::Closed), None, Some(rejection)).is_err()
    );
    assert_eq!(backup::export(&mut conn).unwrap(), saved);
    conn.execute_batch("DROP TRIGGER fail_event").unwrap();

    save_tracked_application(&mut conn, item(Status::Interview), None, None).unwrap();
    assert_eq!(application_replies::list(&conn).unwrap().len(), 1);
    for _ in 0..2 {
        let clear = serde_json::from_value(json!({"kind":"none"})).unwrap();
        save_tracked_application(&mut conn, item(Status::Interview), None, Some(clear)).unwrap();
    }
    assert!(application_replies::list(&conn).unwrap().is_empty());
    let events = tracker_details(&conn).unwrap().events;
    assert_eq!(events.len(), 3);
    assert!(events[1].reply.is_none());
    assert_eq!(
        serde_json::to_value(&events[2].reply).unwrap(),
        json!({"kind":"none"})
    );
}
