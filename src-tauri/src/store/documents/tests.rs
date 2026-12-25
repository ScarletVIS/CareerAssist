use super::*;
use std::path::Path;

fn setup(path: &Path) -> Connection {
    let db = super::super::open(path).unwrap();
    seed_cases_and_vacancies(&db);
    db
}

fn seed_cases_and_vacancies(db: &Connection) {
    db.execute_batch(
        "INSERT INTO vacancy(id,title,company) VALUES(41,'Engineer','Fixture'),(42,'Other','');
         INSERT INTO story(id,title,action,result) VALUES(15,'Launch','Built it','Shipped'),(16,'Test','Verified','Passed');",
    ).unwrap();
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
fn deletes_only_the_owned_version_and_retains_application_history() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("documents.db");
    let mut db = setup(&path);
    let sent = save(&mut db, draft()).unwrap();
    mark_sent(&mut db, 41, sent.id).unwrap();
    workspace::save_tracked_application(
        &mut db,
        workspace::Application {
            vacancy_id: 41,
            status: workspace::Status::Interview,
            next_action: "Confirm interview".into(),
        },
        Some("2030-12-01".into()),
        None,
    )
    .unwrap();
    let saved = save(&mut db, draft()).unwrap();
    let retained = save(&mut db, draft()).unwrap();
    let other = save(
        &mut db,
        Draft {
            vacancy_id: Some(42),
            ..draft()
        },
    )
    .unwrap();
    let other = mark_sent(&mut db, 42, other.id).unwrap();
    let general = save(
        &mut db,
        Draft {
            vacancy_id: None,
            ..draft()
        },
    )
    .unwrap();
    let applications = workspace::list_applications(&db).unwrap();
    let tracker = serde_json::to_value(workspace::tracker_details(&db).unwrap()).unwrap();
    let all_versions = all(&db).unwrap();
    assert!(delete(&db, Some(42), sent.id).is_err());
    assert!(delete(&db, None, saved.id).is_err());
    assert!(delete(&db, Some(41), general.id).is_err());
    assert_eq!(all(&db).unwrap(), all_versions);

    delete(&db, Some(41), sent.id).unwrap();
    delete(&db, Some(41), saved.id).unwrap();
    delete(&db, None, general.id).unwrap();
    assert!(delete(&db, Some(41), sent.id).is_err());
    drop(db);

    let db = super::super::open(&path).unwrap();
    let timeline = sent_versions(&db).unwrap();
    assert_eq!(timeline.len(), 1);
    assert_eq!(timeline[0].id, other.id);
    assert_eq!(list(&db, Some(41)).unwrap(), [retained]);
    assert_eq!(list(&db, Some(42)).unwrap(), [other]);
    assert!(list(&db, None).unwrap().is_empty());
    assert_eq!(workspace::list_applications(&db).unwrap(), applications);
    assert_eq!(
        serde_json::to_value(workspace::tracker_details(&db).unwrap()).unwrap(),
        tracker
    );
    let counts: (i64, i64) = db
        .query_row(
            "SELECT (SELECT COUNT(*) FROM document_source), (SELECT COUNT(*) FROM story)",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(counts, (4, 2));
}

#[test]
fn migrating_v20_preserves_version_ids_and_prevents_reuse_after_delete() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("documents.db");
    let old = super::super::open_v20_fixture(&path);
    seed_cases_and_vacancies(&old);
    old.execute_batch(
        "INSERT INTO document_version(id,vacancy_id,kind,body,sent_at) VALUES
          (5,NULL,'resume','General resume',NULL), (60,41,'letter','Sent letter',42);
         INSERT INTO document_source VALUES(60,0,16,'Frozen title'), (60,1,15,'Frozen second title');",
    )
    .unwrap();
    let expected = all(&old).unwrap();
    drop(old);

    let db = super::super::open(&path).unwrap();
    assert_eq!(all(&db).unwrap(), expected);
    assert_eq!(
        db.query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))
            .unwrap(),
        super::super::SCHEMA_VERSION
    );
    delete(&db, Some(41), 60).unwrap();
    drop(db);

    let mut db = super::super::open(&path).unwrap();
    let newer = save(&mut db, draft()).unwrap();
    assert!(newer.id > 60);
    assert!(delete(&db, Some(41), 60).is_err());
    assert_eq!(list(&db, Some(41)).unwrap(), [newer]);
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
    let newer = save(&mut db, draft()).unwrap();
    delete(&db, Some(41), newer.id).unwrap();
    crate::store::backup::restore(&mut db, &snapshot).unwrap();
    assert_eq!(crate::store::backup::export(&mut db).unwrap(), snapshot);
    assert_eq!(list(&db, None).unwrap().len(), 2);
    let next = save(&mut db, draft()).unwrap();
    assert!(next.id > newer.id);
    assert!(delete(&db, Some(41), newer.id).is_err());
}
