use super::*;
use crate::store::{self, Story, backup};
use serde_json::{Value, json};
use std::path::Path;

fn draft(url: &str) -> Draft {
    Draft {
        title: "Developer".into(),
        company: "Example".into(),
        skills: vec!["Rust".into(), "SQL".into()],
        description: "Build local tools".into(),
        url: url.into(),
        metadata: None,
    }
}

#[test]
fn migrate_v4_and_reopen_without_changing_existing_matches() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library");
    let mut old = Connection::open(&path).unwrap();
    for ddl in [
        include_str!("../../schema.sql"),
        include_str!("../../schema-v2.sql"),
        include_str!("../../schema-tracker.sql"),
        include_str!("../../schema-documents.sql"),
        include_str!("../../schema-fit.sql"),
        include_str!("../../schema-catalog.sql"),
    ] {
        old.execute_batch(ddl).unwrap();
    }
    let id = store::save_job(
        &mut old,
        Job {
            id: None,
            title: "Existing".into(),
            company: String::new(),
            skills: vec!["Rust".into()],
        },
    )
    .unwrap();
    store::save_story(
        &mut old,
        Story {
            id: None,
            title: "Case".into(),
            action: "Built".into(),
            result: "Shipped".into(),
            skills: vec!["Rust".into()],
        },
    )
    .unwrap();
    drop(old);
    let mut db = store::open(&path).unwrap();
    assert!(source(&db, id).unwrap().is_none());
    let before = store::report(&mut db, id).unwrap();
    assert!(before.contains("1 из 1") && before.contains("Shipped"));
    let other = save(&mut db, &draft("https://jobs.example/1")).unwrap();
    drop(db);
    let mut db = store::open(&path).unwrap();
    assert_eq!(store::report(&mut db, id).unwrap(), before);
    assert_eq!(
        source(&db, other.id).unwrap().unwrap().description,
        "Build local tools"
    );
    assert_eq!(
        db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        9
    );
}

#[test]
fn duplicate_url_and_duplicate_block_preserve_local_edits_after_backup() {
    let mut db = store::open(Path::new(":memory:")).unwrap();
    let with_url = draft("https://JOBS.EXAMPLE:443/jobs/1");
    let block = draft("");
    let first = save(&mut db, &with_url).unwrap();
    let second = save(&mut db, &block).unwrap();
    assert_ne!(first.id, second.id);
    for id in [first.id, second.id] {
        store::save_job(
            &mut db,
            Job {
                id: Some(id),
                title: "My edits".into(),
                company: "Personal".into(),
                skills: vec!["Linux".into()],
            },
        )
        .unwrap();
    }
    let saved = backup::export(&mut db).unwrap();
    let mut dest = store::open(Path::new(":memory:")).unwrap();
    backup::restore(&mut dest, &saved).unwrap();
    let mut changed = draft("https://jobs.example/jobs/1");
    changed.description.push('!');
    let by_url = save(&mut dest, &changed).unwrap();
    let mut same_block = block.clone();
    same_block.skills = vec![" sql ".into(), "rust".into()];
    let by_block = save(&mut dest, &same_block).unwrap();
    assert!(by_url.existing && by_block.existing);
    assert_eq!((by_url.id, by_block.id), (first.id, second.id));
    assert_eq!(backup::export(&mut dest).unwrap(), saved);
    let mut other_block = block;
    other_block.company = "Other employer".into();
    assert!(!save(&mut dest, &other_block).unwrap().existing);
}

#[test]
fn invalid_source_and_failed_mapping_leave_library_untouched() {
    let mut db = store::open(Path::new(":memory:")).unwrap();
    let before = backup::export(&mut db).unwrap();
    for url in [
        "file:///tmp/example",
        "invalid",
        "https://user:pass@jobs.example",
    ] {
        assert!(save(&mut db, &draft(url)).is_err());
    }
    let mut bad = draft("");
    bad.skills = vec![" ".into()];
    assert!(save(&mut db, &bad).is_err());
    db.execute_batch("CREATE TRIGGER fail_intake BEFORE INSERT ON vacancy_intake BEGIN SELECT RAISE(ABORT,'failure'); END").unwrap();
    assert!(save(&mut db, &draft("")).is_err());
    assert_eq!(backup::export(&mut db).unwrap(), before);
}

