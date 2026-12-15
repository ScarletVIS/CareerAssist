use super::*;
use crate::store::{self, Story, backup, intake, workspace};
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
    let other = import(
        &mut db,
        "https://other.example",
        42,
        job("Engineer"),
        DESCRIPTION,
        Some("https://careers.example/other"),
    )
    .unwrap();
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
    let other = import(
        &mut db,
        SITE,
        3,
        job("Analyst"),
        DESCRIPTION,
        Some("https://careers.example/analyst"),
    )
    .unwrap();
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
        "publicationHistory",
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
    assert!(
        link_claim(
            &mut db,
            SITE,
            id,
            9,
            &original,
            Snapshot {
                description: "Stale",
                url: Some(URL),
                published: None
            }
        )
        .is_err()
    );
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
        Snapshot {
            description: "Edited on preview",
            url: Some(URL),
            published: Some("2026-12-02"),
        },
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
    assert_eq!(data["publicationHistory"][0]["day"], "2026-12-02");
    let mut duplicate = data.clone();
    duplicate["pendingPublications"] = json!([{"site":SITE,"vacancyId":id}]);
    assert!(backup::inspect(&duplicate.to_string()).is_err());
}

const LONG: &str = "We are looking for an engineer to design, build and maintain reliable Rust tools for our team. You will work on the test harness, document the public interface, and help other engineers plan safe migrations.";

fn draft(url: &str) -> intake::Draft {
    intake::Draft {
        title: "Engineer".into(),
        company: "Demo".into(),
        skills: vec!["Rust".into()],
        description: LONG.into(),
        url: url.into(),
        application_url: None,
        published_at: None,
        metadata: None,
    }
}

#[test]
fn matching_an_intake_link_attaches_the_catalog_without_overwriting_work() {
    let mut db = store::open(Path::new(":memory:")).unwrap();
    let raw = draft("https://krsk.hh.ru/vacancy/525?hhtmFrom=search");
    let edited = draft("https://careers.example/vacancy/46?utm_source=hh");
    let id = intake::save_review(
        &mut db,
        &edited,
        intake::Review {
            original: Some(&raw),
            ..Default::default()
        },
    )
    .unwrap()
    .id;
    let mut local = job("Local edit");
    local.id = Some(id);
    local.skills = vec!["SQL".into()];
    store::save_job(&mut db, local).unwrap();
    workspace::save_application(
        &mut db,
        workspace::Application {
            vacancy_id: id,
            status: workspace::Status::Applied,
            next_action: "Interview".into(),
        },
    )
    .unwrap();

    let canonical = Some("https://hh.ru/vacancy/525");
    assert_eq!(
        existing_id(&db, SITE, 42, "Server", "Demo", "updated", canonical).unwrap(),
        Some(id)
    );
    assert!(sources(&db, id).unwrap().is_empty());
    let mut without_skills = job("Server");
    without_skills.skills.clear();
    let imported = import(&mut db, SITE, 42, without_skills, "updated", canonical).unwrap();
    assert!(imported.existing);
    assert_eq!(imported.id, id);
    assert_eq!(linked_id(&db, SITE, id).unwrap(), Some(42));
    let other_url = Some("https://careers.example/vacancy/46");
    let repeat = import(&mut db, SITE, 43, job("Server"), "again", other_url).unwrap();
    assert!(repeat.existing);
    assert_eq!(repeat.id, id);
    assert_eq!(linked_id(&db, SITE, id).unwrap(), Some(42));
    assert_eq!(sources(&db, id).unwrap()[0].description, "updated");
    let other_site = "https://other.example";
    assert_eq!(
        shared_id(&db, other_site, "Server", "Demo", "", canonical).unwrap(),
        None
    );
    let another = import(&mut db, other_site, 42, job("Server"), "again", other_url).unwrap();
    assert!(another.existing);
    assert_eq!(another.id, id);
    assert_eq!(sources(&db, id).unwrap().len(), 2);
    assert_eq!(
        shared_id(&db, SITE, "Server", "Demo", "", canonical).unwrap(),
        Some(42)
    );
    let library = store::library(&mut db).unwrap();
    assert_eq!(library.vacancies.len(), 1);
    assert_eq!(library.vacancies[0].title, "Local edit");
    assert_eq!(library.vacancies[0].skills, ["SQL"]);
    assert_eq!(
        workspace::list_applications(&db).unwrap()[0].next_action,
        "Interview"
    );
    let backup = backup::export(&mut db).unwrap();
    backup::restore(&mut db, &backup).unwrap();
    assert_eq!(
        existing_id(&db, SITE, 44, "New", "Demo", "", canonical).unwrap(),
        Some(id)
    );
    assert_eq!(
        existing_id(&db, SITE, 45, "New", "Demo", "", other_url).unwrap(),
        Some(id)
    );
}

