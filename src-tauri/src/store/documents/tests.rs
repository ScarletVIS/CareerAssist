use super::*;
use std::path::Path;

fn setup(path: &Path) -> Connection {
    let db = super::super::open(path).unwrap();
    db.execute_batch(
        "INSERT INTO vacancy(id,title,company) VALUES(41,'Engineer','Fixture'),(42,'Other','');
         INSERT INTO story(id,title,action,result) VALUES(15,'Launch','Built it','Shipped'),(16,'Test','Verified','Passed');",
    ).unwrap();
    db
}

fn draft() -> Draft {
    Draft {
        vacancy_id: Some(41),
        kind: Kind::Resume,
        body: "Launch\nBuilt it\nShipped\n".into(),
        case_ids: vec![16, 15],
    }
}

#[test]
fn history_reopens_with_exact_sent_body_and_ordered_source_titles() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("docs.db");
    let mut db = setup(&path);
    let original = save(&mut db, draft()).unwrap();
    let letter = save(
        &mut db,
        Draft {
            kind: Kind::Letter,
            body: "Dear team".into(),
            ..draft()
        },
    )
    .unwrap();
    assert!(mark_sent(&mut db, 42, original.id).is_err());
    assert!(workspace::list_applications(&db).unwrap().is_empty());
    let sent = mark_sent(&mut db, 41, original.id).unwrap();
    assert!(sent.sent_at.is_some());
    assert_eq!(sent, mark_sent(&mut db, 41, original.id).unwrap());
    assert_eq!(
        workspace::list_applications(&db).unwrap()[0].status,
        workspace::Status::Applied
    );
    db.execute(
        "UPDATE story SET title='Updated',result='Changed' WHERE id=15",
        [],
    )
    .unwrap();
    drop(db);
    let db = super::super::open(&path).unwrap();
    let versions = list(&db, Some(41)).unwrap();
    let timeline = sent_versions(&db).unwrap();
    assert_eq!(timeline.len(), 1);
    assert_eq!(timeline[0].id, sent.id);
    assert_eq!(Some(timeline[0].sent_at), sent.sent_at);
    assert_eq!(versions, [letter, sent]);
    assert_eq!(versions[1].body, "Launch\nBuilt it\nShipped\n");
    assert_eq!(versions[1].sources[0].id, 16);
    assert_eq!(versions[1].sources[1].title, "Launch");
    assert!(list(&db, Some(42)).unwrap().is_empty());
}

#[test]
fn marking_a_version_preserves_next_step_and_later_status() {
    let mut db = setup(Path::new(":memory:"));
    let doc = save(&mut db, draft()).unwrap();
    db.execute(
        "INSERT INTO application(vacancy_id,status,next_action) VALUES(41,'planned','Call')",
        [],
    )
    .unwrap();
    mark_sent(&mut db, 41, doc.id).unwrap();
    let application = workspace::list_applications(&db).unwrap().pop().unwrap();
    assert_eq!(application.status, workspace::Status::Applied);
    assert_eq!(application.next_action, "Call");
    db.execute(
        "UPDATE application SET status='interview' WHERE vacancy_id=41",
        [],
    )
    .unwrap();
    let next = save(&mut db, draft()).unwrap();
    mark_sent(&mut db, 41, next.id).unwrap();
    assert_eq!(
        workspace::list_applications(&db).unwrap()[0].status,
        workspace::Status::Interview
    );
}

#[test]
fn failed_document_writes_are_atomic() {
    let mut db = setup(Path::new(":memory:"));
    for ids in [vec![], vec![15, 99], vec![15, 15]] {
        assert!(
            save(
                &mut db,
                Draft {
                    case_ids: ids,
                    ..draft()
                }
            )
            .is_err()
        );
    }
    assert!(
        save(
            &mut db,
            Draft {
                body: " \t ".into(),
                ..draft()
            }
        )
        .is_err()
    );
    assert_eq!(
        db.query_row("SELECT COUNT(*) FROM document_version", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
}

#[test]
fn backup_restores_frozen_source_names_and_rejects_broken_references() {
    let mut db = setup(Path::new(":memory:"));
    let doc = save(&mut db, draft()).unwrap();
    mark_sent(&mut db, 41, doc.id).unwrap();
    let docs = all(&db).unwrap();
    let vacancies = HashSet::from([41]);
    let stories = HashSet::from([15, 16]);
    validate(&docs, &vacancies, &stories, &vacancies).unwrap();
    assert!(validate(&docs, &vacancies, &stories, &HashSet::new()).is_err());
    assert!(validate(&docs, &vacancies, &HashSet::from([15]), &vacancies).is_err());
    let tx = db.transaction().unwrap();
    tx.execute("DELETE FROM document_version", []).unwrap();
    tx.execute("UPDATE story SET title='New title'", [])
        .unwrap();
    restore(&tx, &docs).unwrap();
    tx.commit().unwrap();
    assert_eq!(all(&db).unwrap(), docs);
}

#[test]
fn general_resumes_survive_without_a_case_and_stay_separate_from_vacancies() {
    let mut db = setup(Path::new(":memory:"));
    let with_job = save(&mut db, draft()).unwrap();
    let base = save(
        &mut db,
        Draft {
            vacancy_id: None,
            case_ids: vec![],
            ..draft()
        },
    )
    .unwrap();
    let linked = save(
        &mut db,
        Draft {
            vacancy_id: None,
            ..draft()
        },
    )
    .unwrap();
    assert!(
        save(
            &mut db,
            Draft {
                vacancy_id: None,
                kind: Kind::Letter,
                ..draft()
            }
        )
        .is_err()
    );
    assert!(mark_sent(&mut db, 41, base.id).is_err());
    assert_eq!(list(&db, Some(41)).unwrap(), [with_job]);
    assert_eq!(list(&db, None).unwrap(), [linked, base]);
    db.execute("INSERT INTO skill VALUES(1,'Rust','rust')", [])
        .unwrap();
    db.execute_batch("INSERT INTO vacancy_skill SELECT id,1 FROM vacancy; INSERT INTO story_skill SELECT id,1 FROM story").unwrap();
    let snapshot = crate::store::backup::export(&mut db).unwrap();
    crate::store::backup::restore(&mut db, &snapshot).unwrap();
    assert_eq!(crate::store::backup::export(&mut db).unwrap(), snapshot);
    assert_eq!(list(&db, None).unwrap().len(), 2);
}
