use super::*;
use crate::store::{self, Job, backup};
use std::path::Path;

fn job(conn: &mut Connection) -> i64 {
    store::save_job(
        conn,
        Job {
            id: None,
            title: "Test role".into(),
            company: "Demo".into(),
            skills: vec!["Rust".into()],
        },
    )
    .unwrap()
}

#[test]
fn history_is_scoped_ordered_and_stale_replies_cannot_overwrite_later_turns() {
    let mut db = store::open(Path::new(":memory:")).unwrap();
    let first = job(&mut db);
    let second = job(&mut db);
    let start = history(&mut db, first).unwrap();
    assert!(history(&mut db, 987).is_err());
    let result = append_turn(
        &mut db,
        first,
        &start.revision,
        "Prepare me",
        "Practice this example.",
    )
    .unwrap();
    assert!(append_turn(&mut db, first, &start.revision, "Stale", "Reply").is_err());
    assert!(append_turn(&mut db, second, &result.revision, "Wrong vacancy", "Reply").is_err());
    let next = append_turn(
        &mut db,
        first,
        &result.revision,
        "Next?",
        "Review the role.",
    )
    .unwrap();
    let pairs: Vec<_> = next
        .messages
        .iter()
        .map(|m| (m.role, m.text.as_str()))
        .collect();
    assert_eq!(
        pairs,
        [
            ("user", "Prepare me"),
            ("assistant", "Practice this example."),
            ("user", "Next?"),
            ("assistant", "Review the role.")
        ]
    );
    assert!(history(&mut db, second).unwrap().messages.is_empty());
    let cleared = clear(&mut db, first).unwrap();
    assert!(cleared.messages.is_empty());
    assert!(append_turn(&mut db, first, &next.revision, "Before clear", "Reply").is_err());
    assert_ne!(clear(&mut db, first).unwrap().revision, cleared.revision);
}

#[test]
fn chat_reopens_survives_backup_and_restore_invalidates_pending_replies() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db");
    let mut db = store::open(&path).unwrap();
    let id = job(&mut db);
    let revision = history(&mut db, id).unwrap().revision;
    let revision = append_turn(&mut db, id, &revision, "Question?", "Answer.")
        .unwrap()
        .revision;
    let snapshot = backup::export(&mut db).unwrap();
    drop(db);
    let mut db = store::open(&path).unwrap();
    assert_eq!(history(&mut db, id).unwrap().revision, revision);
    backup::restore(&mut db, &snapshot).unwrap();
    assert_ne!(history(&mut db, id).unwrap().revision, revision);
    assert!(append_turn(&mut db, id, &revision, "Late question", "Late response").is_err());
    assert_eq!(backup::export(&mut db).unwrap(), snapshot);
    let mut invalid: serde_json::Value = serde_json::from_str(&snapshot).unwrap();
    invalid["chatTurns"][0]["answer"] = serde_json::json!(" ");
    assert!(backup::inspect(&invalid.to_string()).is_err());
    assert!(backup::restore(&mut db, &invalid.to_string()).is_err());
    assert_eq!(backup::export(&mut db).unwrap(), snapshot);
}
