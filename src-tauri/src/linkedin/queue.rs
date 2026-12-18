//! One worker for all active LinkedIn sources. SQLite is the durable queue.
use super::{LoadError, apply_details, client, load, load_posting};
use crate::{
    browser_engine::Provider,
    diagnostics::background,
    linkedin_browser,
    linkedin_searches::{Runs, now},
    site_alerts::{self, Action},
    source_requests::RequestMode,
    store::linkedin_searches::{self as searches, Detail, LinkedinMode},
    with_db,
};
use reqwest::Url;
use rusqlite::Connection;
use std::time::Duration;
use tauri::{AppHandle, Manager};
use tokio::time::timeout;

const IDLE: Duration = Duration::from_secs(30);

// A partial result can be a normal batch boundary or a failed page request.
pub(crate) fn search_error(result: &super::SearchResult) -> Option<&str> {
    result
        .message
        .as_deref()
        .filter(|message| *message != super::CONTINUE)
}

fn detail_error(error: &LoadError) -> Option<&'static str> {
    match error {
        LoadError::Access => Some(super::ACCESS),
        LoadError::Captcha(_) => Some(super::CAPTCHA),
        LoadError::RateLimited(_) => {
            Some("LinkedIn ответил HTTP 429. / LinkedIn returned HTTP 429.")
        }
        LoadError::Network => Some(super::NETWORK),
        // Cancelled sources and removed postings need no intervention.
        LoadError::Cancelled | LoadError::Missing | LoadError::Gone => None,
    }
}

pub(crate) async fn run(app: AppHandle) {
    let runs = app.state::<Runs>();
    loop {
        // Leave the network available for manual loads and scheduled searches
        // while waiting between cards. Re-read eligibility after every wait.
        super::wait_for_background_start().await;
        let request = runs.request.lock().await;
        if !super::background_ready().await {
            continue;
        }
        let result = step(&app).await;
        drop(request);
        match result {
            Ok(true) => continue,
            Ok(false) => {}
            Err(error) => background(&app, "linkedin", "linkedin_description_queue", &error),
        }
        // Also recheck after a restart, resuming a source, or cooldown expiry,
        // independently of the configured search interval and AI provider.
        let _ = timeout(IDLE, runs.wake.notified()).await;
    }
}

// true means another item can be processed. No database lock crosses an await.
async fn step(app: &AppHandle) -> Result<bool, String> {
    if app.state::<Runs>().details_paused(now()) {
        return Ok(false);
    }
    let Some(mut detail) = with_db(app.state(), |conn| searches::take_detail(conn, now()))? else {
        return Ok(false);
    };
    if detail.linkedin_mode != LinkedinMode::Public && detail.draft.description.trim().is_empty() {
        let result = linkedin_browser::scheduled(app, &detail.draft.url, 1).await;
        if !result
            .as_ref()
            .is_err_and(|error| error == linkedin_browser::BUSY)
        {
            if let Some(reason) = match &result {
                Ok(result) => search_error(result),
                Err(reason) => Some(reason.as_str()),
            } {
                background(app, "linkedin", "linkedin_description_queue", reason);
            }
            return with_db(app.state(), |conn| {
                finish_account(conn, detail, result, now())
            });
        }
        // A visible manual session can hold the profile for hours. Leave its
        // posting untouched and pick a separate public job if one is due.
        if !super::background_ready().await {
            return Ok(false);
        }
        let Some(public) = with_db(app.state(), |conn| {
            searches::take_public_detail(conn, now())
        })?
        else {
            return Ok(false);
        };
        detail = public;
    }
    if !detail.draft.description.trim().is_empty() {
        return with_db(app.state(), |conn| {
            searches::finish_detail(conn, &detail, now())
        });
    }
    let url = Url::parse(&detail.draft.url).map_err(|e| e.to_string())?;
    let client = client()?;
    let streak = with_db(app.state(), |conn| searches::rate_limit_streak(conn))?;
    let current = detail.clone();
    let handle = app.clone();
    let active = move || {
        with_db(handle.state(), |conn| {
            searches::detail_active(conn, &current, now())
        })
        .inspect_err(|error| background(&handle, "storage", "linkedin_description_queue", error))
        .unwrap_or(false)
    };
    let response = load_posting(&url, false, &mut move |url| {
        load(
            client.clone(),
            url,
            streak,
            RequestMode::Scheduled,
            active.clone(),
        )
    })
    .await;
    if matches!(response, Err(LoadError::Access | LoadError::Captcha(_))) {
        app.state::<Runs>().pause_details(now());
    }
    let captcha = matches!(response, Err(LoadError::Captcha(_)));
    if let Err(error) = &response
        && let Some(reason) = detail_error(error)
    {
        background(app, "linkedin", "linkedin_description_queue", reason);
    }
    let saved = with_db(app.state(), |conn| finish(conn, detail, response, now()))?;
    if saved && captcha {
        site_alerts::captcha(app, Provider::Linkedin, Action::Description);
    }
    Ok(saved && !captcha)
}

