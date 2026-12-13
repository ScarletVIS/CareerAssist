use super::*;
use crate::store::{self, Story, backup, workspace};
use serde_json::{Value, json};
use std::sync::{Arc, Barrier};

const SITE: &str = "https://jobs.example";
const URL: &str = "https://careers.example/open";
const DESCRIPTION: &str = "Build a test app";

fn import_example(conn: &mut Connection, site: &str, id: i64, job: Job) -> Result<Imported> {
    import(conn, site, id, job, DESCRIPTION, Some(URL))
}

fn job(title: &str) -> Job {
    Job {
        id: None,
        title: title.into(),
        company: "Demo".into(),
        skills: vec!["Rust".into()],
    }
}

#[test]
fn v3_migrates_without_inventing_remote_ids_and_import_survives_restart() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db");
    let mut old = Connection::open(&path).unwrap();
    for ddl in [
        include_str!("../../schema.sql"),
        include_str!("../../schema-v2.sql"),
        include_str!("../../schema-tracker.sql"),
        include_str!("../../schema-documents.sql"),
        include_str!("../../schema-fit.sql"),
        "PRAGMA user_version=3",
    ] {
        old.execute_batch(ddl).unwrap();
    }
    let tx = old.transaction().unwrap();
    tx.execute(
        "INSERT INTO vacancy(title,company) VALUES ('Engineer','Demo')",
        [],
    )
    .unwrap();
    let manual_id = tx.last_insert_rowid();
    store::Owner::Vacancy
        .replace_skills(&tx, manual_id, &["Rust".into()])
        .unwrap();
    tx.commit().unwrap();
    store::save_story(
        &mut old,
        Story {
            id: None,
            title: "Synthetic fact".into(),
            action: "Built".into(),
            result: "Faster".into(),
            skills: vec!["Rust".into()],
        },
    )
    .unwrap();
    old.execute("INSERT INTO document_version(id,vacancy_id,kind,body,sent_at) VALUES(45,?1,'resume','Old version',NULL)",[manual_id]).unwrap();
    old.execute(
        "INSERT INTO document_source SELECT 45,0,id,title FROM story",
        [],
    )
    .unwrap();
    drop(old);

    let mut db = store::open(&path).unwrap();
    let report = store::report(&mut db, manual_id).unwrap();
    assert!(
        report.contains("1 из 1") && report.contains("Synthetic fact") && report.contains("Faster")
    );
    let saved = store::documents::list(&db, Some(manual_id)).unwrap();
    assert_eq!(saved[0].id, 45);
    assert_eq!(saved[0].sources[0].title, "Synthetic fact");
    let first = import_example(&mut db, SITE, 42, job("Engineer")).unwrap();
    assert!(!first.existing);
    assert_ne!(manual_id, first.id);
    let mut renamed = job("Local edit");
    renamed.id = Some(first.id);
    renamed.skills.push("SQLite".into());
    store::save_job(&mut db, renamed).unwrap();
    workspace::save_application(
        &mut db,
        workspace::Application {
            vacancy_id: first.id,
            status: workspace::Status::Applied,
            next_action: "Interview".into(),
        },
    )
    .unwrap();
    let expected = store::report(&mut db, first.id).unwrap();
    drop(db);

    let mut db = store::open(&path).unwrap();
    let again = import_example(
        &mut db,
        "https://jobs.example/",
        42,
        job("Renamed on server"),
    )
    .unwrap();
    assert!(again.existing);
    assert_eq!(again.id, first.id);
    assert_eq!(store::report(&mut db, first.id).unwrap(), expected);
    assert_eq!(
        workspace::list_applications(&db).unwrap()[0].next_action,
        "Interview"
    );
    let other = import_example(&mut db, "https://other.example", 42, job("Engineer")).unwrap();
    assert_ne!(other.id, first.id);
    assert_eq!(store::library(&mut db).unwrap().vacancies.len(), 3);
}

