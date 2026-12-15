use super::*;
use crate::store::{self, Job, Story};
use std::path::Path;

fn settings(provider: Provider) -> Settings<'static> {
    Settings {
        provider,
        input: "Rust",
        interval_minutes: 30,
        limit: 20,
        enabled: true,
    }
}

fn post(url: &str) -> Draft {
    Draft {
        title: "Backend developer".into(),
        company: "Example".into(),
        skills: vec!["Rust".into()],
        description: "Build local tools".into(),
        url: url.into(),
        application_url: None,
        published_at: None,
        metadata: None,
    }
}

#[test]
fn migrates_a_v11_profile_and_reopens_searches_queue_and_provider_cooldown() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("profile.sqlite");
    let mut conn = store::open(&path).unwrap();
    let vacancy_id = store::save_job(
        &mut conn,
        Job {
            id: None,
            title: "Backend developer".into(),
            company: "Example".into(),
            skills: vec!["Rust".into()],
        },
    )
    .unwrap();
    store::save_story(
        &mut conn,
        Story {
            id: None,
            title: "Built an editor".into(),
            action: "Added a test runner".into(),
            result: "Faster checks".into(),
            skills: vec!["Rust".into()],
        },
    )
    .unwrap();
    let report = store::report(&mut conn, vacancy_id).unwrap();
    store::linkedin_searches::save(&conn, None, "Rust", 30, 20, true, 10).unwrap();
    store::drop_v12_tables(&conn);
    conn.execute_batch("PRAGMA user_version=11").unwrap();
    drop(conn);

    let mut conn = store::open(&path).unwrap();
    assert_eq!(store::report(&mut conn, vacancy_id).unwrap(), report);
    assert_eq!(store::linkedin_searches::list(&conn).unwrap().len(), 1);
    assert_eq!(
        conn.query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))
            .unwrap(),
        store::SCHEMA_VERSION
    );
    let hh = save(&conn, None, &settings(Provider::Hh), 10).unwrap();
    let geekjob = save(&conn, None, &settings(Provider::Geekjob), 10).unwrap();
    let getmatch = save(&conn, None, &settings(Provider::Getmatch), 10).unwrap();
    for (provider, id) in [
        (Provider::Hh, hh.id),
        (Provider::Geekjob, geekjob.id),
        (Provider::Getmatch, getmatch.id),
    ] {
        assert!(due(&conn, provider, 1809).unwrap().is_empty());
        assert_eq!(due(&conn, provider, 1810).unwrap(), [id]);
    }
    let pending = post("https://hh.ru/vacancy/7");
    let skipped = post("https://hh.ru/vacancy/8");
    let run = claim(&conn, hh.id, 10, true).unwrap().unwrap();
    finish(
        &mut conn,
        &run,
        20,
        &[pending.clone(), skipped.clone()],
        None,
    )
    .unwrap()
    .unwrap();
    dismiss(&mut conn, hh.id, std::slice::from_ref(&skipped.url)).unwrap();
    assert_eq!(block_until(&conn, Provider::Hh, 2700).unwrap(), 2700);
    assert_eq!(block_until(&conn, Provider::Hh, 2000).unwrap(), 2700);
    drop(conn);

    let mut conn = store::open(&path).unwrap();
    assert_eq!(blocked_until(&conn, Provider::Hh).unwrap(), 2700);
    assert_eq!(list(&conn, Provider::Hh).unwrap()[0].next_at, 2700);
    assert!(due(&conn, Provider::Hh, 2699).unwrap().is_empty());
    assert_eq!(due(&conn, Provider::Geekjob, 2699).unwrap(), [geekjob.id]);
    assert_eq!(due(&conn, Provider::Getmatch, 2699).unwrap(), [getmatch.id]);
    assert!(claim(&conn, hh.id, 2699, false).unwrap().is_none());
    assert!(claim(&conn, hh.id, 2700, false).unwrap().is_some());
    assert_eq!(
        inbox(&conn, hh.id).unwrap().as_slice(),
        std::slice::from_ref(&pending)
    );
    let next = claim(&conn, hh.id, 2700, false).unwrap().unwrap();
    let result = finish(&mut conn, &next, 2710, &[pending, skipped], None)
        .unwrap()
        .unwrap();
    assert_eq!(result.pending, 1);
}