#[test]
fn imports_without_disclosed_skills_survive_edit_report_reopen_and_restore() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library");
    let mut db = store::open(&path).unwrap();
    let mut by_url = draft("https://jobs.example/3");
    by_url.skills.clear();
    let mut block = by_url.clone();
    block.url.clear();
    let id = save(&mut db, &by_url).unwrap().id;
    let block_id = save(&mut db, &block).unwrap().id;
    let job = |id, skills| Job {
        id,
        title: "Edited".into(),
        company: "Demo".into(),
        skills,
    };
    assert!(store::save_job(&mut db, job(None, vec![])).is_err());
    store::save_job(&mut db, job(Some(id), vec![])).unwrap();
    assert!(
        store::report(&mut db, id)
            .unwrap()
            .contains("нет требований к навыкам")
    );
    let before = backup::export(&mut db).unwrap();
    drop(db);
    let mut db = store::open(&path).unwrap();
    backup::restore(&mut db, &before).unwrap();
    for (draft, id) in [(&by_url, id), (&block, block_id)] {
        let repeated = save(&mut db, draft).unwrap();
        assert!(repeated.existing);
        assert_eq!(repeated.id, id);
    }
    assert_eq!(backup::export(&mut db).unwrap(), before);
    let mut raw: Value = serde_json::from_str(&before).unwrap();
    raw["intakeSources"] = json!([]);
    assert!(backup::restore(&mut db, &raw.to_string()).is_err());
    raw.as_object_mut().unwrap().remove("experience");
    raw["version"] = json!(3);
    raw.as_object_mut().unwrap().remove("intakeSources");
    assert!(backup::restore(&mut db, &raw.to_string()).is_err());
    store::save_job(&mut db, job(Some(id), vec!["Rust".into()])).unwrap();
    assert!(store::save_job(&mut db, job(Some(id), vec![])).is_err());
}

#[test]
fn backup_checks_source_references_and_accepts_v3_without_intake() {
    let mut db = store::open(Path::new(":memory:")).unwrap();
    let id = save(&mut db, &draft("https://jobs.example/1")).unwrap().id;
    let before = backup::export(&mut db).unwrap();
    let raw: Value = serde_json::from_str(&before).unwrap();
    for (path, value) in [
        ("/intakeSources", Value::Null),
        ("/intakeSources/0/vacancyId", json!(999)),
        ("/intakeSources/0/draft/url", json!("file:///bad")),
        (
            "/intakeSources",
            json!([raw["intakeSources"][0], raw["intakeSources"][0]]),
        ),
    ] {
        let mut bad = raw.clone();
        *bad.pointer_mut(path).unwrap() = value;
        assert!(backup::inspect(&bad.to_string()).is_err(), "{path}");
        assert!(
            backup::restore(&mut db, &bad.to_string()).is_err(),
            "{path}"
        );
    }
    assert_eq!(backup::export(&mut db).unwrap(), before);
    let mut old = raw;
    old.as_object_mut().unwrap().remove("experience");
    old["version"] = json!(3);
    old.as_object_mut().unwrap().remove("intakeSources");
    backup::restore(&mut db, &old.to_string()).unwrap();
    assert!(source(&db, id).unwrap().is_none());
    assert_eq!(store::library(&mut db).unwrap().vacancies[0].id, Some(id));
}

