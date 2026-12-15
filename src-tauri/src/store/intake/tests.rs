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
        application_url: None,
        published_at: None,
        metadata: None,
    }
}

const POSTING: &str = "Maintain and improve the internal developer platform for a distributed team in Berlin. +    The role includes reviewing operational changes, designing release safeguards and writing service documentation. +    Applicants need production experience with Rust, Linux and PostgreSQL. Work with the product support team.";

#[test]
fn linkedin_reimport_fills_an_empty_description_without_replacing_the_saved_vacancy() {
    let profile = tempfile::tempdir().unwrap();
    let path = profile.path().join("library");
    let mut db = store::open(&path).unwrap();
    let mut posting = draft("https://www.linkedin.com/jobs/view/123");
    posting.description.clear();
    let id = save_review(
        &mut db,
        &posting,
        Review {
            analysis: Some("Only the title is available."),
            ..Review::default()
        },
    )
    .unwrap()
    .id;
    store::save_job(
        &mut db,
        Job {
            id: Some(id),
            title: "Edited title".into(),
            company: posting.company.clone(),
            skills: vec!["MySQL".into()],
        },
    )
    .unwrap();
    let card_without_description = posting.clone();
    posting.description = POSTING.into();
    let result = save_review(
        &mut db,
        &posting,
        Review {
            original: Some(&card_without_description),
            ..Review::default()
        },
    )
    .unwrap();
    assert_eq!(result.id, id);
    assert!(result.existing && result.description_updated);
    assert!(!save(&mut db, &posting).unwrap().description_updated);
    let other_posting = Draft {
        url: "https://example.org/job/123".into(),
        ..posting
    };
    assert_eq!(find_duplicate(&db, &other_posting).unwrap(), Some(id));
    drop(db);
    let db = store::open(&path).unwrap();
    let source = source(&db, id).unwrap().unwrap();
    assert_eq!(source.description, POSTING);
    assert!(source.analysis.is_none());
    let title: String = db
        .query_row("SELECT title FROM vacancy WHERE id=?1", [id], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(title, "Edited title");
}

fn drop_v10_tables(conn: &Connection) {
    store::drop_v11_tables(conn);
    conn.execute_batch(
        "DROP TABLE telegram_channel_post;
         DROP TABLE telegram_channel;
         DROP TABLE vacancy_analysis;
         DROP TABLE vacancy_intake_key;
         DROP INDEX intake_reviewed_url;
         PRAGMA user_version = 9;",
    )
    .unwrap();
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
    let tx = old.transaction().unwrap();
    tx.execute(
        "INSERT INTO vacancy(title,company) VALUES ('Existing','')",
        [],
    )
    .unwrap();
    let id = tx.last_insert_rowid();
    store::Owner::Vacancy
        .replace_skills(&tx, id, &["Rust".into()])
        .unwrap();
    tx.commit().unwrap();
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
        store::SCHEMA_VERSION
    );
}

#[test]
fn public_telegram_links_compare_by_channel_and_post_number() {
    for link in [
        "https://t.me/Example_Jobs/42",
        "https://t.me/s/EXAMPLE_JOBS/042/?single#context",
        "http://T.ME/Example_Jobs/42?embed=1&mode=tme",
    ] {
        assert_eq!(
            canonical_telegram_post(link).as_deref(),
            Some("https://t.me/example_jobs/42"),
            "{link}"
        );
    }
    for link in [
        "https://t.me.evil.example/example_jobs/42",
        "https://example.org@t.me/example_jobs/42",
        "https://t.me:8443/example_jobs/42",
        "https://t.me/c/123456/42",
        "https://t.me/example_jobs/42/17",
        "https://t.me/s/example_jobs",
        "https://t.me/example_jobs/0",
        "https://t.me/example_jobs/9999999999999",
    ] {
        assert!(canonical_telegram_post(link).is_none(), "{link}");
    }
}

#[test]
fn reposts_match_literal_meaningful_text_across_channels_and_paste() {
    let mut db = store::open(Path::new(":memory:")).unwrap();
    let original = Draft {
        description: POSTING.into(),
        ..draft("https://t.me/example_jobs/42")
    };
    let first = save(&mut db, &original).unwrap().id;
    for url in ["https://t.me/another_jobs/536", ""] {
        let copy = Draft {
            title: "Platform Engineer".into(),
            skills: vec![],
            company: String::new(),
            description: POSTING.replace(' ', " \t\n").to_uppercase(),
            ..draft(url)
        };
        assert_eq!(find_duplicate(&db, &copy).unwrap(), Some(first));
        let repeat = save(&mut db, &copy).unwrap();
        assert!(repeat.existing);
        assert_eq!(repeat.id, first);
    }

    let different_post = Draft {
        description: POSTING.replace("the product support team", "a new security division"),
        ..draft("https://t.me/example_jobs/43")
    };
    assert!(!save(&mut db, &different_post).unwrap().existing);
    let different_company = Draft {
        company: "Another employer".into(),
        description: POSTING.into(),
        ..draft("https://t.me/example_jobs/44")
    };
    assert!(!save(&mut db, &different_company).unwrap().existing);
    assert!(
        !save(&mut db, &draft("https://t.me/example_jobs/45"))
            .unwrap()
            .existing
    );
    assert!(
        !save(&mut db, &draft("https://t.me/example_jobs/46"))
            .unwrap()
            .existing
    );
    assert_eq!(store::library(&mut db).unwrap().vacancies.len(), 5);
}