#[test]
fn catalog_cursor_commits_with_posts_and_only_for_the_current_search() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("catalog.sqlite");
    let mut conn = store::open(&path).unwrap();
    let mut config = settings(Provider::Lever);
    config.input = "catalog:ats-directory";
    let id = save(&conn, None, &config, 1).unwrap().id;
    let mut run = claim(&conn, id, 2, true).unwrap().unwrap();
    assert!(run.catalog_cursor.is_empty());
    run.catalog_cursor = "https://jobs.lever.co/first".into();
    let first = post("https://jobs.lever.co/first/1");
    finish(&mut conn, &run, 3, std::slice::from_ref(&first), None)
        .unwrap()
        .unwrap();
    drop(conn);

    let mut conn = store::open(&path).unwrap();
    let mut next = claim(&conn, id, 4, true).unwrap().unwrap();
    assert_eq!(next.catalog_cursor, run.catalog_cursor);
    assert!(next.known.contains(&first.url));
    next.catalog_cursor = "https://jobs.lever.co/second".into();
    let second = post("https://jobs.lever.co/second/2");
    let invalid = post("https://foreign.example/3");
    assert!(finish(&mut conn, &next, 5, &[invalid, second], None).is_err());
    let current = claim(&conn, id, 6, true).unwrap().unwrap();
    assert_eq!(current.catalog_cursor, run.catalog_cursor);
    assert_eq!(inbox(&conn, id).unwrap(), [first]);

    config.interval_minutes = 45;
    save(&conn, Some(id), &config, 7).unwrap();
    assert!(finish(&mut conn, &next, 8, &[], None).unwrap().is_none());
    let updated = claim(&conn, id, 9, true).unwrap().unwrap();
    assert_eq!(updated.catalog_cursor, run.catalog_cursor);
    config.input = "https://jobs.lever.co/manual";
    save(&conn, Some(id), &config, 10).unwrap();
    let manual = claim(&conn, id, 11, true).unwrap().unwrap();
    assert!(manual.catalog_cursor.is_empty());
}

#[test]
fn reopens_and_updates_legacy_hh_search_without_credentials() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("profile.sqlite");
    let mut conn = store::open(&path).unwrap();
    let settings = settings(Provider::Hh);
    let search = save(&conn, None, &settings, 1).unwrap();
    conn.execute(
        "UPDATE vacancy_search SET contact='dev@example.test' WHERE id=?1",
        [search.id],
    )
    .unwrap();
    let run = claim(&conn, search.id, 2, true).unwrap().unwrap();
    let pending = post("https://hh.ru/vacancy/7");
    finish(&mut conn, &run, 3, std::slice::from_ref(&pending), None).unwrap();
    drop(conn);

    let conn = store::open(&path).unwrap();
    let legacy = list(&conn, Provider::Hh).unwrap().pop().unwrap();
    let json = serde_json::to_value(&legacy).unwrap();
    assert!(json.get("contact").is_none());
    assert!(json.get("token").is_none());
    assert_eq!(legacy.id, search.id);
    assert_eq!(legacy.pending, 1);
    assert_eq!(
        claim(&conn, legacy.id, 4, true).unwrap().unwrap().input,
        "Rust"
    );
    assert_eq!(
        save(&conn, Some(legacy.id), &settings, 4).unwrap().id,
        legacy.id
    );
    assert_eq!(inbox(&conn, legacy.id).unwrap(), [pending]);
    let contact: String = conn
        .query_row(
            "SELECT contact FROM vacancy_search WHERE id=?1",
            [legacy.id],
            |row| row.get(0),
        )
        .unwrap();
    assert!(contact.is_empty());
}

#[test]
fn preserves_the_queue_on_failures_and_hides_vacancies_saved_from_another_flow() {
    let mut conn = store::open(Path::new(":memory:")).unwrap();
    let search = save(&conn, None, &settings(Provider::Getmatch), 1).unwrap();
    let first = post("https://getmatch.ru/vacancies/1");
    let second = post("https://getmatch.ru/vacancies/2");
    let run = claim(&conn, search.id, 1, true).unwrap().unwrap();
    let partial = finish(
        &mut conn,
        &run,
        2,
        &[first.clone(), second.clone()],
        Some("Частичный ответ / Partial response"),
    )
    .unwrap()
    .unwrap();
    assert_eq!(partial.pending, 2);
    assert_eq!(
        inbox(&conn, search.id).unwrap(),
        [first.clone(), second.clone()]
    );
    assert_eq!(
        partial.last_error.as_deref(),
        Some("Частичный ответ / Partial response")
    );
    assert_eq!(partial.next_at, 1802);

    let run = claim(&conn, search.id, 3, true).unwrap().unwrap();
    let failed = finish(&mut conn, &run, 4, &[], Some("Нет сети / Offline"))
        .unwrap()
        .unwrap();
    assert_eq!(failed.pending, 2);
    let run = claim(&conn, search.id, 5, true).unwrap().unwrap();
    let third = post("https://getmatch.ru/vacancies/3");
    let malformed = post("https://foreign.example/jobs/4");
    assert!(finish(&mut conn, &run, 6, &[malformed, third], None).is_err());
    assert_eq!(list(&conn, Provider::Getmatch).unwrap()[0].next_at, 1804);
    assert_eq!(
        inbox(&conn, search.id).unwrap(),
        [first.clone(), second.clone()]
    );

    store::intake::save(&mut conn, &first).unwrap();
    assert_eq!(list(&conn, Provider::Getmatch).unwrap()[0].pending, 1);
    assert_eq!(inbox(&conn, search.id).unwrap(), [second]);
    remove(&conn, search.id).unwrap();
    assert!(inbox(&conn, search.id).unwrap().is_empty());
}

