use super::*;

const URL: &str = "https://hh.ru/vacancy/1234567890";

fn intake(original: &str) -> (Connection, i64) {
    let mut conn = store::open(std::path::Path::new(":memory:")).unwrap();
    let draft = store::intake::Draft {
        title: "Data Engineer".into(),
        company: "Example".into(),
        skills: vec!["Rust".into()],
        description: "Build data pipelines and test operational software.".into(),
        url: original.into(),
        application_url: None,
        published_at: Some("2025-10-02".into()),
        metadata: Some(store::intake::Metadata {
            salary_min: Some(5000),
            salary: Some(7000),
            currency: "USD".into(),
            period: "month".into(),
            work_format: "remote".into(),
            location: "Madrid".into(),
            employment_type: Some("fullTime".into()),
            remote_scope: Some(careerassist::fit::RemoteScope::Worldwide),
            ..Default::default()
        }),
    };
    let mut edited = draft.clone();
    edited.url = format!("{URL}?utm_source=test");
    let id = store::intake::save_review(
        &mut conn,
        &edited,
        store::intake::Review {
            original: Some(&draft),
            analysis: Some("private analysis"),
            requirements: Some(&store::fit::Requirements {
                months: Some(24),
                seniority: "senior".into(),
                languages: vec![careerassist::fit::Language {
                    code: "en".into(),
                    level: "b2".into(),
                    certificate: "private certificate".into(),
                }],
            }),
        },
    )
    .unwrap()
    .id;
    (conn, id)
}

fn snapshot(conn: &mut Connection, id: i64) -> Result<Card> {
    preview(&conn.transaction().unwrap(), id)
}

#[test]
fn preview_excludes_local_data_and_rechecks_source_history() {
    let (mut conn, id) = intake(URL);
    let card = snapshot(&mut conn, id).unwrap();
    assert_eq!(card.url, URL);
    assert_eq!(card.details.languages[0].code, "en");
    assert_eq!(card.published_at.as_deref(), Some("2025-10-02"));
    assert!(!serde_json::to_string(&card).unwrap().contains("private"));
    assert_eq!(snapshot(&mut conn, id + 1).err(), Some(BLOCKED));
    for text in [
        "от 150 000 до 200 000",
        "150 000–200 000 ₽",
        "120,000 - 140,000 USD",
        "120000 - 150000",
    ] {
        assert!(!contact(text), "{text}");
    }
    for text in [
        "test@example.org",
        "t.me/recruiter",
        "+7 (999) 123-45-67",
        "8 999 111 22 33",
        "89991234567",
        "89999 123456",
        "wa.me/123456789",
    ] {
        conn.execute("UPDATE vacancy_intake SET reviewed_description=?1", [text])
            .unwrap();
        assert_eq!(snapshot(&mut conn, id).err(), Some("private_content"));
    }
    for raw in [
        "https://himalayas.app/companies/example/jobs/engineer",
        "https://example.com/unknown",
        "https://hh.ru/vacancy/42",
    ] {
        let (mut conn, id) = intake(raw);
        assert_eq!(snapshot(&mut conn, id).err(), Some(BLOCKED));
    }
}

#[test]
fn empty_skills_backup_id_collisions_and_restore_guards() {
    let site = "http://127.0.0.1:43210";
    let (mut src, id) = intake(URL);
    let mut card = snapshot(&mut src, id).unwrap();
    card.skills.clear();
    card.description = "a".repeat(2050);
    let mut db = store::open(std::path::Path::new(":memory:")).unwrap();
    let rev = crate::browser_profiles::revision(&db).unwrap();
    let saved = store::catalog::v3::import(&mut db, site, 45, card.clone(), &rev).unwrap();
    assert!(!saved.existing);
    let fit = serde_json::to_value(store::fit::get(&mut db, saved.id).unwrap()).unwrap();
    assert_eq!(fit["description"], "");
    let backup = store::backup::export(&mut db).unwrap();
    store::backup::restore(&mut db, &backup).unwrap();
    assert_eq!(
        store::catalog::sources(&db, saved.id).unwrap()[0].description,
        card.description
    );
    assert!(store::catalog::v3::import(&mut db, site, 45, card.clone(), &rev).is_err());
    let rev = crate::browser_profiles::revision(&db).unwrap();
    card.url = "https://hh.ru/vacancy/333".into();
    assert!(store::catalog::v3::import(&mut db, site, 45, card, &rev).is_err());
    assert_eq!(store::vacancy_choices(&db).unwrap().len(), 1);
}