#[test]
fn a_duplicate_telegram_link_stays_attached_after_its_text_changes_and_restore() {
    let mut db = store::open(Path::new(":memory:")).unwrap();
    let original = Draft {
        description: POSTING.into(),
        ..draft("https://t.me/example_jobs/42")
    };
    let first = save(&mut db, &original).unwrap().id;
    let repost = Draft {
        url: "https://t.me/s/ANOTHER_JOBS/053/?single".into(),
        ..original.clone()
    };
    let duplicate = save(&mut db, &repost).unwrap();
    assert!(duplicate.existing);
    assert_eq!(duplicate.id, first);

    let serialized = backup::export(&mut db).unwrap();
    let raw: Value = serde_json::from_str(&serialized).unwrap();
    assert_eq!(
        raw["intakeSources"][0]["telegramAliases"],
        json!(["https://t.me/another_jobs/53"])
    );
    let mut restored = store::open(Path::new(":memory:")).unwrap();
    backup::restore(&mut restored, &serialized).unwrap();
    for conn in [&mut db, &mut restored] {
        let changed = draft("https://t.me/another_jobs/53");
        assert_eq!(find_duplicate(conn, &changed).unwrap(), Some(first));
        let saved = save(conn, &changed).unwrap();
        assert!(saved.existing);
        assert_eq!(saved.id, first);
        assert_eq!(source(conn, first).unwrap().unwrap().url, original.url);
    }
}

#[test]
fn duplicate_backup_aliases_cannot_reassign_another_source() {
    let mut db = store::open(Path::new(":memory:")).unwrap();
    let primary = Draft {
        description: POSTING.into(),
        ..draft("https://t.me/example_jobs/42")
    };
    save(&mut db, &primary).unwrap();
    let other_url = "https://t.me/example_jobs/43";
    save(&mut db, &draft(other_url)).unwrap();
    let alias = "https://t.me/another_jobs/53";
    save(
        &mut db,
        &Draft {
            url: alias.into(),
            ..primary.clone()
        },
    )
    .unwrap();

    let serialized = backup::export(&mut db).unwrap();
    let raw: Value = serde_json::from_str(&serialized).unwrap();
    for aliases in [
        json!([other_url]),
        json!([alias, alias]),
        json!(["https://t.me/s/another_jobs/53"]),
        json!(["https://different.example/post/53"]),
    ] {
        let mut corrupted = raw.clone();
        corrupted["intakeSources"][0]["telegramAliases"] = aliases;
        assert!(backup::restore(&mut db, &corrupted.to_string()).is_err());
    }
    let mut corrupted = raw.clone();
    corrupted["intakeSources"][1]["telegramAliases"] = json!([alias]);
    assert!(backup::restore(&mut db, &corrupted.to_string()).is_err());
    let mut old = raw;
    old["version"] = json!(8);
    assert!(backup::restore(&mut db, &old.to_string()).is_err());
    assert_eq!(backup::export(&mut db).unwrap(), serialized);
}