fn finish_account(
    db: &mut Connection,
    detail: Detail,
    result: Result<super::SearchResult, String>,
    checked: i64,
) -> crate::store::Result<bool> {
    let (reason, retry) = match &result {
        Ok(r) => (r.message.as_deref(), r.retry_at),
        Err(e) => (Some(e.as_str()), None),
    };
    match reason {
        Some(linkedin_browser::LOGIN) => {
            let paused =
                searches::pause_detail_for_login(db, &detail, checked, linkedin_browser::LOGIN)?;
            if let Some(until) = retry {
                searches::block_until(db, until)?;
            }
            return Ok(paused);
        }
        Some(super::CAPTCHA) => return searches::pause_for_captcha(db, &detail, checked, retry),
        _ => {}
    }
    let response = match result {
        Ok(r) => match r.retry_at {
            Some(until) => Err(LoadError::RateLimited(until)),
            None => Ok(r.rows.into_iter().next()),
        },
        Err(_) => Err(LoadError::Network),
    };
    finish(db, detail, response, checked)
}

fn finish(
    db: &mut Connection,
    mut detail: Detail,
    response: Result<Option<super::Listing>, LoadError>,
    checked: i64,
) -> crate::store::Result<bool> {
    match response {
        Ok(Some(posting)) => {
            searches::reset_rate_limit_streak(db)?;
            apply_details(&mut detail.draft, posting);
        }
        Err(LoadError::RateLimited(until)) => {
            // Keep the global deadline even if this source was removed.
            // Other URLs already waiting get their turn before this one retries.
            searches::defer_rate_limited_detail(db, &detail, until)?;
            return Ok(false);
        }
        Err(LoadError::Captcha(until)) => {
            return searches::pause_for_captcha(db, &detail, checked, until);
        }
        Err(LoadError::Cancelled) => return Ok(false),
        Ok(None)
        | Err(LoadError::Missing | LoadError::Gone | LoadError::Access | LoadError::Network) => {}
    }
    searches::finish_detail(db, &detail, checked)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        linkedin::{canonical_posting, job_id, retry_at, wait_for_request},
        store,
    };
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
        path::Path,
    };
    use tokio::time::Instant;

    #[test]
    fn diagnostics_ignore_normal_pagination_and_interrupted_detail_work() {
        let mut result = super::super::SearchResult {
            rows: Vec::new(),
            observed: Vec::new(),
            message: Some(super::super::CONTINUE.into()),
            complete: false,
            retry_at: None,
        };
        assert_eq!(search_error(&result), None);
        result.message = Some(super::super::PARTIAL.into());
        assert_eq!(search_error(&result), Some(super::super::PARTIAL));
        for ignored in [LoadError::Cancelled, LoadError::Gone, LoadError::Missing] {
            assert_eq!(detail_error(&ignored), None);
        }
        assert_eq!(
            detail_error(&LoadError::Captcha(None)),
            Some(super::super::CAPTCHA)
        );
        assert!(
            detail_error(&LoadError::RateLimited(123))
                .unwrap()
                .contains("HTTP 429")
        );
        assert_eq!(
            detail_error(&LoadError::Network),
            Some(super::super::NETWORK)
        );
    }

    fn seed(db: &mut Connection, count: usize) -> i64 {
        searches::save(db, None, "Rust", 30, 20, true, 0).unwrap();
        let id = searches::due(db, 1800).unwrap()[0];
        let claim = searches::claim(db, id, 1800, false).unwrap().unwrap();
        let rows: Vec<_> = (1..=count)
            .rev()
            .map(|n| super::super::Listing {
                title: format!("Engineer {n}"),
                url: canonical_posting(&n.to_string()),
                description: String::new(),
                company: "Example".into(),
                published_at: None,
                application_url: None,
                skills: vec![],
                metadata: None,
            })
            .collect();
        searches::finish(db, &claim, 1800, &rows, true, None).unwrap();
        id
    }

    #[test]
    fn account_denial_preserves_the_pending_description_and_deadline() {
        for captcha in [true, false] {
            let mut db = store::open(Path::new(":memory:")).unwrap();
            let id = seed(&mut db, 1);
            db.execute(
                "UPDATE linkedin_search SET linkedin_mode='account' WHERE id=?1",
                [id],
            )
            .unwrap();
            let detail = searches::take_detail(&db, 1800).unwrap().unwrap();
            let result = if captcha {
                Ok(super::super::SearchResult {
                    rows: vec![],
                    observed: vec![],
                    message: Some(super::super::CAPTCHA.into()),
                    complete: false,
                    retry_at: Some(2400),
                })
            } else {
                Err(linkedin_browser::LOGIN.into())
            };
            assert!(finish_account(&mut db, detail, result, 1800).unwrap());
            assert_eq!(
                searches::blocked_until(&db).unwrap(),
                if captcha { 2400 } else { 0 }
            );
            assert!(searches::next_detail(&db, 2600).unwrap().is_none());
            assert_eq!(searches::pending_descriptions(&db, id, 5).unwrap().len(), 1);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn twenty_descriptions_continue_after_429_on_guest_fallback() {
        let mut db = store::open(Path::new(":memory:")).unwrap();
        let id = seed(&mut db, 20);
        let mut calls = Vec::new();
        let start = Instant::now();
        let clock = || 1800 + start.elapsed().as_secs() as i64;
        let mut next = None;
        let mut interrupted = false;
        while let Some(detail) = searches::next_detail(&db, clock()).unwrap() {
            RequestMode::Scheduled.wait(next).await;
            let url = Url::parse(&detail.draft.url).unwrap();
            let response = load_posting(&url, false, &mut async |address: Url| {
                wait_for_request(&mut next, RequestMode::Scheduled, || true).await?;
                calls.push((address.path().to_string(), clock()));
                if !interrupted {
                    if job_id(&address) == Some("7") {
                        return Err(LoadError::Missing);
                    }
                    if address.path().ends_with("/jobPosting/7") {
                        interrupted = true;
                        return Err(LoadError::RateLimited(retry_at(Some("180"), clock(), 0)));
                    }
                }
                Ok(b"<div id='job-details'>Write Rust.</div>".to_vec())
            })
            .await;
            if !finish(&mut db, detail, response, clock()).unwrap() {
                assert_eq!(calls.len(), 8);
                assert_eq!(searches::blocked_until(&db).unwrap(), clock() + 180);
                assert_eq!(
                    searches::inbox(&db, id)
                        .unwrap()
                        .iter()
                        .filter(|row| !row.description.is_empty())
                        .count(),
                    6
                );
                tokio::time::sleep(Duration::from_secs(179)).await;
                assert!(searches::next_detail(&db, clock()).unwrap().is_none());
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        }
        assert!(interrupted);
        assert_eq!(calls.len(), 22);
        for (call, id) in calls[8..].iter().zip((8..=20).chain([7])) {
            assert_eq!(call.0, format!("/jobs/view/{id}"));
        }
        assert!((181..=184).contains(&(calls[8].1 - calls[7].1)));
        assert!(calls.windows(2).all(|pair| pair[1].1 - pair[0].1 >= 60));
        let jobs = searches::inbox(&db, id).unwrap();
        assert_eq!(jobs.len(), 20);
        assert!(jobs.iter().all(|job| job.description == "Write Rust."));
        assert!(searches::due(&db, clock()).unwrap().is_empty());
    }

    #[tokio::test]
    async fn http_429_stops_the_request_and_blocks_other_sources_even_after_removal() {
        let mut db = store::open(Path::new(":memory:")).unwrap();
        let id = seed(&mut db, 1);
        let detail = searches::next_detail(&db, now()).unwrap().unwrap();
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let local = Url::parse(&format!(
            "http://{}/jobs/view/1",
            listener.local_addr().unwrap()
        ))
        .unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut headers = BufReader::new(&stream).lines();
            assert!(
                headers
                    .next()
                    .unwrap()
                    .unwrap()
                    .starts_with("GET /jobs/view/1 ")
            );
            for line in headers {
                if line.unwrap().is_empty() {
                    break;
                }
            }
            stream.write_all(b"HTTP/1.1 429 Too Many Requests\r\nRetry-After: 240\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
        });
        let before = now();
        let job = Url::parse(&detail.draft.url).unwrap();
        let result = load_posting(&job, false, &mut async |url: Url| {
            assert_eq!(url, job, "no fallback after a rate limit");
            load(
                client().unwrap(),
                local.clone(),
                0,
                RequestMode::Scheduled,
                || true,
            )
            .await
        })
        .await;
        server.join().unwrap();
        assert!(!crate::linkedin::background_ready().await);
        searches::remove(&db, id).unwrap();
        let other = seed(&mut db, 1);
        assert!(!finish(&mut db, detail, result, now()).unwrap());
        let until = searches::blocked_until(&db).unwrap();
        assert!((before + 240..=now() + 240).contains(&until));
        assert!(searches::next_detail(&db, until - 1).unwrap().is_none());
        assert!(
            searches::claim(&db, other, until - 1, false)
                .unwrap()
                .is_none()
        );
        assert_eq!(
            searches::next_detail(&db, until)
                .unwrap()
                .unwrap()
                .search_id,
            other
        );
    }

    #[test]
    fn captcha_keeps_the_interrupted_description_for_manual_resume() {
        use crate::store::scheduled_sources::{self as sources, Mode, Provider};
        let mut db = store::open(Path::new(":memory:")).unwrap();
        let id = seed(&mut db, 2);
        let detail = searches::take_detail(&db, 1800).unwrap().unwrap();
        let url = detail.draft.url.clone();
        assert!(finish(&mut db, detail.clone(), Err(LoadError::Captcha(None)), 1801).unwrap());
        let source = sources::get(&db, Provider::Linkedin, id).unwrap();
        assert_eq!(source.mode, Mode::Paused);
        assert_eq!(source.last_error.as_deref(), Some(crate::linkedin::CAPTCHA));
        assert!(searches::next_detail(&db, 10000).unwrap().is_none());
        assert_eq!(searches::inbox(&db, id).unwrap().len(), 2);
        sources::set_mode(&db, Provider::Linkedin, id, Mode::Active, 1802).unwrap();
        assert!(!finish(&mut db, detail, Err(LoadError::Captcha(None)), 1802).unwrap());
        assert_eq!(
            searches::take_detail(&db, 1802).unwrap().unwrap().draft.url,
            url
        );
    }

    #[test]
    fn captcha_on_429_pauses_the_source_and_records_the_provider_deadline() {
        use crate::store::scheduled_sources::{self as sources, Mode, Provider};
        let mut db = store::open(Path::new(":memory:")).unwrap();
        let id = seed(&mut db, 1);
        let detail = searches::take_detail(&db, 1800).unwrap().unwrap();
        assert!(
            finish(
                &mut db,
                detail.clone(),
                Err(LoadError::Captcha(Some(2040))),
                1801
            )
            .unwrap()
        );
        let source = sources::get(&db, Provider::Linkedin, id).unwrap();
        assert_eq!(source.mode, Mode::Paused);
        assert_eq!(source.last_error.as_deref(), Some(crate::linkedin::CAPTCHA));
        assert_eq!(searches::blocked_until(&db).unwrap(), 2040);
        searches::remove(&db, id).unwrap();
        assert!(!finish(&mut db, detail, Err(LoadError::Captcha(Some(2400))), 2100).unwrap());
        assert_eq!(searches::blocked_until(&db).unwrap(), 2400);
    }

    #[test]
    fn every_429_extends_the_pause_until_a_description_succeeds() {
        let mut db = store::open(Path::new(":memory:")).unwrap();
        seed(&mut db, 2);
        let mut at = 1800;
        for (id, delay) in ["1", "2"]
            .into_iter()
            .cycle()
            .zip([120, 300, 600, 1200, 1800, 1800])
        {
            let detail = searches::take_detail(&db, at).unwrap().unwrap();
            assert_eq!(detail.draft.url, canonical_posting(id));
            let until = retry_at(None, at, searches::rate_limit_streak(&db).unwrap());
            assert_eq!(until - at, delay);
            assert!(!finish(&mut db, detail, Err(LoadError::RateLimited(until)), at).unwrap());
            assert!(searches::take_detail(&db, until - 1).unwrap().is_none());
            at = until;
        }
        let detail = searches::take_detail(&db, at).unwrap().unwrap();
        let mut posting = detail.draft.clone();
        posting.description = "Saved from LinkedIn".into();
        assert!(finish(&mut db, detail, Ok(Some(posting)), at).unwrap());
        let next = searches::take_detail(&db, at).unwrap().unwrap();
        assert_eq!(next.draft.url, canonical_posting("2"));
        assert_eq!(
            retry_at(None, at, searches::rate_limit_streak(&db).unwrap()),
            at + 120
        );
    }

    #[test]
    fn expired_limits_give_one_turn_to_pending_details_before_search() {
        let mut db = store::open(Path::new(":memory:")).unwrap();
        let id = seed(&mut db, 2);
        for until in [3600, 5400] {
            searches::block_until(&db, until).unwrap();
            assert!(searches::take_detail(&db, until - 1).unwrap().is_none());
            assert!(searches::resume_details_first(&db, until).unwrap());
            let detail = searches::take_detail(&db, until).unwrap().unwrap();
            assert!(!searches::resume_details_first(&db, until).unwrap());
            assert!(searches::claim(&db, id, until, false).unwrap().is_some());
            assert!(finish(&mut db, detail, Ok(None), until).unwrap());
        }
    }

    #[test]
    fn access_denial_pauses_details_separately_from_rate_limits() {
        let runs = Runs::default();
        let mut db = store::open(Path::new(":memory:")).unwrap();
        let id = seed(&mut db, 2);
        runs.pause_details(3600);
        assert!(runs.details_paused(3899));
        assert!(!runs.details_paused(3900));
        assert!(searches::claim(&db, id, 3600, false).unwrap().is_some());
    }

    #[tokio::test(start_paused = true)]
    async fn cancellation_during_spacing_does_not_consume_a_slot() {
        let due = Instant::now() + Duration::from_secs(60);
        let mut next = Some(due);
        let active = || Instant::now() < due;
        assert_eq!(
            wait_for_request(&mut next, RequestMode::Scheduled, active).await,
            Err(LoadError::Cancelled)
        );
        assert_eq!(next, Some(due));
    }
}