#[test]
fn production_is_opt_in_and_cannot_be_used_by_the_live_test() {
    let dev = "http://127.0.0.1:18000/api/v3";
    let packaged = Some(PRODUCTION_API);
    assert_eq!(configured_base(None, None), None);
    assert_eq!(configured_base(None, Some(dev)), None);
    assert_eq!(configured_base(None, packaged).as_deref(), packaged);
    assert_eq!(
        configured_base(Some(PRODUCTION_API.as_ref()), None).as_deref(),
        packaged
    );
    assert_eq!(
        configured_base(Some(dev.as_ref()), packaged).as_deref(),
        Some(dev)
    );
    assert!(configured_base(Some("".as_ref()), packaged).is_none());
    assert!(configured_base(Some("invalid".as_ref()), packaged).is_none());
    assert!(local_base(PRODUCTION_API).is_none());
    assert!(local_base("https://homeassistjob.com/api/v3/").is_none());
}

#[test]
fn production_requests_and_imports_use_the_same_https_origin() {
    let base = base_url("https://homeassistjob.com/api/v3/").unwrap();
    let pilot = Pilot::new(Some(base));
    let request = pilot
        .signed(
            &Installation::test("test".into()),
            Method::GET,
            "/vacancies",
            None,
        )
        .unwrap()
        .build()
        .unwrap();
    assert_eq!(
        request.url().as_str(),
        "https://homeassistjob.com/api/v3/vacancies"
    );
    let origin = pilot.base().unwrap().strip_suffix("/api/v3").unwrap();
    let (mut src, id) = intake(URL);
    let card = snapshot(&mut src, id).unwrap();
    let mut db = store::open(std::path::Path::new(":memory:")).unwrap();
    let rev = crate::browser_profiles::revision(&db).unwrap();
    let saved = store::catalog::v3::import(&mut db, origin, 42, card.clone(), &rev).unwrap();
    assert_eq!(
        store::catalog::sources(&db, saved.id).unwrap()[0].site,
        "https://homeassistjob.com"
    );
    let again = store::catalog::v3::import(&mut db, origin, 42, card, &rev).unwrap();
    assert!(again.existing);
    assert_eq!(again.id, saved.id);
}

#[test]
fn pin_origin_and_reject_untrusted_responses() {
    let base = "http://127.0.0.1:18000/api/v3";
    assert_eq!(base_url(base).as_deref(), Some(base));
    for input in [
        "http://127.0.0.1:18000/api/v2",
        "http://127.0.0.1:1@evil.org/api/v3",
        "https://host.example/api/v3",
        "http://homeassistjob.com/api/v3",
        "https://homeassistjob.com:444/api/v3",
        "https://homeassistjob.com@host.example/api/v3",
        "https://homeassistjob.com.example/api/v3",
        "https://api.homeassistjob.com/api/v3",
        "https://homeassistjob.com/api/v3?query",
        "https://homeassistjob.com/api/v3#section",
        "https://homeassistjob.com/api/v3//",
        "http://127.0.0.1:0/api/v3",
    ] {
        assert!(base_url(input).is_none());
    }
    let page = |url, source| {
        json!({"data":[{"id":42,"url":url,"source":source}],"nextCursor":"42"}).to_string()
    };
    assert!(read_page(page(URL, "hh").as_bytes(), None).is_ok());
    assert!(read_page(page(URL, "hh").as_bytes(), Some("42")).is_err());
    assert!(
        read_page(page(URL, "demo").as_bytes(), None)
            .unwrap()
            .data
            .is_empty()
    );
    assert!(read_page(page(URL, "habr").as_bytes(), None).is_err());
    assert!(read_page(page("https://example.org/", "hh").as_bytes(), None).is_err());
    let ack = br#"{"results":[{"requestId":"one","status":"created","id":12}]}"#;
    assert_eq!(receipt(ack, "one").unwrap().id, Some(12));
    assert!(receipt(ack, "two").is_err());
    assert!(
        receipt(
            br#"{"results":[{"requestId":"one","status":"created"}]}"#,
            "one"
        )
        .is_err()
    );
}

