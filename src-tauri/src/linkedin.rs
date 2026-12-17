//! Search of public LinkedIn Jobs pages.
use crate::{
    boards::{Listing, plain, response_bytes},
    linkedin_searches, site_alerts,
    source_requests::RequestMode,
    store::intake::Metadata,
};
use dom_query::Document;
use reqwest::{
    Client, Url,
    header::{LOCATION, RETRY_AFTER},
    redirect, retry,
};
use serde::Serialize;
use std::{
    collections::HashSet,
    time::{Duration, UNIX_EPOCH},
};
use tokio::{sync::Mutex, time::Instant};

const SEARCH: &str = "https://www.linkedin.com/jobs/search/";
const MORE: &str = "/jobs-guest/jobs/api/seeMoreJobPostings/search";
const GUEST_POSTING: &str = "/jobs-guest/jobs/api/jobPosting/";
const MAX_PAGES: usize = 12;
const MAX_REDIRECTS: usize = 3;
pub(crate) mod queue;
const REQUEST_SPACING: Duration = Duration::from_secs(60);
const COOLDOWN_MINUTES: [i64; 5] = [2, 5, 10, 20, 30];
static NEXT_REQUEST: Mutex<Option<Instant>> = Mutex::const_new(None);
const INPUT: &str = "Введите ключевые слова или ссылку на поиск LinkedIn Jobs с параметром keywords. / Enter keywords or a LinkedIn Jobs search URL containing keywords.";
const FILTER: &str = "Фильтр ссылки не поддерживается. Упростите поиск LinkedIn или введите ключевые слова. / Unsupported search filter. Simplify the LinkedIn search or enter keywords.";
pub(crate) const ACCESS: &str = "LinkedIn ограничил доступ к публичному поиску. Откройте поиск на LinkedIn или повторите позже. / LinkedIn restricted access to public search. Open the search on LinkedIn or try again later.";
pub(crate) const CAPTCHA: &str = "LinkedIn запросил CAPTCHA. Загрузка остановлена. Пройдите проверку на LinkedIn вручную. / LinkedIn requested a CAPTCHA. Loading stopped. Complete the check manually on LinkedIn.";
const NETWORK: &str = "Не удалось загрузить публичный поиск LinkedIn. Проверьте сеть и повторите позже. / Could not load public LinkedIn search. Check your connection and try again later.";
const FORMAT: &str = "Не удалось прочитать публичную выдачу LinkedIn. Откройте поиск на LinkedIn. / Could not read the public LinkedIn results. Open the search on LinkedIn.";
const PARTIAL: &str = "Показаны полученные вакансии. Не удалось загрузить остальные результаты LinkedIn. / Showing the vacancies received so far. The remaining LinkedIn results could not be loaded.";
const CONTINUE: &str = "Найдено больше вакансий, чем задано на одну проверку. Поиск продолжится при следующей проверке. / There are more vacancies than the per-check limit. The search will continue on the next check.";
const POSTING_UNAVAILABLE: &str = "Полное описание вакансии недоступно в публичной версии LinkedIn. Откройте вакансию, разверните описание и вставьте текст в CareerAssist. / The full description is unavailable on public LinkedIn. Open the posting, expand the description, and paste the text into CareerAssist.";

pub(crate) fn linkedin_url(url: &Url) -> bool {
    url.domain().is_some_and(|name| {
        matches!(name, "linkedin.com" | "www.linkedin.com")
            || name.strip_suffix(".linkedin.com").is_some_and(|country| {
                country.len() == 2 && country.bytes().all(|c| c.is_ascii_lowercase())
            })
    }) && url.scheme() == "https"
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
}

pub(crate) fn search_url(input: &str, limit: u32) -> Result<Url, &'static str> {
    if !(1..=100).contains(&limit) {
        return Err("Выберите от 1 до 100 вакансий. / Select 1 to 100 vacancies.");
    }
    let input = input.trim();
    if input.is_empty() || input.len() > 4096 || input.chars().any(char::is_control) {
        return Err(INPUT);
    }
    let mut search = Url::parse(SEARCH).expect("valid LinkedIn search URL");
    if !input.contains("://") {
        if input.len() > 256 || input.to_ascii_lowercase().contains("linkedin.com/") {
            return Err(INPUT);
        }
        search.query_pairs_mut().append_pair("keywords", input);
        return Ok(search);
    }
    let url = Url::parse(input).map_err(|_| INPUT)?;
    if !linkedin_url(&url)
        || !matches!(
            url.path().trim_end_matches('/'),
            "/jobs/search" | "/jobs/search-results"
        )
    {
        return Err(INPUT);
    }
    let mut params = HashSet::new();
    for (key, value) in url.query_pairs() {
        let value = value.trim();
        match key.as_ref() {
            "currentJobId"
            | "origin"
            | "trackingId"
            | "trk"
            | "position"
            | "refId"
            | "start"
            | "pageNum"
            | "originToLandingJobPostings"
            | "refresh"
            | "searchId"
            | "tracking"
            | "trkInfo"
            | "lipi" => continue,
            "keywords" | "location" | "geoId" | "distance" | "f_C" | "f_WT" | "f_E" | "f_JT"
            | "f_TPR" | "f_AL" | "f_EA" | "f_I" | "f_F" | "f_PP" | "f_CR" | "f_SB2" | "sortBy" => {}
            _ => return Err(FILTER),
        }
        if value.is_empty() {
            continue;
        }
        if value.len() > 256 || value.chars().any(char::is_control) || !params.insert(key.clone()) {
            return Err(FILTER);
        }
        search.query_pairs_mut().append_pair(&key, value);
    }
    if !params.contains("keywords") {
        return Err(INPUT);
    }
    Ok(search)
}