#[test]
fn an_unrelated_reviewed_link_is_not_remembered_as_a_duplicate() {
    let mut db = store::open(Path::new(":memory:")).unwrap();
    let original = Draft {
        description: POSTING.into(),
        ..draft("https://t.me/example_jobs/42")
    };
    let id = save(&mut db, &original).unwrap().id;
    let other = draft("https://t.me/example_jobs/43");
    let result = save_review(
        &mut db,
        &other,
        Review {
            original: Some(&original),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(result.existing);
    assert_eq!(result.id, id);
    assert_eq!(find_duplicate(&db, &other).unwrap(), None);
}

#[test]
fn backfills_legacy_source_keys_and_regenerates_them_after_backup_restore() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library");
    let mut old = store::open(&path).unwrap();
    let original = Draft {
        description: POSTING.into(),
        ..draft("http://t.me/s/Example_Jobs/042?single")
    };
    let first = save(&mut old, &original).unwrap().id;
    let edited = Draft {
        description: format!("{POSTING} Updated team requirements and workplace."),
        ..draft("https://t.me/another_jobs/54")
    };
    let pre_edit = Draft {
        description: format!("{POSTING} An older description from a different posting."),
        ..draft("https://t.me/another_jobs/53")
    };
    let second = save_review(
        &mut old,
        &edited,
        Review {
            original: Some(&pre_edit),
            ..Default::default()
        },
    )
    .unwrap()
    .id;
    drop_v10_tables(&old);
    // SQLite v9 allowed another URL spelling for the same Telegram post.
    old.execute(
        "INSERT INTO vacancy(title, company) VALUES ('Earlier copy', 'Example')",
        [],
    )
    .unwrap();
    let legacy_copy = old.last_insert_rowid();
    let legacy_url = "https://t.me/s/example_jobs/42?from=legacy";
    old.execute(
        "INSERT INTO vacancy_intake(vacancy_id,title,company,skills,description,url)
         VALUES (?1,'Earlier copy','Example','[]',?2,?3)",
        params![legacy_copy, POSTING, legacy_url],
    )
    .unwrap();
    drop(old);

    let mut db = store::open(&path).unwrap();
    let checks = [
        (draft("https://t.me/example_jobs/42"), first),
        (draft(legacy_url), legacy_copy),
        (draft("https://t.me/another_jobs/53"), second),
        (draft("https://t.me/s/ANOTHER_JOBS/54/?embed=1"), second),
        (
            Draft {
                url: "https://t.me/another_jobs/99".into(),
                ..edited
            },
            second,
        ),
    ];
    let backup = backup::export(&mut db).unwrap();
    let mut restored = store::open(Path::new(":memory:")).unwrap();
    backup::restore(&mut restored, &backup).unwrap();
    for (post, id) in checks {
        assert_eq!(find_duplicate(&db, &post).unwrap(), Some(id));
        assert_eq!(find_duplicate(&restored, &post).unwrap(), Some(id));
    }
    assert_eq!(store::library(&mut db).unwrap().vacancies.len(), 3);
    assert_eq!(store::library(&mut restored).unwrap().vacancies.len(), 3);
    assert_eq!(source(&db, first).unwrap().unwrap().url, original.url);
}

#[test]
fn a_failed_dedup_key_write_rolls_back_the_vacancy_and_source() {
    let mut db = store::open(Path::new(":memory:")).unwrap();
    db.execute_batch(
        "CREATE TRIGGER fail_intake_key BEFORE INSERT ON vacancy_intake_key
         BEGIN SELECT RAISE(ABORT,'failure'); END",
    )
    .unwrap();
    let post = draft("https://t.me/example_jobs/42");
    assert!(save(&mut db, &post).is_err());
    assert_eq!(find_duplicate(&db, &post).unwrap(), None);
    assert!(store::library(&mut db).unwrap().vacancies.is_empty());
}

#[test]
fn simultaneous_imports_of_the_same_telegram_post_create_one_vacancy() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library");
    let mut initial = store::open(&path).unwrap();
    let barrier = std::sync::Barrier::new(2);
    let results = std::thread::scope(|scope| {
        let handles = [
            (store::open(&path).unwrap(), "https://t.me/Example_Jobs/42"),
            (
                store::open(&path).unwrap(),
                "https://t.me/s/example_jobs/042?single",
            ),
        ]
        .map(|(mut conn, url)| {
            let barrier = &barrier;
            scope.spawn(move || {
                barrier.wait();
                save(&mut conn, &draft(url)).unwrap()
            })
        });
        handles.map(|handle| handle.join().unwrap())
    });
    assert_eq!(results[0].id, results[1].id);
    assert_ne!(results[0].existing, results[1].existing);
    assert_eq!(store::library(&mut initial).unwrap().vacancies.len(), 1);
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
    old.as_object_mut().unwrap().remove("publicationHistory");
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
    legacy_backup
        .as_object_mut()
        .unwrap()
        .remove("publicationHistory");
    drop_v10_tables(&db);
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
        application_url: None,
        published_at: None,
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

#[test]
fn numbered_positions_in_one_telegram_post_keep_their_own_histories() {
    let mut db = store::open(Path::new(":memory:")).unwrap();
    let original = Draft {
        description: POSTING.into(),
        ..draft("https://t.me/example_jobs/42")
    };
    let first = save(&mut db, &original).unwrap().id;
    let mut second = original.clone();
    second.url.push_str("?n=2");
    let other = save(&mut db, &second).unwrap().id;
    assert_ne!(first, other);
    second.url.push_str("&single");
    assert_eq!(save(&mut db, &second).unwrap().id, other);
    for id in [first, other] {
        assert_eq!(
            store::publications::history(&db, Some(id)).unwrap().len(),
            1
        );
    }
}