#[tokio::test]
async fn cancelling_login_drops_callback_and_keeps_catalog_locked() {
    let (conn, _) = intake(URL);
    let db = Collection::new(conn);
    let pilot = Pilot {
        base: Some("http://127.0.0.1:18431/api/v3".into()),
        session: Mutex::new(None),
        pending_login: Default::default(),
        remembered: Default::default(),
    };
    assert_eq!(pilot.list(&db, None).await.err(), Some(UNAUTHORIZED));
    assert_eq!(pilot.enable(&db, true).await, Err(UNAUTHORIZED));
    let launched = tokio::sync::Notify::new();
    let login = pilot.login(&db, true, async |url: &str| {
        let url = reqwest::Url::parse(url).unwrap();
        assert_eq!(url.path(), "/account/connect");
        let fields: std::collections::HashMap<_, _> = url.query_pairs().collect();
        assert_eq!(fields["lang"], "en");
        assert_eq!(fields["desktop_state"].len(), 43);
        assert_eq!(fields["desktop_challenge"].len(), 43);
        assert_eq!(fields["desktop_key"].len(), 64);
        assert_eq!(fields.len(), 5);
        launched.notify_one();
        Ok(())
    });
    let cancel = async {
        launched.notified().await;
        pilot.logout().await.unwrap();
    };
    let (result, ()) = tokio::join!(login, cancel);
    assert_eq!(result, Err("login_cancelled"));
    assert!(pilot.session.lock().await.is_none());
}