pub(crate) fn job_id(url: &Url) -> Option<&str> {
    let slug = url
        .path()
        .trim_end_matches('/')
        .strip_prefix("/jobs/view/")?;
    let id = slug.rsplit('-').next()?;
    (linkedin_url(url)
        && !slug.contains('/')
        && !id.is_empty()
        && id.len() <= 20
        && id.bytes().all(|b| b.is_ascii_digit()))
    .then_some(id)
}

pub(crate) fn import_url(input: &str, limit: u32) -> Result<Url, &'static str> {
    let input = input.trim();
    if (1..=100).contains(&limit)
        && input.len() <= 4096
        && !input.chars().any(char::is_control)
        && let Ok(mut url) = Url::parse(input)
        && job_id(&url).is_some()
    {
        url.set_query(None);
        url.set_fragment(None);
        return Ok(url);
    }
    search_url(input, limit)
}

fn public_path(url: &Url) -> bool {
    let path = url.path().trim_end_matches('/');
    linkedin_url(url)
        && (matches!(path, "/jobs/search" | "/jobs/search-results")
            || path
                .strip_prefix("/jobs/")
                .is_some_and(|slug| slug.ends_with("-jobs") && !slug.contains('/'))
            || job_id(url).is_some())
}

fn client() -> Result<Client, String> {
    Client::builder()
        .no_proxy()
        .redirect(redirect::Policy::none())
        .retry(retry::never())
        .user_agent(concat!("CareerAssist/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(8))
        .build()
        .map_err(|_| NETWORK.into())
}

#[derive(Debug, PartialEq, Eq)]
enum LoadError {
    Cancelled,
    Access,
    Captcha(Option<i64>),
    RateLimited(i64),
    Missing,
    Gone,
    Network,
}

// Wait outside the shared request lock so a manual load can go first.
pub(crate) async fn wait_for_background_start() {
    let earliest = *NEXT_REQUEST.lock().await;
    RequestMode::Scheduled.wait(earliest).await;
}

// Check under Runs::request, after the initial wait. Another operation may
// have started a new interval while this task was waiting for a download slot.
pub(crate) async fn background_ready() -> bool {
    NEXT_REQUEST
        .lock()
        .await
        .is_none_or(|due| due <= Instant::now())
}

// Manual runs of a saved source can begin before a scheduled slot is due.
// Wait before claiming the source, without holding the browser profile lock.
pub(crate) async fn wait_for_manual_start() {
    let earliest = *NEXT_REQUEST.lock().await;
    RequestMode::Manual.wait(earliest).await;
}

// Headless scans and their description queue share the same start clock
// as public loads. The scheduler waits outside the browser profile lock.
pub(crate) async fn note_browser_start() {
    *NEXT_REQUEST.lock().await = Some(Instant::now() + REQUEST_SPACING);
}

async fn wait_for_request(
    next: &mut Option<Instant>,
    mode: RequestMode,
    active: impl Fn() -> bool,
) -> Result<(), LoadError> {
    // The first scheduled request was paced before taking the lock. Recheck
    // for intervening loads, redirects, guest fallbacks and later pages.
    if next.is_some_and(|due| due > Instant::now()) {
        mode.wait(*next).await;
    }
    // Recheck after waiting, including redirects and the guest fallback.
    if !active() {
        return Err(LoadError::Cancelled);
    }
    *next = Some(Instant::now() + REQUEST_SPACING);
    Ok(())
}

fn redirect_target(
    url: &Url,
    location: &str,
    original_job: Option<&str>,
) -> Result<Url, LoadError> {
    let target = url.join(location).map_err(|_| LoadError::Access)?;
    if linkedin_url(&target) && target.path().split('/').any(|part| part == "captcha") {
        return Err(LoadError::Captcha(None));
    }
    (public_path(&target) && original_job.is_none_or(|id| job_id(&target) == Some(id)))
        .then_some(target)
        .ok_or(LoadError::Access)
}

async fn load(
    client: Client,
    mut url: Url,
    streak: usize,
    mode: RequestMode,
    active: impl Fn() -> bool,
) -> Result<Vec<u8>, LoadError> {
    let original_job = job_id(&url)
        .or_else(|| url.path().strip_prefix(GUEST_POSTING))
        .map(str::to_owned);
    let mut next = NEXT_REQUEST.lock().await;
    let mut remaining_redirects = MAX_REDIRECTS;
    let response = loop {
        wait_for_request(&mut next, mode, &active).await?;
        let response = client
            .get(url.clone())
            .send()
            .await
            .map_err(|_| LoadError::Network)?;
        if !matches!(response.status().as_u16(), 301 | 302 | 303 | 307 | 308) {
            break response;
        }
        if remaining_redirects == 0 {
            return Err(LoadError::Access);
        }
        remaining_redirects -= 1;
        let location = response
            .headers()
            .get(LOCATION)
            .and_then(|location| location.to_str().ok())
            .ok_or(LoadError::Access)?;
        url = redirect_target(&url, location, original_job.as_deref())?;
    };
    match response.status().as_u16() {
        200..=299 => response_bytes(response)
            .await
            .map_err(|_| LoadError::Network),
        status @ (403 | 429 | 999) => {
            let until = (status == 429).then(|| {
                retry_at(
                    response
                        .headers()
                        .get(RETRY_AFTER)
                        .and_then(|value| value.to_str().ok()),
                    linkedin_searches::now(),
                    streak,
                )
            });
            let bytes = response_bytes(response).await.unwrap_or_default();
            Err(blocked_error(&bytes, until))
        }
        300..=399 | 401 => Err(LoadError::Access),
        404 => Err(LoadError::Missing),
        410 => Err(LoadError::Gone),
        _ => Err(LoadError::Network),
    }
}

fn blocked_error(bytes: &[u8], until: Option<i64>) -> LoadError {
    if let Ok(html) = std::str::from_utf8(bytes)
        && site_alerts::has_captcha(&Document::from(html))
    {
        return LoadError::Captcha(until);
    }
    until.map_or(LoadError::Access, LoadError::RateLimited)
}

pub(crate) fn retry_at(header: Option<&str>, now: i64, streak: usize) -> i64 {
    let end = header.and_then(|value| {
        let value = value.trim();
        if value.bytes().all(|byte| byte.is_ascii_digit()) && !value.is_empty() {
            let seconds = value.parse::<i64>().ok()?;
            return now
                .checked_add(seconds)
                .filter(|&time| time <= 253_402_300_799);
        }
        let date = httpdate::parse_http_date(value).ok()?;
        i64::try_from(date.duration_since(UNIX_EPOCH).ok()?.as_secs()).ok()
    });
    end.unwrap_or_else(|| {
        let minutes = COOLDOWN_MINUTES[streak.min(COOLDOWN_MINUTES.len() - 1)];
        now.saturating_add(minutes * 60)
    })
    .max(now.saturating_add(60))
}

struct SearchPage {
    cards: Vec<Listing>,
    count: usize,
    has_more: bool,
}

#[derive(Debug, Serialize)]
pub(crate) struct SearchResult {
    pub(crate) rows: Vec<Listing>,
    #[serde(skip)]
    pub(crate) observed: Vec<Listing>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) message: Option<String>,
    #[serde(skip)]
    pub(crate) complete: bool,
    #[serde(skip)]
    pub(crate) retry_at: Option<i64>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum SearchError {
    Failure(&'static str),
    Captcha(Option<i64>),
    RateLimited(i64),
    Storage(String),
}

impl From<&'static str> for SearchError {
    fn from(message: &'static str) -> Self {
        Self::Failure(message)
    }
}

mod results;
use results::search_page;

fn access_wall(doc: &Document) -> bool {
    // The normal guest page also contains a sign-in modal.
    doc.select("meta[name='pageKey']").attr("content").is_some_and(|key| {
        ["authwall", "checkpoint", "challenge", "login"].iter().any(|marker| key.contains(marker))
    }) || doc.select("body.authwall, #challenge-form, form[action*='/checkpoint/challenge/'], #login-form").length() > 0
}

pub(crate) fn canonical_posting(id: &str) -> String {
    format!("https://www.linkedin.com/jobs/view/{id}")
}

pub(crate) fn is_canonical_posting(input: &str) -> bool {
    let Ok(url) = Url::parse(input) else {
        return false;
    };
    job_id(&url).is_some_and(|id| canonical_posting(id) == input)
}

mod posting;
use posting::{apply_details, load_posting, metadata, structured_postings};

#[cfg(test)]
async fn collect(
    search: Url,
    limit: usize,
    checkpoint: &HashSet<String>,
    staged: &HashSet<String>,
    mut fetch: impl AsyncFnMut(Url) -> Result<Vec<u8>, LoadError>,
) -> Result<SearchResult, SearchError> {
    collect_pages(
        search,
        limit,
        checkpoint,
        staged,
        0,
        || Ok(()),
        async |url, _| fetch(url).await,
    )
    .await
}

async fn collect_pages(
    search: Url,
    limit: usize,
    checkpoint: &HashSet<String>,
    staged: &HashSet<String>,
    mut streak: usize,
    mut reset_streak: impl FnMut() -> Result<(), String>,
    mut fetch: impl AsyncFnMut(Url, usize) -> Result<Vec<u8>, LoadError>,
) -> Result<SearchResult, SearchError> {
    let mut items = Vec::new();
    let mut observed = Vec::new();
    let mut seen = HashSet::new();
    let mut offset = 0;
    let mut duplicate_pages = 0;
    let mut message = None;
    let mut complete = true;
    let mut more_next = false;
    let mut cooldown = None;
    for page in 0..MAX_PAGES {
        let mut url = search.clone();
        if page != 0 {
            url.set_path(MORE);
            url.query_pairs_mut()
                .append_pair("start", &offset.to_string());
        }
        let results = match fetch(url.clone(), streak).await {
            Ok(bytes) => search_page(&url, &bytes, page == 0),
            Err(LoadError::Missing | LoadError::Gone) if page != 0 => break,
            Err(LoadError::RateLimited(until)) if items.is_empty() => {
                return Err(SearchError::RateLimited(until));
            }
            Err(LoadError::RateLimited(until)) => {
                cooldown = Some(until);
                Err(ACCESS)
            }
            Err(LoadError::Access) => Err(ACCESS),
            Err(LoadError::Captcha(until)) => {
                cooldown = until;
                Err(CAPTCHA)
            }
            Err(_) => Err(NETWORK),
        };
        let results = match results {
            Ok(results) => results,
            Err(CAPTCHA) if items.is_empty() => return Err(SearchError::Captcha(cooldown)),
            Err(message) if items.is_empty() => return Err(message.into()),
            Err(error) => {
                message = Some(
                    if error == CAPTCHA || (error == ACCESS && cooldown.is_none()) {
                        error
                    } else {
                        PARTIAL
                    }
                    .to_owned(),
                );
                complete = false;
                break;
            }
        };
        // A parsed page breaks the streak even if every vacancy is already staged.
        if streak != 0 {
            reset_streak().map_err(SearchError::Storage)?;
            streak = 0;
        }
        let previous_count = seen.len();
        let at_checkpoint = results
            .cards
            .iter()
            .any(|card| checkpoint.contains(&card.url));
        let mut overflow = false;
        for card in results.cards {
            let url = &card.url;
            if !seen.insert(url.clone()) {
                continue;
            }
            if checkpoint.contains(url) || staged.contains(url) {
                if card.published_at.is_some() {
                    observed.push(card);
                }
                continue;
            }
            if items.len() == limit {
                overflow = true;
                break;
            }
            items.push(card);
        }
        if items.len() == limit {
            // A first check establishes the baseline. Later checks keep the old
            // checkpoint until they have crossed the full gap since the last run.
            more_next = !checkpoint.is_empty() && (overflow || !at_checkpoint && results.has_more);
            complete = !more_next;
            break;
        }
        if at_checkpoint || !results.has_more {
            break;
        }
        duplicate_pages = if seen.len() == previous_count {
            duplicate_pages + 1
        } else {
            0
        };
        if duplicate_pages == 2 || page + 1 == MAX_PAGES {
            message = Some(PARTIAL.to_owned());
            complete = false;
            break;
        }
        offset += results.count;
    }
    if more_next && message.is_none() {
        message = Some(CONTINUE.to_owned());
    }
    Ok(SearchResult {
        rows: items,
        observed,
        message,
        complete,
        retry_at: cooldown,
    })
}

pub(crate) async fn search(
    url: Url,
    limit: u32,
    checkpoint: &HashSet<String>,
    staged: &HashSet<String>,
    streak: usize,
    mode: RequestMode,
    mut reset_streak: impl FnMut() -> Result<(), String>,
) -> Result<SearchResult, SearchError> {
    let client = client().map_err(|_| SearchError::Failure(NETWORK))?;
    if job_id(&url).is_some() {
        let mut fetch = move |url| load(client.clone(), url, streak, mode, || true);
        let result = single_posting(url, &mut fetch).await?;
        if streak != 0 {
            reset_streak().map_err(SearchError::Storage)?;
        }
        return Ok(result);
    }
    collect_pages(
        url,
        limit as usize,
        checkpoint,
        staged,
        streak,
        reset_streak,
        move |url, count| load(client.clone(), url, count, mode, || true),
    )
    .await
}

async fn single_posting(
    url: Url,
    fetch: &mut impl AsyncFnMut(Url) -> Result<Vec<u8>, LoadError>,
) -> Result<SearchResult, SearchError> {
    match load_posting(&url, true, fetch).await {
        Ok(Some(posting)) => Ok(SearchResult {
            rows: vec![posting],
            observed: Vec::new(),
            message: None,
            complete: true,
            retry_at: None,
        }),
        Err(LoadError::RateLimited(until)) => Err(SearchError::RateLimited(until)),
        Err(LoadError::Network) => Err(NETWORK.into()),
        Err(LoadError::Access) => Err(ACCESS.into()),
        Err(LoadError::Captcha(until)) => Err(SearchError::Captcha(until)),
        _ => Err(POSTING_UNAVAILABLE.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(id: u32, title: &str) -> String {
        format!(
            r#"<li><div class="job-search-card">
          <a class="base-card__full-link" href="/jobs/view/{id}?trackingId=example">Job</a>
          <h3 class="base-search-card__title">{title}</h3>
          <h4 class="base-search-card__subtitle"><a>Example Company</a></h4>
        </div></li>"#
        )
    }

    #[test]
    fn keeps_search_filters_and_discards_tracking_and_page_selection() {
        let url = search_url("https://de.linkedin.com/jobs/search/?keywords=Rust+developer&geoId=123&f_WT=2&f_JT=F,C&start=25&trk=private", 10).unwrap();
        assert_eq!(url.host_str(), Some("www.linkedin.com"));
        assert_eq!(
            url.query(),
            Some("keywords=Rust+developer&geoId=123&f_WT=2&f_JT=F%2CC")
        );
        assert_eq!(
            search_url("C++", 1).unwrap().query(),
            Some("keywords=C%2B%2B")
        );
        for input in [
            "",
            "https://www.linkedin.com.example.org/jobs/search/?keywords=rust",
            "https://www.linkedin.com/jobs/view/123",
            "https://user:pass@linkedin.com/jobs/search/?keywords=rust",
            "https://linkedin.com/jobs/search/?location=Paris",
            "https://linkedin.com/jobs/search/?keywords=rust&keywords=go",
            "https://linkedin.com/jobs/search/?keywords=rust&customFilter=yes",
        ] {
            assert!(search_url(input, 10).is_err(), "{input}");
        }
        assert!(search_url("Rust", 101).is_err());
        assert!(!public_path(
            &Url::parse("https://www.linkedin.com/authwall").unwrap()
        ));
    }

    #[test]
    fn redirects_are_limited_to_public_linkedin_pages_and_the_original_job() {
        let url = Url::parse("https://www.linkedin.com/jobs/view/123").unwrap();
        assert_eq!(
            redirect_target(
                &url,
                "https://de.linkedin.com/jobs/view/engineer-123",
                Some("123")
            )
            .unwrap()
            .path(),
            "/jobs/view/engineer-123"
        );
        for location in [
            "/jobs/view/456",
            "/authwall",
            "https://example.org/jobs/view/123",
        ] {
            assert_eq!(
                redirect_target(&url, location, Some("123")),
                Err(LoadError::Access)
            );
        }
        assert_eq!(
            redirect_target(&url, "/captcha?token=x", Some("123")),
            Err(LoadError::Captcha(None))
        );
    }

    #[tokio::test(start_paused = true)]
    async fn manual_load_during_the_initial_pause_moves_the_background_deadline() {
        let mut next = None;
        let start = Instant::now();
        let mut pending = Box::pin(RequestMode::Scheduled.wait(next));
        assert!(futures_util::poll!(&mut pending).is_pending());
        wait_for_request(&mut next, RequestMode::Manual, || true)
            .await
            .unwrap();
        assert_eq!(start.elapsed(), Duration::ZERO);
        pending.await;
        assert!((Duration::from_secs(1)..Duration::from_millis(3002)).contains(&start.elapsed()));
        wait_for_request(&mut next, RequestMode::Scheduled, || true)
            .await
            .unwrap();
        assert!(
            (Duration::from_secs(60)..Duration::from_millis(63_002)).contains(&start.elapsed())
        );
        let manual = Instant::now();
        wait_for_request(&mut next, RequestMode::Manual, || true)
            .await
            .unwrap();
        assert!(
            (Duration::from_secs(60)..Duration::from_millis(60_002)).contains(&manual.elapsed())
        );
    }

    #[tokio::test(start_paused = true)]
    async fn cancelled_wait_preserves_the_next_request_time() {
        let mut next = None;
        wait_for_request(&mut next, RequestMode::Manual, || true)
            .await
            .unwrap();
        let expected = next;
        assert!(
            tokio::time::timeout(
                Duration::from_secs(1),
                wait_for_request(&mut next, RequestMode::Manual, || true)
            )
            .await
            .is_err()
        );
        assert_eq!(next, expected);
    }

    #[tokio::test]
    async fn captcha_stops_search_and_posting_before_further_requests() {
        let wall = b"<form id='captcha-form'></form><div class='no-results'></div>";
        let url = import_url("https://www.linkedin.com/jobs/view/123", 1).unwrap();
        let result = single_posting(url.clone(), &mut async |request| {
            assert_eq!(request, url);
            Ok(wall.to_vec())
        })
        .await;
        assert!(matches!(result, Err(SearchError::Captcha(None))));

        let search = search_url("Rust", 10).unwrap();
        let empty = HashSet::new();
        let first = collect(search.clone(), 10, &empty, &empty, async |_| {
            Ok(wall.to_vec())
        })
        .await;
        assert!(matches!(first, Err(SearchError::Captcha(None))));
        let mut calls = 0;
        let partial = collect(search, 10, &empty, &empty, async |_| {
            calls += 1;
            match calls {
                1 => Ok(format!(
                    "{}<button class='infinite-scroller__show-more-button'></button>",
                    card(42, "CAPTCHA Engineer")
                )
                .into_bytes()),
                2 => Ok(wall.to_vec()),
                _ => panic!("unexpected request after CAPTCHA"),
            }
        })
        .await
        .unwrap();
        assert_eq!(partial.rows.len(), 1);
        assert_eq!(partial.rows[0].url, canonical_posting("42"));
        assert_eq!(partial.message.as_deref(), Some(CAPTCHA));
        assert!(!partial.complete);
        assert!(partial.retry_at.is_none());
    }

    #[tokio::test]
    async fn captcha_on_429_preserves_the_deadline_and_previously_received_rows() {
        let until = retry_at(Some("240"), 1000, 0);
        let wall = b"<form action='/captcha'></form>";
        assert_eq!(
            blocked_error(b"", Some(until)),
            LoadError::RateLimited(until)
        );
        let search = search_url("Rust", 10).unwrap();
        let empty = HashSet::new();
        let first = collect(search.clone(), 10, &empty, &empty, async |_| {
            Err(blocked_error(wall, Some(until)))
        })
        .await;
        assert!(matches!(first, Err(SearchError::Captcha(Some(1240)))));
        let partial = collect(search, 10, &empty, &empty, async |url| {
            if url.path() == MORE {
                return Err(blocked_error(wall, Some(until)));
            }
            Ok(format!(
                "{}<button class='infinite-scroller__show-more-button'></button>",
                card(42, "Rust")
            )
            .into_bytes())
        })
        .await
        .unwrap();
        assert_eq!(partial.rows.len(), 1);
        assert_eq!(partial.message.as_deref(), Some(CAPTCHA));
        assert_eq!(partial.retry_at, Some(1240));
        assert!(!partial.complete);
    }

    #[tokio::test]
    async fn imports_the_full_collapsed_description_from_a_public_posting() {
        let url = import_url(
            "https://www.linkedin.com/jobs/view/software-developer-123/?trackingId=example#fragment",
            20,
        )
        .unwrap();
        let result = single_posting(url.clone(), &mut async |request| {
            assert_eq!(request, url);
            assert!(request.query().is_none() && request.fragment().is_none());
            Ok(br#"
              <h1 class="top-card-layout__title">Software developer</h1>
              <a class="topcard__org-name-link">Example</a>
              <span class="topcard__flavor--bullet">Montclair, NJ</span>
              <section>
                <div class="show-more-less-html__markup show-more-less-html__markup--clamp-after-5">
                  <p>Build web services.</p>
                  <strong>Required qualifications</strong>
                  <ul><li>PHP &amp; JavaScript</li><li>Experience with MySQL</li></ul>
                </div>
                <button aria-expanded="false">Show more</button>
              </section>
              <li class="description__job-criteria-item">
                <h3 class="description__job-criteria-subheader">Employment type</h3>
                <span class="description__job-criteria-text">Full-time</span>
              </li>
            "#
            .to_vec())
        })
        .await
        .unwrap();
        let posting = &result.rows[0];
        assert_eq!(posting.url, "https://www.linkedin.com/jobs/view/123");
        assert_eq!(posting.title, "Software developer");
        assert_eq!(posting.company, "Example");
        assert!(posting.description.contains("Required qualifications"));
        assert!(posting.description.contains("PHP & JavaScript"));
        assert!(posting.description.contains("Experience with MySQL"));
        assert!(!posting.description.contains("Show more"));
        let metadata = posting.metadata.as_ref().unwrap();
        assert_eq!(metadata.location, "Montclair, NJ");
        assert_eq!(metadata.employment_type.as_deref(), Some("fullTime"));
    }

    #[tokio::test]
    async fn can_use_structured_data_or_public_fragment_without_retrying_rate_limits() {
        let url = import_url("https://www.linkedin.com/jobs/view/123", 1).unwrap();
        let mut calls = Vec::new();
        let result = single_posting(url.clone(), &mut async |request: Url| {
            calls.push(request.path().to_owned());
            Ok(if request.path() == "/jobs/view/123" {
                return Err(LoadError::Missing);
            } else {
                br#"<script type="application/ld+json">
                {"@type":"JobPosting","title":"Software developer","datePosted":"2026-12-03T10:30:00+01:00",
                 "description":"<p>Design software.</p><p>Maintain it.</p>",
                 "hiringOrganization":{"name":"Example"}}</script>"#
                    .to_vec()
            })
        })
        .await
        .unwrap();
        assert_eq!(
            calls,
            ["/jobs/view/123", "/jobs-guest/jobs/api/jobPosting/123"]
        );
        assert!(result.rows[0].description.contains("Maintain it."));
        assert_eq!(result.rows[0].published_at.as_deref(), Some("2026-12-03"));
        assert_eq!(result.rows[0].company, "Example");
        let mut calls = 0;
        let result = single_posting(url, &mut async |_| {
            calls += 1;
            Err(LoadError::RateLimited(1900))
        })
        .await;
        assert_eq!(calls, 1);
        assert!(matches!(result, Err(SearchError::RateLimited(1900))));
    }

    #[tokio::test]
    async fn combines_posting_fields_from_a_page_and_its_public_fragment() {
        let url = import_url("https://www.linkedin.com/jobs/view/123", 1).unwrap();
        let result = single_posting(url, &mut async |request: Url| {
            Ok(if request.path() == "/jobs/view/123" {
                b"<main><div class='jobs-description-content__text'>Build tools.</div></main>"
                    .to_vec()
            } else {
                b"<h1 class='top-card-layout__title'>Rust Engineer</h1>".to_vec()
            })
        })
        .await
        .unwrap();
        assert_eq!(result.rows[0].title, "Rust Engineer");
        assert_eq!(result.rows[0].description, "Build tools.");
    }

    #[tokio::test(start_paused = true)]
    async fn paginates_and_deduplicates_without_requesting_posting_pages() {
        let mut requests = vec![];
        let mut next = None;
        RequestMode::Scheduled.wait(next).await;
        let result = collect(
            search_url("Rust", 3).unwrap(),
            3,
            &HashSet::new(),
            &HashSet::new(),
            async |url| {
                let started = Instant::now();
                wait_for_request(&mut next, RequestMode::Scheduled, || true)
                    .await
                    .unwrap();
                if requests.is_empty() {
                    assert_eq!(started.elapsed(), Duration::ZERO);
                } else {
                    assert!(
                        (Duration::from_secs(60)..Duration::from_millis(63_002))
                            .contains(&started.elapsed())
                    );
                }
                requests.push(url.to_string());
                Ok(match url.path() {
                    "/jobs/search/" => format!(
                        "{}{}<button class='infinite-scroller__show-more-button'></button>",
                        card(123, "Rust Engineer"),
                        card(456, "Software Developer")
                    ),
                    MORE => match url.query() {
                        Some("keywords=Rust&start=2") => card(456, "Duplicate"),
                        Some("keywords=Rust&start=3") => format!(
                            "{}{}",
                            card(789, "C &amp; Rust"),
                            card(999, "Over the limit")
                        ),
                        _ => panic!("unexpected search offset {url}"),
                    },
                    _ => panic!("unexpected public request {url}"),
                }
                .into_bytes())
            },
        )
        .await
        .unwrap();
        assert_eq!(requests.len(), 3);
        assert_eq!(result.message, None);
        let jobs = result.rows;
        assert_eq!(
            jobs.iter()
                .map(|job| job.title.as_str())
                .collect::<Vec<_>>(),
            ["Rust Engineer", "Software Developer", "C & Rust"]
        );
        assert_eq!(jobs[0].company, "Example Company");
        assert_eq!(jobs[0].url, "https://www.linkedin.com/jobs/view/123");
        assert!(jobs.iter().all(|job| job.description.is_empty()));
    }

    #[tokio::test]
    async fn a_successful_page_resets_the_streak_before_a_later_429() {
        use crate::store::{self, linkedin_searches as searches};
        let db = store::open(std::path::Path::new(":memory:")).unwrap();
        for staged in [HashSet::new(), HashSet::from([canonical_posting("123")])] {
            searches::block_until(&db, 900).unwrap();
            let result = collect_pages(
                search_url("Rust", 4).unwrap(),
                4,
                &HashSet::new(),
                &staged,
                searches::rate_limit_streak(&db).unwrap(),
                || searches::reset_rate_limit_streak(&db).map_err(|e| e.to_string()),
                async |url, streak| {
                    if url.path() == MORE {
                        assert_eq!(searches::rate_limit_streak(&db).unwrap(), 0);
                        return Err(LoadError::RateLimited(retry_at(None, 1000, streak)));
                    }
                    assert!(streak > 0);
                    Ok(format!(
                        "{}<button class='infinite-scroller__show-more-button'></button>",
                        card(123, "Rust Engineer")
                    )
                    .into_bytes())
                },
            )
            .await;
            let until = match result {
                Ok(rows) if !rows.rows.is_empty() => rows.retry_at.unwrap(),
                Err(SearchError::RateLimited(until)) if !staged.is_empty() => until,
                other => panic!("unexpected pagination result: {other:?}"),
            };
            assert_eq!(until, 1120);
            searches::block_until(&db, until).unwrap();
            assert_eq!(searches::rate_limit_streak(&db).unwrap(), 1);
        }
    }

    #[tokio::test]
    async fn preserves_partial_results_and_stops_on_access_limits() {
        let mut count = 0;
        let result = collect(
            search_url("Rust", 4).unwrap(),
            4,
            &HashSet::new(),
            &HashSet::new(),
            async |url| {
                count += 1;
                match url.path() {
                    "/jobs/search/" => Ok(format!(
                        "{}<button class='infinite-scroller__show-more-button'></button>",
                        card(123, "Rust Engineer")
                    )
                    .into_bytes()),
                    MORE => Err(LoadError::RateLimited(1900)),
                    _ => panic!("no further requests after access restriction"),
                }
            },
        )
        .await
        .unwrap();
        assert_eq!(count, 2);
        assert_eq!(result.rows.len(), 1);
        assert_eq!(result.message.as_deref(), Some(PARTIAL));
        assert_eq!(result.retry_at, Some(1900));
        assert!(!result.complete);

        let search = search_url("Rust", 4).unwrap();
        assert!(matches!(
            collect(
                search.clone(),
                4,
                &HashSet::new(),
                &HashSet::new(),
                async |_| Err(LoadError::RateLimited(1900))
            )
            .await,
            Err(SearchError::RateLimited(1900))
        ));
        assert!(matches!(
            collect(
                search.clone(),
                4,
                &HashSet::new(),
                &HashSet::new(),
                async |_| Err(LoadError::Access)
            )
            .await,
            Err(SearchError::Failure(ACCESS))
        ));
        assert!(matches!(
            collect(
                search.clone(),
                4,
                &HashSet::new(),
                &HashSet::new(),
                async |_| Ok(b"<html>Sign in</html>".to_vec())
            )
            .await,
            Err(SearchError::Failure(FORMAT))
        ));
        assert!(
            collect(search, 4, &HashSet::new(), &HashSet::new(), async |_| Ok(
                b"<div class='no-results'>No results</div>".to_vec()
            ))
            .await
            .unwrap()
            .rows
            .is_empty()
        );
    }

    #[tokio::test]
    async fn keeps_an_embedded_description_when_the_next_page_is_rate_limited() {
        let result = collect(
            search_url("Rust", 4).unwrap(),
            4,
            &HashSet::new(),
            &HashSet::new(),
            async |url| match url.path() {
                "/jobs/search/" => Ok(format!(r#"{}{}
                    <script type="application/ld+json">[
                      {{"@type":"JobPosting","url":"/jobs/view/999","title":"Unrelated","description":"Other job"}},
                      {{"@type":"JobPosting","url":"/jobs/view/123","title":"Rust Engineer","description":"<p>Build tools.</p>"}}
                    ]</script>
                    <button class='infinite-scroller__show-more-button'></button>"#,
                    card(123, "Rust Engineer"), card(456, "Other role")
                ).into_bytes()),
                MORE => Err(LoadError::RateLimited(1900)),
                _ => panic!("unexpected public request {url}"),
            },
        )
        .await
        .unwrap();
        assert_eq!(result.message.as_deref(), Some(PARTIAL));
        assert_eq!(result.retry_at, Some(1900));
        assert_eq!(result.rows[0].description, "Build tools.");
        assert!(result.rows[1].description.is_empty());
    }

    #[test]
    fn the_guest_search_item_list_describes_locations() {
        let html = format!(
            r#"{}
            <script type="application/ld+json">
            {{"@type":"ItemList","itemListElement":[
              {{"@type":"ListItem","position":1,"url":"/jobs/view/123","name":"Engineer",
               "disambiguatingDescription":"Example Company","description":"Berlin"}}
            ]}}
            </script>
            <div class="details-pane__content"></div>"#,
            card(123, "Engineer")
        );
        let url = search_url("Rust", 20).unwrap();
        let page = search_page(&url, html.as_bytes(), true).unwrap();
        assert_eq!(page.cards.len(), 1);
        assert!(page.cards[0].description.is_empty());
    }

    #[test]
    fn repeated_429s_extend_only_the_fallback_delay() {
        for (streak, seconds) in [120, 300, 600, 1200, 1800, 1800, 1800]
            .into_iter()
            .enumerate()
        {
            for header in [None, Some(""), Some("broken"), Some("-3")] {
                assert_eq!(retry_at(header, 1000, streak), 1000 + seconds);
            }
            assert_eq!(retry_at(Some("90"), 1000, streak), 1090);
            assert_eq!(retry_at(Some("3600"), 1000, streak), 4600);
            assert_eq!(
                retry_at(Some("Thu, 01 Jan 1970 00:20:00 GMT"), 1000, streak),
                1200
            );
        }
    }

    #[test]
    fn retry_after_accepts_seconds_and_http_dates() {
        assert_eq!(retry_at(Some(" 240 "), 1000, 0), 1240);
        assert_eq!(retry_at(Some("90"), 1000, 0), 1090);
        assert_eq!(retry_at(Some("0"), 1000, 0), 1060);
        assert_eq!(retry_at(None, 1000, 0), 1120);
        assert_eq!(retry_at(Some("invalid"), 1000, 0), 1120);
        assert_eq!(retry_at(Some("99999999999999999999999999"), 1000, 0), 1120);
        assert_eq!(
            retry_at(Some("Thu, 01 Jan 1970 01:00:00 GMT"), 1000, 0),
            3600
        );
        assert_eq!(
            retry_at(Some("Thu, 01 Jan 1970 00:00:00 GMT"), 1000, 0),
            1060
        );
    }

    #[tokio::test]
    async fn yields_one_hundred_vacancies_across_search_pages() {
        let mut offsets = vec![];
        let result = collect(
            search_url("Rust", 100).unwrap(),
            100,
            &HashSet::new(),
            &HashSet::new(),
            async |url| {
                let (offset, count) = match url.path() {
                    "/jobs/search/" => (0, 60),
                    MORE => (
                        url.query_pairs()
                            .find(|(key, _)| key == "start")
                            .unwrap()
                            .1
                            .parse::<u32>()
                            .unwrap(),
                        10,
                    ),
                    _ => return Err(LoadError::Missing),
                };
                offsets.push(offset);
                let mut html: String = (offset + 1..=offset + count)
                    .map(|id| card(id, "Rust Engineer"))
                    .collect();
                if offset == 0 {
                    html.push_str("<button class='infinite-scroller__show-more-button'></button>");
                }
                Ok(html.into_bytes())
            },
        )
        .await
        .unwrap();
        assert_eq!(offsets, [0, 60, 70, 80, 90]);
        assert_eq!(result.rows.len(), 100);
        assert_eq!(
            result.rows[99].url,
            "https://www.linkedin.com/jobs/view/100"
        );
        assert!(result.complete);
        assert!(result.retry_at.is_none());
    }

    #[tokio::test]
    async fn the_checkpoint_stops_paging_after_keepable_cards_on_the_same_page() {
        let before = HashSet::from(["https://www.linkedin.com/jobs/view/2".to_owned()]);
        let result = collect(
            search_url("Rust", 100).unwrap(),
            100,
            &before,
            &HashSet::new(),
            async |url| match url.path() {
                "/jobs/search/" => Ok(format!(
                    "{}{}{}<button class='infinite-scroller__show-more-button'></button>",
                    card(1, "New"),
                    card(2, "Seen")
                        .replace("</h4>", "</h4><time datetime='2026-12-03'>Today</time>"),
                    card(3, "Another new card"),
                )
                .into_bytes()),
                "/jobs/view/1" | "/jobs/view/3" => Err(LoadError::Missing),
                _ => panic!("unexpected request after reaching the checkpoint: {url}"),
            },
        )
        .await
        .unwrap();
        assert_eq!(result.observed.len(), 1);
        assert_eq!(
            result.observed[0].published_at.as_deref(),
            Some("2026-12-03")
        );
        assert!(result.complete);
        assert_eq!(
            result
                .rows
                .into_iter()
                .map(|row| row.title)
                .collect::<Vec<_>>(),
            ["New", "Another new card"]
        );
    }

    #[tokio::test]
    async fn a_capped_scan_leaves_the_old_checkpoint_until_the_backlog_is_read() {
        let before = HashSet::from(["https://www.linkedin.com/jobs/view/5".to_owned()]);
        let fetch = |url: Url| async move {
            match url.path() {
                "/jobs/search/" => Ok(format!(
                    "{}{}{}<button class='infinite-scroller__show-more-button'></button>",
                    card(1, "First"),
                    card(2, "Second"),
                    card(3, "Third"),
                )
                .into_bytes()),
                MORE => Ok(format!("{}{}", card(4, "Fourth"), card(5, "Yesterday")).into_bytes()),
                _ => Err(LoadError::Missing),
            }
        };
        let search = search_url("Rust", 2).unwrap();
        let first = collect(search.clone(), 2, &before, &HashSet::new(), fetch)
            .await
            .unwrap();
        assert!(!first.complete);
        assert_eq!(first.message.as_deref(), Some(CONTINUE));
        let staged = first.rows.into_iter().map(|row| row.url).collect();
        let next = collect(search, 2, &before, &staged, fetch).await.unwrap();
        assert!(next.complete);
        assert_eq!(
            next.rows
                .into_iter()
                .map(|row| row.title)
                .collect::<Vec<_>>(),
            ["Third", "Fourth"]
        );
    }
}