#[test]
fn catalog_matching_checks_entire_text_company_and_distinct_source_ids() {
    let mut db = store::open(Path::new(":memory:")).unwrap();
    let first = import(&mut db, SITE, 1, job("Engineer"), LONG, None).unwrap();
    let same = import(
        &mut db,
        SITE,
        2,
        job(" engineer "),
        &LONG.to_uppercase().replace(' ', "\n  "),
        None,
    )
    .unwrap();
    assert!(same.existing);
    assert_eq!(same.id, first.id);
    let mut other_company = job("Engineer");
    other_company.company = "Other".into();
    assert!(
        !import(&mut db, SITE, 3, other_company, LONG, None)
            .unwrap()
            .existing
    );
    assert!(
        !import(
            &mut db,
            SITE,
            4,
            job("Engineer"),
            &format!("{LONG} Updated"),
            None
        )
        .unwrap()
        .existing
    );
    assert!(
        !import(&mut db, SITE, 5, job("Analyst"), LONG, None)
            .unwrap()
            .existing
    );
    for id in 6..8 {
        assert!(
            !import(&mut db, SITE, id, job("Engineer"), "Short", None)
                .unwrap()
                .existing
        );
    }
    let numbered = format!("Separate role. {LONG}");
    for (id, url) in [
        (8, "https://t.me/example_jobs/12"),
        (9, "https://t.me/example_jobs/12?n=2"),
    ] {
        assert!(
            !import(&mut db, SITE, id, job("Engineer"), &numbered, Some(url))
                .unwrap()
                .existing
        );
    }
}

#[test]
fn pasted_catalog_post_is_not_duplicated_after_restore_or_snapshot_update() {
    let mut db = store::open(Path::new(":memory:")).unwrap();
    let first = import(
        &mut db,
        SITE,
        42,
        job("Engineer"),
        LONG,
        Some("https://t.me/example_jobs/12"),
    )
    .unwrap();
    let backup = backup::export(&mut db).unwrap();
    backup::restore(&mut db, &backup).unwrap();
    for url in ["https://t.me/s/Example_Jobs/012?single", ""] {
        let imported = intake::save(&mut db, &draft(url)).unwrap();
        assert!(imported.existing);
        assert_eq!(imported.id, first.id);
    }
    let changed = draft("https://t.me/example_jobs/12?n=2");
    assert_eq!(intake::find_duplicate(&db, &changed).unwrap(), None);
    link_snapshot(&mut db, SITE, first.id, 42, "Changed", Some(URL)).unwrap();
    assert_eq!(
        intake::find_duplicate(&db, &draft("https://t.me/example_jobs/12")).unwrap(),
        None
    );
    assert_eq!(
        intake::find_duplicate(&db, &draft(URL)).unwrap(),
        Some(first.id)
    );
    store::delete_job(&mut db, first.id).unwrap();
    assert_eq!(
        db.query_row("SELECT COUNT(*) FROM vacancy_exchange_key", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
}

#[test]
fn importing_a_pending_publication_does_not_resolve_an_uncertain_post() {
    let mut db = store::open(Path::new(":memory:")).unwrap();
    let id = store::save_job(&mut db, job("Engineer")).unwrap();
    db.execute(
        "INSERT INTO publication_pending(site,vacancy_id,description) VALUES(?1,?2,?3)",
        params![SITE, id, LONG],
    )
    .unwrap();
    assert!(reserved(&db, "https://jobs.example/api/v2", id).unwrap());
    let posting = ("Engineer", "Demo", LONG, None);
    assert_eq!(pending_id(&db, SITE, posting, Some(id)).unwrap(), None);
    assert_eq!(
        pending_id(&db, SITE, posting, Some(id + 1)).unwrap(),
        Some(id)
    );
    let before = backup::export(&mut db).unwrap();
    let result = import(&mut db, SITE, 42, job("Engineer"), LONG, None).unwrap();
    assert!(result.existing);
    assert_eq!(result.id, id);
    assert_eq!(backup::export(&mut db).unwrap(), before);
    assert_eq!(
        existing_id(
            &db,
            "https://other.example",
            42,
            "Engineer",
            "Demo",
            LONG,
            None
        )
        .unwrap(),
        None
    );
}

#[test]
fn failing_exchange_index_write_rolls_back_the_source_and_card() {
    let mut db = store::open(Path::new(":memory:")).unwrap();
    let id = intake::save(&mut db, &draft(URL)).unwrap().id;
    let before = backup::export(&mut db).unwrap();
    db.execute_batch(
        "CREATE TRIGGER fail_exchange_key BEFORE INSERT ON vacancy_exchange_key
        BEGIN SELECT RAISE(ABORT,'failed'); END",
    )
    .unwrap();
    assert!(import_example(&mut db, SITE, 4, job("Engineer")).is_err());
    assert!(import(&mut db, SITE, 5, job("Other"), LONG, None).is_err());
    assert!(sources(&db, id).unwrap().is_empty());
    assert_eq!(backup::export(&mut db).unwrap(), before);
}

#[test]
fn simultaneous_paste_and_catalog_import_create_one_local_vacancy() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db");
    let mut web = store::open(&path).unwrap();
    let mut local = store::open(&path).unwrap();
    let barrier = Barrier::new(2);
    let (pasted, shared) = std::thread::scope(|scope| {
        let paste = scope.spawn(|| {
            barrier.wait();
            intake::save(
                &mut local,
                &draft("https://krsk.hh.ru/vacancy/42?from=search"),
            )
            .unwrap()
        });
        barrier.wait();
        let shared = import(
            &mut web,
            SITE,
            23,
            job("Engineer"),
            "Updated",
            Some("https://hh.ru/vacancy/42"),
        )
        .unwrap();
        (paste.join().unwrap(), shared)
    });
    assert_eq!(pasted.id, shared.id);
    assert_ne!(pasted.existing, shared.existing);
    assert_eq!(linked_id(&local, SITE, pasted.id).unwrap(), Some(23));
    assert_eq!(store::library(&mut web).unwrap().vacancies.len(), 1);
}