#[test]
fn missing_skills_and_failed_source_insert_roll_back_the_whole_import() {
    let mut db = store::open(Path::new(":memory:")).unwrap();
    let mut empty = job("Needs review");
    empty.skills.clear();
    assert!(import_example(&mut db, SITE, 42, empty).is_err());
    db.execute_batch("CREATE TRIGGER reject_source BEFORE INSERT ON catalog_vacancy BEGIN SELECT RAISE(ABORT,'simulated failure'); END").unwrap();
    assert!(import_example(&mut db, SITE, 42, job("Engineer")).is_err());
    let snapshot = store::library(&mut db).unwrap();
    assert!(snapshot.vacancies.is_empty());
    assert!(snapshot.skills.is_empty());
}

#[test]
fn backup_restores_provenance_rejects_damaged_mappings_and_reads_v2() {
    let mut db = store::open(Path::new(":memory:")).unwrap();
    let imported = import_example(&mut db, SITE, 2, job("Engineer")).unwrap();
    let other = import_example(&mut db, SITE, 3, job("Analyst")).unwrap();
    let snapshot = backup::export(&mut db).unwrap();
    let raw: Value = serde_json::from_str(&snapshot).unwrap();
    assert_eq!(
        raw["catalogSources"][0],
        json!({"site":SITE,"remoteId":2,"vacancyId":imported.id,"description":DESCRIPTION,"url":URL})
    );
    for (path, bad) in [
        ("/catalogSources/0/remoteId", json!(3)),
        ("/catalogSources/0/remoteId", json!(0)),
        (
            "/catalogSources/0/remoteId",
            json!(9_007_199_254_740_992_i64),
        ),
        ("/catalogSources/0/site", json!("https://jobs.example/")),
        ("/catalogSources/0/url", json!("javascript:void(0)")),
        (
            "/catalogSources/0/site",
            json!("https://example:secret@jobs.example"),
        ),
        ("/catalogSources/0/vacancyId", json!(900)),
        ("/catalogSources/0/vacancyId", json!(other.id)),
        ("/catalogSources", Value::Null),
    ] {
        let mut data = raw.clone();
        *data.pointer_mut(path).unwrap() = bad;
        assert!(backup::inspect(&data.to_string()).is_err(), "{path}");
        assert!(
            backup::restore(&mut db, &data.to_string()).is_err(),
            "{path}"
        );
    }
    assert_eq!(backup::export(&mut db).unwrap(), snapshot);
    let mut old = raw;
    old.as_object_mut().unwrap().remove("experience");
    old["version"] = json!(2);
    for field in [
        "catalogSources",
        "pendingPublications",
        "chatTurns",
        "intakeSources",
    ] {
        old.as_object_mut().unwrap().remove(field);
    }
    backup::restore(&mut db, &old.to_string()).unwrap();
    let independent = import_example(&mut db, SITE, 2, job("Re-import")).unwrap();
    assert!(!independent.existing);
    backup::restore(&mut db, &snapshot).unwrap();
    let same = import_example(&mut db, SITE, 2, job("Re-import")).unwrap();
    assert!(same.existing);
    assert_eq!(same.id, imported.id);
    assert_eq!(backup::export(&mut db).unwrap(), snapshot);
}

#[test]
fn concurrent_imports_on_separate_connections_create_one_local_card() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db");
    let _ = store::open(&path).unwrap();
    let barrier = Arc::new(Barrier::new(2));
    let results = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..2)
            .map(|_| {
                let barrier = Arc::clone(&barrier);
                let mut db = store::open(&path).unwrap();
                scope.spawn(move || {
                    barrier.wait();
                    import_example(&mut db, SITE, 1, job("Synthetic vacancy")).unwrap()
                })
            })
            .collect();
        workers
            .into_iter()
            .map(|worker| worker.join().unwrap())
            .collect::<Vec<_>>()
    });
    assert_eq!(results[0].id, results[1].id);
    assert_ne!(results[0].existing, results[1].existing);
}

use std::path::Path;

