use super::*;
use crate::store::{self, Job, backup, workspace};
use serde_json::{Value, json};
use std::path::Path;

fn job(db: &mut Connection) -> i64 {
    store::save_job(
        db,
        Job {
            id: None,
            title: "Developer".into(),
            company: "Example".into(),
            skills: vec!["Rust".into()],
        },
    )
    .unwrap()
}

fn opening(db: &mut Connection, id: i64) -> Session {
    let turn = Turn {
        text: String::new(),
        reply: Reply {
            feedback: String::new(),
            question: "What did you improve?".into(),
            card: None,
        },
        saved: false,
        audio_seconds: None,
    };
    append(db, id, None, None, Mode::Hr, "Practice", turn, None).unwrap()
}

fn answer(db: &mut Connection, id: i64, session: &Session, wav: &[u8]) -> Result<Session> {
    let turn = Turn {
        text: "I reduced latency.".into(),
        reply: Reply {
            feedback: "Add measurements.".into(),
            question: "How did you check the result?".into(),
            card: Some(Card {
                topic: "Performance".into(),
                question: session.turns[0].reply.question.clone(),
                brief: "Reduced latency.".into(),
                full: "I improved performance by reducing latency.".into(),
                follow_up: "Which metrics?".into(),
                verify: "Check the baseline.".into(),
            }),
        },
        audio_seconds: Some(3),
        saved: false,
    };
    append(
        db,
        id,
        Some(session.id),
        Some(&session.revision),
        session.mode,
        &session.title,
        turn,
        Some(wav),
    )
}

#[test]
fn reopens_voice_and_bookmark_per_rehearsal_and_cascades_deletion() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("rehearsals.sqlite");
    let mut db = store::open(&file).unwrap();
    let id = job(&mut db);
    let other = job(&mut db);
    let first = opening(&mut db, id);
    let second = opening(&mut db, id);
    let third = opening(&mut db, other);
    assert!(bookmark(&mut db, id, first.id, &first.revision, 0, true).is_err());
    // The audio constraint fails after both the revision and the message were written.
    assert!(answer(&mut db, id, &first, &[0; 20]).is_err());
    assert_eq!(get(&db, id, first.id).unwrap(), first);
    let wav = vec![3; 96_044];
    let next = answer(&mut db, id, &first, &wav).unwrap();
    assert!(answer(&mut db, id, &first, &wav).is_err());
    assert!(answer(&mut db, other, &next, &wav).is_err());
    assert!(get(&db, other, first.id).is_err());
    assert!(audio(&db, other, first.id, 1).is_err());
    assert!(bookmark(&mut db, other, first.id, &next.revision, 1, true).is_err());
    assert!(delete(&mut db, other, first.id, &next.revision).is_err());
    let marked = bookmark(&mut db, id, first.id, &next.revision, 1, true).unwrap();
    assert!(marked.turns[1].saved);
    assert_ne!(marked.revision, next.revision);
    assert!(delete(&mut db, id, first.id, &next.revision).is_err());
    drop(db);

    let mut db = store::open(&file).unwrap();
    let history = list(&db, id).unwrap();
    assert_eq!(history.len(), 2);
    assert_eq!(history.iter().find(|s| s.id == first.id).unwrap().count, 2);
    assert_eq!(list(&db, other).unwrap().len(), 1);
    assert!(workspace::list_applications(&db).unwrap().is_empty());
    assert_eq!(get(&db, id, first.id).unwrap(), marked);
    assert_eq!(audio(&db, id, first.id, 1).unwrap(), wav);
    assert!(audio(&db, id, first.id, 0).is_err());
    let unmarked = bookmark(&mut db, id, first.id, &marked.revision, 1, false).unwrap();
    assert!(!unmarked.turns[1].saved);
    delete(&mut db, id, first.id, &unmarked.revision).unwrap();
    assert_eq!(get(&db, id, second.id).unwrap(), second);
    let count: usize = db
        .query_row("SELECT count(*) FROM rehearsal_audio", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 0);
    store::delete_job(&mut db, id).unwrap();
    assert!(get(&db, id, second.id).is_err());
    assert_eq!(get(&db, other, third.id).unwrap(), third);
}

#[test]
fn backup_portable_text_only_restores_card_and_rejects_stale_replies_or_invalid_links() {
    let mut db = store::open(Path::new(":memory:")).unwrap();
    let id = job(&mut db);
    let mut legacy: Value = serde_json::from_str(&backup::export(&mut db).unwrap()).unwrap();
    legacy["version"] = json!(15);
    let first = opening(&mut db, id);
    let next = answer(&mut db, id, &first, &[1; 100]).unwrap();
    let saved = bookmark(&mut db, id, first.id, &next.revision, 1, true).unwrap();
    let copy = backup::export(&mut db).unwrap();
    assert!(!copy.contains("audioSeconds"));
    assert!(!copy.contains(&saved.revision));
    for (pointer, invalid) in [
        ("/version", json!(15)),
        ("/rehearsals/0/vacancyId", json!(9999)),
        ("/rehearsals/0/turns/0/saved", json!(true)),
        ("/rehearsals/0/turns/1/text", json!(" ")),
        (
            "/rehearsals/0/turns/1/reply/card/topic",
            json!("a".repeat(161)),
        ),
    ] {
        let mut value: Value = serde_json::from_str(&copy).unwrap();
        *value.pointer_mut(pointer).unwrap() = invalid;
        assert!(backup::restore(&mut db, &value.to_string()).is_err());
        assert_eq!(get(&db, id, first.id).unwrap(), saved);
    }

    backup::restore(&mut db, &copy).unwrap();
    let restored = get(&db, id, first.id).unwrap();
    assert!(restored.turns[1].saved);
    assert_eq!(restored.turns[1].reply, saved.turns[1].reply);
    assert!(restored.turns[1].audio_seconds.is_none());
    assert!(audio(&db, id, first.id, 1).is_err());
    assert_ne!(restored.revision, saved.revision);
    assert!(answer(&mut db, id, &saved, &[1; 100]).is_err());
    assert_eq!(backup::export(&mut db).unwrap(), copy);
    backup::restore(&mut db, &legacy.to_string()).unwrap();
    assert!(list(&db, id).unwrap().is_empty());
}