#[test]
fn reviewed_import_migrates_reopens_and_deduplicates_using_original_input() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library");
    let mut db = store::open(&path).unwrap();
    let legacy_id = save(&mut db, &draft("https://jobs.example/legacy"))
        .unwrap()
        .id;
    store::save_story(
        &mut db,
        Story {
            id: None,
            title: "Case".into(),
            action: "Built".into(),
            result: "Shipped".into(),
            skills: vec!["Rust".into()],
        },
    )
    .unwrap();
    let legacy_report = store::report(&mut db, legacy_id).unwrap();
    let mut legacy_backup: Value = serde_json::from_str(&backup::export(&mut db).unwrap()).unwrap();
    legacy_backup["version"] = json!(7);
    db.execute_batch(
        "ALTER TABLE vacancy_intake DROP COLUMN analysis;
         ALTER TABLE vacancy_intake DROP COLUMN reviewed_description;
         ALTER TABLE vacancy_intake DROP COLUMN reviewed_url;
         PRAGMA user_version = 8",
    )
    .unwrap();
    drop(db);
    let mut db = store::open(&path).unwrap();
    assert!(source(&db, legacy_id).unwrap().unwrap().analysis.is_none());
    assert_eq!(store::report(&mut db, legacy_id).unwrap(), legacy_report);
    backup::restore(&mut db, &legacy_backup.to_string()).unwrap();
    assert_eq!(store::report(&mut db, legacy_id).unwrap(), legacy_report);

    let original = draft("");
    let reviewed = Draft {
        title: "Desktop engineer".into(),
        skills: vec!["Rust".into()],
        description: format!("Reviewed text\n{}", "Details. ".repeat(300)),
        url: "https://jobs.example/corrected".into(),
        metadata: Some(Metadata {
            location: "Tomsk".into(),
            work_format: "hybrid".into(),
            employment_type: Some("fullTime".into()),
            salary_min: Some(150_000),
            salary: Some(200_000),
            salary_basis_unknown: true,
            currency: "RUB".into(),
            period: "month".into(),
            ..Default::default()
        }),
        ..original.clone()
    };
    let requirements = Requirements {
        months: Some(24),
        languages: vec![careerassist::fit::Language {
            code: "en".into(),
            level: "b2".into(),
            certificate: String::new(),
        }],
        seniority: "middle".into(),
    };
    let summary = "Build desktop tools. Two years of experience and English B2 required.";
    let id = save_review(
        &mut db,
        &reviewed,
        Review {
            original: Some(&original),
            analysis: Some(summary),
            requirements: Some(&requirements),
        },
    )
    .unwrap()
    .id;
    drop(db);
    let mut db = store::open(&path).unwrap();
    let check_analysis = |db: &mut Connection| {
        let snapshot = source(db, id).unwrap().unwrap();
        assert_eq!(snapshot.description, reviewed.description.trim());
        assert_eq!(snapshot.url, reviewed.url);
        assert_eq!(snapshot.analysis.as_deref(), Some(summary));
        let fit = serde_json::to_value(fit::get(db, id).unwrap()).unwrap();
        assert_eq!(fit["vacancy"]["months"], 24);
        assert_eq!(
            fit["vacancy"]["languages"],
            json!([{"code":"en","level":"b2"}])
        );
        assert_eq!(fit["vacancy"]["seniority"], "middle");
        assert_eq!(fit["vacancy"]["salaryMin"], 150_000);
        assert_eq!(fit["vacancy"]["salaryBasisUnknown"], true);
        assert_eq!(
            store::library(db).unwrap().vacancies[0].title,
            reviewed.title
        );
    };
    check_analysis(&mut db);
    let snapshot = backup::export(&mut db).unwrap();
    let mut dest = store::open(Path::new(":memory:")).unwrap();
    backup::restore(&mut dest, &snapshot).unwrap();
    check_analysis(&mut dest);

    let mut different_suggestion = reviewed.clone();
    different_suggestion.title = "Different title".into();
    different_suggestion.url.clear();
    let result = save_review(
        &mut dest,
        &different_suggestion,
        Review {
            original: Some(&original),
            analysis: Some("Different summary"),
            requirements: None,
        },
    )
    .unwrap();
    assert!(result.existing);
    assert_eq!(result.id, id);
    assert_eq!(save(&mut dest, &draft(&reviewed.url)).unwrap().id, id);
    assert_eq!(backup::export(&mut dest).unwrap(), snapshot);
}

#[test]
fn invalid_requirements_or_oversized_analysis_roll_back_reviewed_import() {
    let mut db = store::open(Path::new(":memory:")).unwrap();
    let before = backup::export(&mut db).unwrap();
    let item = draft("");
    let invalid = Requirements {
        seniority: "fictional".into(),
        ..Default::default()
    };
    let oversized = "я".repeat(4001);
    for review in [
        Review {
            requirements: Some(&invalid),
            ..Default::default()
        },
        Review {
            analysis: Some(&oversized),
            ..Default::default()
        },
    ] {
        assert!(save_review(&mut db, &item, review).is_err());
        assert_eq!(backup::export(&mut db).unwrap(), before);
    }
}