async fn browser(raw: &str) -> std::result::Result<(), String> {
    let failed = "test browser login failed";
    let url = reqwest::Url::parse(raw).map_err(|_| failed)?;
    let port = url
        .query_pairs()
        .find(|(key, _)| key == "desktop_port")
        .ok_or(failed)?
        .1;
    let client = client()?;
    let page = client.get(raw).send().await.map_err(|_| failed)?;
    let cookie = page
        .headers()
        .get("set-cookie")
        .and_then(|v| v.to_str().ok())
        .and_then(|value| value.split_once(';'))
        .ok_or(failed)?
        .0
        .to_owned();
    let html = page.text().await.map_err(|_| failed)?;
    let field = |name: &str| {
        let pattern = format!(r#"name="{name}" value=""#);
        html.split_once(&pattern)
            .and_then(|(_, tail)| tail.split_once('"'))
            .map(|(value, _)| value)
            .ok_or(failed)
    };
    let request = field("request")?;
    let csrf = field("csrf")?;
    let login = std::env::var("CAREERASSIST_TEST_LOGIN").map_err(|_| failed)?;
    let password = std::env::var("CAREERASSIST_TEST_PASSWORD").map_err(|_| failed)?;
    let response = client
        .post(format!(
            "{}/account/connect",
            url.origin().ascii_serialization()
        ))
        .header("cookie", cookie)
        .form(&[
            ("request", request),
            ("csrf", csrf),
            ("login", &login),
            ("password", &password),
            ("approve", "yes"),
            ("lang", "ru"),
        ])
        .send()
        .await
        .map_err(|_| failed)?;
    if response.status() != StatusCode::SEE_OTHER {
        return Err(failed.into());
    }
    let location = response
        .headers()
        .get("location")
        .and_then(|h| h.to_str().ok())
        .ok_or(failed)?;
    if !location.starts_with(&format!("http://127.0.0.1:{port}/careerassist/callback?")) {
        return Err(failed.into());
    }
    send(client.get(location), StatusCode::OK).await?;
    Ok(())
}

#[tokio::test]
#[ignore = "Requires a fresh local jobAssist API v3, set CAREERASSIST_CATALOG_V3_URL"]
async fn live() {
    // Never inherit a release URL for a test that publishes synthetic data.
    let base = std::env::var("CAREERASSIST_CATALOG_V3_URL")
        .ok()
        .as_deref()
        .and_then(local_base)
        .expect("set CAREERASSIST_CATALOG_V3_URL to a fresh loopback test API");
    let local = || Pilot::new(Some(base.clone()));
    let (mut conn, id) = intake(URL);
    let card = snapshot(&mut conn, id).unwrap();
    let db = Collection::new(conn);
    let writer = local();
    let reader = local();
    assert_eq!(writer.enable(&db, false).await, Err("consent_required"));
    assert_eq!(
        writer.share(&db, id, &card, true).await.err(),
        Some(UNAUTHORIZED)
    );
    writer.login(&db, false, browser).await.unwrap();
    assert_eq!(
        writer.share(&db, id, &card, true).await.err(),
        Some("consent_required")
    );
    writer.enable(&db, true).await.unwrap();
    assert_eq!(
        writer.share(&db, id, &card, false).await.err(),
        Some("consent_required")
    );
    let mut changed = card.clone();
    changed.title = "different".into();
    assert_eq!(
        writer.share(&db, id, &changed, true).await.err(),
        Some("stale_preview")
    );
    let ack = writer.share(&db, id, &card, true).await.unwrap();
    assert_eq!(ack.status, "created");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("reader.sqlite");
    let second = Collection::new(store::open(&path).unwrap());
    reader.login(&second, false, browser).await.unwrap();
    assert!(reader.status(&second).await.unwrap().remembered);
    reader.enable(&second, true).await.unwrap();
    drop(reader);
    let reader = local();
    let restored = reader.status(&second).await.unwrap();
    assert!(restored.connected && restored.remembered);
    assert!(!restored.enabled && !restored.automatic);
    let page = reader.list(&second, None).await.unwrap();
    let Some(Listing::Full(entry)) = page
        .data
        .into_iter()
        .find(|item| matches!(item,Listing::Full(e) if Some(e.id)==ack.id))
    else {
        panic!("missing full card")
    };
    let entry = *entry;
    assert_eq!(entry.card, card);
    let retry = writer.share(&db, id, &card, true).await.unwrap();
    assert_eq!(retry.id, ack.id);
    assert_eq!(retry.status, ack.status);
    let saved = reader.import(&second, entry.clone()).await.unwrap();
    assert!(!saved.existing);
    drop(second);
    let mut conn = store::open(&path).unwrap();
    let mut job = store::job(&mut conn, saved.id).unwrap();
    assert_eq!(job.skills, card.skills);
    let fit = serde_json::to_value(store::fit::get(&mut conn, saved.id).unwrap()).unwrap();
    assert_eq!(fit["vacancy"]["salaryMin"], 5000);
    assert_eq!(fit["vacancy"]["months"], 24);
    assert_eq!(fit["vacancy"]["languages"][0]["level"], "b2");
    assert_eq!(fit["vacancy"]["remoteScope"]["kind"], "worldwide");
    job.title = "My private edit".into();
    store::save_job(&mut conn, job).unwrap();
    conn.execute("INSERT INTO application(vacancy_id,status,next_action) VALUES(?1,'planned','private note')",[saved.id]).unwrap();
    let second = Collection::new(conn);
    let again = reader.import(&second, entry).await.unwrap();
    assert!(again.existing);
    assert_eq!(again.id, saved.id);
    reader.enable(&second, true).await.unwrap();
    background::live(&writer, &db, &reader, &second).await;
    writer.disable().await.unwrap();
    assert_eq!(
        writer.share(&db, id, &card, true).await.err(),
        Some("consent_required")
    );
    writer.list(&db, None).await.unwrap();
    writer.logout().await.unwrap();
    reader.logout().await.unwrap();
    assert!(!local().status(&second).await.unwrap().connected);
    assert_eq!(writer.list(&db, None).await.err(), Some(UNAUTHORIZED));
    let mut conn = second.into_inner().unwrap();
    assert_eq!(
        store::job(&mut conn, saved.id).unwrap().title,
        "My private edit"
    );
    assert_eq!(
        conn.query_row("SELECT next_action FROM application", [], |r| r
            .get::<_, String>(0))
            .unwrap(),
        "private note"
    );
}

#[tokio::test]
async fn restored_backup_never_inherits_write_consent() {
    let (mut conn, id) = intake(URL);
    let card = snapshot(&mut conn, id).unwrap();
    let backup = store::backup::export(&mut conn).unwrap();
    let db = Collection::new(conn);
    let original = revision(&db).unwrap();
    let pilot = Pilot {
        base: None,
        pending_login: Default::default(),
        remembered: Default::default(),
        session: Mutex::new(Some(Installation::test(original.clone()))),
    };
    assert!(authorized(&mut *pilot.session.lock().await, &db));
    store::backup::restore(&mut db.lock().unwrap(), &backup).unwrap();
    assert_ne!(revision(&db).unwrap(), original);
    assert_eq!(snapshot(&mut db.lock().unwrap(), id).unwrap().url, URL);
    assert_eq!(
        pilot.share(&db, id, &card, true).await.err(),
        Some(UNAUTHORIZED)
    );
    assert!(pilot.session.lock().await.is_none());
}