#[test]
fn linking_a_local_card_to_multiple_sites_is_idempotent_and_preserves_original_details() {
    let mut db = store::open(Path::new(":memory:")).unwrap();
    let first = import_example(&mut db, SITE, 2, job("Example")).unwrap();
    let other = "https://other.example";
    link_snapshot(&mut db, SITE, first.id, 2, DESCRIPTION, Some(URL)).unwrap();
    assert!(link_snapshot(&mut db, SITE, first.id, 9, "different", None).is_err());
    link_snapshot(&mut db, other, first.id, 7, "Other", None).unwrap();
    assert_eq!(linked_id(&db, SITE, first.id).unwrap(), Some(2));
    assert_eq!(linked_id(&db, other, first.id).unwrap(), Some(7));
    assert!(
        import_example(&mut db, other, 7, job("Already linked"))
            .unwrap()
            .existing
    );
    let snapshot = backup::export(&mut db).unwrap();
    backup::restore(&mut db, &snapshot).unwrap();
    let stored = sources(&db, first.id).unwrap();
    assert_eq!(stored.len(), 2);
    assert_eq!(stored[0].description, DESCRIPTION);
    assert_eq!(stored[0].url.as_deref(), Some(URL));
    assert!(stored[1].url.is_none());
    link_snapshot(&mut db, SITE, first.id, 2, "Published revision", None).unwrap();
    let revised = sources(&db, first.id).unwrap();
    assert_eq!(revised[0].description, "Published revision");
    assert!(revised[0].url.is_none());
    assert_eq!(revised[1].description, "Other");
}

#[test]
fn pending_publication_survives_restore_and_clears_only_with_confirmed_link() {
    let mut db = store::open(Path::new(":memory:")).unwrap();
    let id = store::save_job(&mut db, job("Demo")).unwrap();
    db.execute(
        "INSERT INTO publication_pending(site,vacancy_id,description) VALUES(?1,?2,?3)",
        params![SITE, id, "Edited on preview"],
    )
    .unwrap();
    let claim = |conn: &Connection| {
        conn.query_row(
            "SELECT claim FROM publication_pending WHERE site=?1 AND vacancy_id=?2",
            params![SITE, id],
            |r| r.get::<_, String>(0),
        )
        .unwrap()
    };
    let original = claim(&db);
    let before = backup::export(&mut db).unwrap();
    backup::restore(&mut db, &before).unwrap();
    assert_eq!(backup::export(&mut db).unwrap(), before);
    let restored = claim(&db);
    assert_ne!(original, restored);
    assert!(link_claim(&mut db, SITE, id, 9, &original, "Stale", Some(URL)).is_err());
    assert_eq!(backup::export(&mut db).unwrap(), before);
    let restored_data: Value = serde_json::from_str(&before).unwrap();
    assert_eq!(
        restored_data["pendingPublications"][0]["description"],
        "Edited on preview"
    );
    let mut oversize = restored_data.clone();
    oversize["pendingPublications"][0]["description"] = json!("я".repeat(20_001));
    assert!(backup::inspect(&oversize.to_string()).is_err());
    let mut missing_description = restored_data;
    missing_description["pendingPublications"][0]
        .as_object_mut()
        .unwrap()
        .remove("description");
    let mut legacy_db = store::open(Path::new(":memory:")).unwrap();
    backup::restore(&mut legacy_db, &missing_description.to_string()).unwrap();
    let legacy: Value = serde_json::from_str(&backup::export(&mut legacy_db).unwrap()).unwrap();
    assert_eq!(legacy["pendingPublications"][0]["description"], "");
    link_claim(
        &mut db,
        SITE,
        id,
        9,
        &restored,
        "Edited on preview",
        Some(URL),
    )
    .unwrap();
    let data: Value = serde_json::from_str(&backup::export(&mut db).unwrap()).unwrap();
    assert_eq!(data["pendingPublications"], json!([]));
    assert_eq!(data["catalogSources"][0]["remoteId"], 9);
    assert_eq!(
        data["catalogSources"][0]["description"],
        "Edited on preview"
    );
    assert_eq!(data["catalogSources"][0]["url"], URL);
    let mut duplicate = data.clone();
    duplicate["pendingPublications"] = json!([{"site":SITE,"vacancyId":id}]);
    assert!(backup::inspect(&duplicate.to_string()).is_err());
}