#[test]
fn rejects_invalid_settings_and_discards_incoming_results_from_changed_searches() {
    let mut conn = store::open(Path::new(":memory:")).unwrap();
    let mut settings = settings(Provider::Geekjob);
    settings.interval_minutes = 29;
    assert!(save(&conn, None, &settings, 1).is_err());
    settings.interval_minutes = 30;
    settings.limit = 101;
    assert!(save(&conn, None, &settings, 1).is_err());
    settings.limit = 20;
    let search_id = save(&conn, None, &settings, 1).unwrap().id;
    let run = claim(&conn, search_id, 1, true).unwrap().unwrap();
    settings.enabled = false;
    save(&conn, Some(search_id), &settings, 2).unwrap();
    let stale = post("https://geekjob.ru/vacancy/abcd");
    assert!(
        finish(&mut conn, &run, 3, &[stale], None)
            .unwrap()
            .is_none()
    );
    assert!(due(&conn, Provider::Geekjob, 1802).unwrap().is_empty());
    assert!(inbox(&conn, search_id).unwrap().is_empty());
    assert!(claim(&conn, search_id, 1802, true).unwrap().is_some());
    settings.provider = Provider::Getmatch;
    assert!(save(&conn, Some(search_id), &settings, 3).is_err());
    assert_eq!(list(&conn, Provider::Geekjob).unwrap()[0].id, search_id);

    let run = claim(&conn, search_id, 4, true).unwrap().unwrap();
    let reviewed = post("https://geekjob.ru/vacancy/ef01");
    finish(&mut conn, &run, 5, std::slice::from_ref(&reviewed), None)
        .unwrap()
        .unwrap();
    dismiss(&mut conn, search_id, std::slice::from_ref(&reviewed.url)).unwrap();
    let run = claim(&conn, search_id, 6, true).unwrap().unwrap();
    assert_eq!(run.known, HashSet::from([reviewed.url]));
}

#[test]
fn queued_dates_survive_repeated_scans_reopen_and_import_from_a_stale_preview() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("pending.sqlite");
    let mut conn = store::open(&path).unwrap();
    let search = save(&conn, None, &settings(Provider::Hh), 0).unwrap();
    let first = post("https://hh.ru/vacancy/42");
    let mut listing = first.clone();
    for day in [
        None,
        Some("2026-12-01"),
        Some("2026-12-03"),
        Some("2026-12-01"),
        None,
    ] {
        listing.published_at = day.map(str::to_owned);
        let run = claim(&conn, search.id, 1, true).unwrap().unwrap();
        finish(&mut conn, &run, 2, std::slice::from_ref(&listing), None).unwrap();
        listing.description = "Do not overwrite the reviewed text".into();
    }
    drop(conn);
    let mut conn = store::open(&path).unwrap();
    let queued = inbox(&conn, search.id).unwrap();
    assert_eq!(queued.len(), 1);
    assert_eq!(queued[0].description, first.description);
    assert_eq!(queued[0].published_at.as_deref(), Some("2026-12-03"));
    assert!(
        serde_json::to_value(&queued[0])
            .unwrap()
            .get("previousPublicationDays")
            .is_none()
    );
    let id = store::intake::save(&mut conn, &first).unwrap().id;
    let history =
        serde_json::to_value(store::publications::history(&conn, Some(id)).unwrap()).unwrap();
    assert_eq!(history.as_array().unwrap().len(), 2);
    assert_eq!(history[0]["day"], "2026-12-03");
    assert_eq!(history[1]["day"], "2026-12-01");
    assert!(
        history
            .as_array()
            .unwrap()
            .iter()
            .all(|entry| entry["confirmed"] == true)
    );
    assert!(inbox(&conn, search.id).unwrap().is_empty());
}

#[test]
fn repeated_hh_scan_records_a_new_day_without_changing_hidden_status() {
    let mut conn = store::open(Path::new(":memory:")).unwrap();
    let search = save(&conn, None, &settings(Provider::Hh), 0).unwrap();
    let mut draft = post("https://hh.ru/vacancy/42");
    draft.published_at = Some("2026-12-01".into());
    let id = store::intake::save(&mut conn, &draft).unwrap().id;
    conn.execute(
        "INSERT INTO vacancy_inbox(vacancy_id,provider,status) VALUES(?1,'hh','hidden')",
        [id],
    )
    .unwrap();
    for (now, day) in [(1, "2026-12-01"), (2, "2026-12-02"), (3, "2026-12-02")] {
        draft.published_at = Some(day.into());
        let claim = claim(&conn, search.id, now, true).unwrap().unwrap();
        finish(&mut conn, &claim, now, std::slice::from_ref(&draft), None).unwrap();
    }
    assert_eq!(
        store::publications::history(&conn, Some(id)).unwrap().len(),
        2
    );
    assert_eq!(
        conn.query_row(
            "SELECT status FROM vacancy_inbox WHERE vacancy_id=?1",
            [id],
            |row| row.get::<_, String>(0)
        )
        .unwrap(),
        "hidden"
    );
    assert!(inbox(&conn, search.id).unwrap().is_empty());
    assert_eq!(store::library(&mut conn).unwrap().vacancies.len(), 1);
}
