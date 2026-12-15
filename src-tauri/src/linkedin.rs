//! Search of public LinkedIn Jobs pages.
use crate::{
    boards::{Listing, job_postings, plain, response_bytes},
    linkedin_searches,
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
use tokio::{
    sync::Mutex,
    time::{Instant, sleep_until},
};

const SEARCH: &str = "https://www.linkedin.com/jobs/search/";
const MORE: &str = "/jobs-guest/jobs/api/seeMoreJobPostings/search";
const GUEST_POSTING: &str = "/jobs-guest/jobs/api/jobPosting/";
const MAX_PAGES: usize = 12;
const MAX_REDIRECTS: usize = 3;
pub(crate) const MAX_SCHEDULED_DETAILS: usize = 4;
const REQUEST_SPACING: Duration = Duration::from_secs(60);
const DEFAULT_COOLDOWN_SECS: i64 = 30 * 60;
static NEXT_REQUEST: Mutex<Option<Instant>> = Mutex::const_new(None);
const INPUT: &str = "Введите ключевые слова или ссылку на поиск LinkedIn Jobs с параметром keywords. / Enter keywords or a LinkedIn Jobs search URL containing keywords.";
const FILTER: &str = "Фильтр ссылки не поддерживается. Упростите поиск LinkedIn или введите ключевые слова. / Unsupported search filter. Simplify the LinkedIn search or enter keywords.";
const ACCESS: &str = "LinkedIn ограничил доступ к публичному поиску. Откройте поиск на LinkedIn или повторите позже. / LinkedIn restricted access to public search. Open the search on LinkedIn or try again later.";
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
    if !linkedin_url(&url) || url.path().trim_end_matches('/') != "/jobs/search" {
        return Err(INPUT);
    }
    let mut params = HashSet::new();
    for (key, value) in url.query_pairs() {
        let value = value.trim();
        match key.as_ref() {
            "currentJobId" | "origin" | "trackingId" | "trk" | "position" | "refId" | "start"
            | "pageNum" => continue,
            "keywords" | "location" | "geoId" | "distance" | "f_C" | "f_WT" | "f_E" | "f_JT"
            | "f_TPR" | "f_AL" | "f_EA" | "sortBy" => {}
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
        && (path == "/jobs/search"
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
    Access,
    RateLimited(i64),
    Missing,
    Gone,
    Network,
}

async fn wait_for_request(next: &mut Option<Instant>) {
    if let Some(due) = *next {
        sleep_until(due).await;
    }
    *next = Some(Instant::now() + REQUEST_SPACING);
}

fn redirect_target(url: &Url, location: &str, original_job: Option<&str>) -> Option<Url> {
    let target = url.join(location).ok()?;
    (public_path(&target) && original_job.is_none_or(|id| job_id(&target) == Some(id)))
        .then_some(target)
}

async fn load(client: Client, mut url: Url) -> Result<Vec<u8>, LoadError> {
    let original_job = job_id(&url)
        .or_else(|| url.path().strip_prefix(GUEST_POSTING))
        .map(str::to_owned);
    let mut next = NEXT_REQUEST.lock().await;
    let mut remaining_redirects = MAX_REDIRECTS;
    let response = loop {
        wait_for_request(&mut next).await;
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
        url = response
            .headers()
            .get(LOCATION)
            .and_then(|location| location.to_str().ok())
            .and_then(|location| redirect_target(&url, location, original_job.as_deref()))
            .ok_or(LoadError::Access)?;
    };
    match response.status().as_u16() {
        200..=299 => response_bytes(response)
            .await
            .map_err(|_| LoadError::Network),
        429 => Err(LoadError::RateLimited(retry_at(
            response
                .headers()
                .get(RETRY_AFTER)
                .and_then(|value| value.to_str().ok()),
            linkedin_searches::now(),
        ))),
        300..=399 | 401 | 403 | 999 => Err(LoadError::Access),
        404 => Err(LoadError::Missing),
        410 => Err(LoadError::Gone),
        _ => Err(LoadError::Network),
    }
}

fn retry_at(header: Option<&str>, now: i64) -> i64 {
    let end = header.and_then(|value| {
        let value = value.trim();
        if value.bytes().all(|byte| byte.is_ascii_digit()) && !value.is_empty() {
            return Some(now.saturating_add(value.parse().unwrap_or(i64::MAX)));
        }
        let date = httpdate::parse_http_date(value).ok()?;
        i64::try_from(date.duration_since(UNIX_EPOCH).ok()?.as_secs()).ok()
    });
    end.unwrap_or_else(|| now.saturating_add(DEFAULT_COOLDOWN_SECS))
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
    #[serde(skip)]
    pub(crate) access_restricted: bool,
}

#[derive(Debug)]
pub(crate) enum SearchError {
    Failure(&'static str),
    RateLimited(i64),
}

impl From<&'static str> for SearchError {
    fn from(message: &'static str) -> Self {
        Self::Failure(message)
    }
}

fn search_page(url: &Url, bytes: &[u8], first: bool) -> Result<SearchPage, &'static str> {
    let html = std::str::from_utf8(bytes).map_err(|_| FORMAT)?;
    let doc = Document::from(html);
    let nodes = doc.select(".job-search-card");
    let count = nodes.length();
    let mut cards: Vec<_> = nodes
        .iter()
        .filter_map(|node| {
            let href = node.select("a.base-card__full-link").attr("href")?;
            let detail = url.join(&href).ok()?;
            let id = job_id(&detail)?;
            let canonical = canonical_posting(id);
            let title = node.select(".base-search-card__title").formatted_text();
            if title.trim().is_empty() {
                return None;
            }
            Some(Listing {
                title: title.trim().into(),
                company: node
                    .select(".base-search-card__subtitle")
                    .formatted_text()
                    .trim()
                    .into(),
                url: canonical,
                description: plain(&node.select(".show-more-less-html__markup").html()),
                skills: vec![],
                application_url: None,
                published_at: node
                    .select("time[datetime]")
                    .attr("datetime")
                    .and_then(|date| crate::store::publications::date(&date)),
                metadata: metadata(
                    node.select(".job-search-card__location")
                        .formatted_text()
                        .trim(),
                    None,
                ),
            })
        })
        .collect();

    if !cards.is_empty()
        && html.contains("application/ld+json")
        && let Some(postings) = job_postings(url, html, "", count)
    {
        for posting in postings {
            let Ok(address) = Url::parse(&posting.url) else {
                continue;
            };
            let Some(id) = job_id(&address) else { continue };
            let canonical = canonical_posting(id);
            if let Some(card) = cards.iter_mut().find(|card| card.url == canonical) {
                if card.description.is_empty() {
                    apply_details(card, posting);
                } else if card.published_at.is_none() {
                    card.published_at = posting.published_at;
                }
            }
        }
    }
    if cards.is_empty() {
        let no_results = doc.select(".no-results, .jobs-search__no-results").length() > 0
            || doc
                .select(".results-context-header__job-count")
                .formatted_text()
                .trim()
                == "0";
        if count != 0 || !(no_results || !first && html.trim().is_empty()) {
            return Err(FORMAT);
        }
    }
    let has_more =
        count > 0 && (!first || doc.select(".infinite-scroller__show-more-button").length() > 0);
    Ok(SearchPage {
        cards,
        count,
        has_more,
    })
}

fn canonical_posting(id: &str) -> String {
    format!("https://www.linkedin.com/jobs/view/{id}")
}

pub(crate) fn is_canonical_posting(input: &str) -> bool {
    let Ok(url) = Url::parse(input) else {
        return false;
    };
    job_id(&url).is_some_and(|id| canonical_posting(id) == input)
}

fn metadata(location: &str, employment: Option<&str>) -> Option<Metadata> {
    let employment_type = employment.and_then(|value| match value {
        "Full-time" => Some("fullTime"),
        "Part-time" => Some("partTime"),
        "Internship" => Some("internship"),
        _ => None,
    });
    (!location.is_empty() || employment_type.is_some()).then(|| Metadata {
        location: location.into(),
        employment_type: employment_type.map(String::from),
        ..Default::default()
    })
}

fn read_posting(url: &Url, bytes: &[u8]) -> Option<Listing> {
    let html = std::str::from_utf8(bytes).ok()?;
    let id = job_id(url)?;
    let doc = Document::from(html);
    let description = [
        ".show-more-less-html__markup",
        ".jobs-description-content__text",
    ]
    .into_iter()
    .map(|selector| plain(&doc.select(selector).html()))
    .find(|text| !text.is_empty())
    .unwrap_or_default();
    let structured = || {
        job_postings(url, html, "", 2)?
            .into_iter()
            .find(|posting| Url::parse(&posting.url).ok().as_ref().and_then(job_id) == Some(id))
    };
    let title = doc
        .select(".top-card-layout__title, .job-details-jobs-unified-top-card__job-title")
        .formatted_text();
    let company = doc
        .select(".topcard__org-name-link, .job-details-jobs-unified-top-card__company-name")
        .formatted_text();
    let location = doc.select(".topcard__flavor--bullet").formatted_text();
    let employment = doc
        .select(".description__job-criteria-item")
        .iter()
        .find_map(|item| {
            (item
                .select(".description__job-criteria-subheader")
                .formatted_text()
                .trim()
                == "Employment type")
                .then(|| {
                    item.select(".description__job-criteria-text")
                        .formatted_text()
                })
        });
    let mut posting = Listing {
        title: title.trim().into(),
        company: company.trim().into(),
        description,
        skills: vec![],
        url: canonical_posting(id),
        application_url: None,
        published_at: doc
            .select(".top-card-layout time[datetime], .posted-time-ago__text[datetime]")
            .attr("datetime")
            .and_then(|date| crate::store::publications::date(&date)),
        metadata: metadata(location.trim(), employment.as_deref().map(str::trim)),
    };
    if (posting.description.is_empty()
        || posting.title.is_empty()
        || posting.company.is_empty()
        || posting.published_at.is_none())
        && let Some(data) = structured()
    {
        posting.published_at = posting.published_at.or(data.published_at);
        if posting.description.is_empty() {
            posting.description = data.description;
        }
        if posting.title.is_empty() {
            posting.title = data.title;
        }
        if posting.company.is_empty() {
            posting.company = data.company;
        }
        posting.skills = data.skills;
    }
    (!posting.title.is_empty() || !posting.description.is_empty()).then_some(posting)
}

async fn load_posting(
    url: &Url,
    require_title: bool,
    fetch: &mut impl AsyncFnMut(Url) -> Result<Vec<u8>, LoadError>,
) -> Result<Option<Listing>, LoadError> {
    let primary = match fetch(url.clone()).await {
        Ok(bytes) => read_posting(url, &bytes),
        Err(LoadError::Missing) => None,
        Err(error) => return Err(error),
    };
    let complete = |posting: &Listing| {
        !posting.description.is_empty() && (!require_title || !posting.title.is_empty())
    };
    if primary.as_ref().is_some_and(complete) {
        return Ok(primary);
    }
    let mut guest = Url::parse(SEARCH).expect("valid LinkedIn host");
    let id = job_id(url).expect("validated LinkedIn job URL");
    guest.set_path(&format!("{GUEST_POSTING}{id}"));
    let bytes = fetch(guest).await?;
    let secondary = read_posting(url, &bytes);
    let combined = match (primary, secondary) {
        (Some(mut posting), Some(other)) => {
            if posting.title.is_empty() {
                posting.title = other.title;
            }
            if posting.company.is_empty() {
                posting.company = other.company;
            }
            if posting.description.is_empty() {
                posting.description = other.description;
                posting.skills = other.skills;
            }
            posting.metadata = posting.metadata.or(other.metadata);
            posting.published_at = posting.published_at.or(other.published_at);
            Some(posting)
        }
        (primary, secondary) => primary.or(secondary),
    };
    Ok(combined.filter(complete))
}

fn apply_details(card: &mut Listing, posting: Listing) {
    if card.published_at.is_none() {
        card.published_at = posting.published_at;
    }
    card.description = posting.description;
    card.skills = posting.skills;
    if let Some(mut details) = posting.metadata {
        if details.location.is_empty()
            && let Some(previous) = &card.metadata
        {
            details.location.clone_from(&previous.location);
        }
        card.metadata = Some(details);
    }
}

pub(crate) async fn enrich_scheduled(
    rows: &mut [Listing],
    pending: Vec<Listing>,
    limit: usize,
) -> (Vec<Listing>, Option<i64>) {
    let Ok(client) = client() else {
        return (Vec::new(), None);
    };
    let fetch = move |url| load(client.clone(), url);
    enrich(rows, pending, limit, fetch).await
}

async fn enrich(
    rows: &mut [Listing],
    mut pending: Vec<Listing>,
    limit: usize,
    mut fetch: impl AsyncFnMut(Url) -> Result<Vec<u8>, LoadError>,
) -> (Vec<Listing>, Option<i64>) {
    let mut attempted = 0;
    let mut retry_at = None;
    let mut rechecked = Vec::new();
    pending.retain(|old| !rows.iter().any(|row| row.url == old.url));
    let reserve_for_new = limit / 2;
    let older_first = pending.len().min(limit - reserve_for_new);
    let (older, remaining) = pending.split_at_mut(older_first);
    let candidates = older
        .iter_mut()
        .map(|row| (row, true))
        .chain(
            rows.iter_mut()
                .filter(|row| row.description.is_empty())
                .map(|row| (row, false)),
        )
        .chain(remaining.iter_mut().map(|row| (row, true)));
    for (card, from_queue) in candidates {
        if attempted == limit {
            break;
        }
        let Ok(url) = Url::parse(&card.url) else {
            continue;
        };
        if !is_canonical_posting(&card.url) {
            continue;
        }
        let stop = match load_posting(&url, false, &mut fetch).await {
            Ok(Some(posting)) => {
                apply_details(card, posting);
                false
            }
            Ok(None) | Err(LoadError::Missing | LoadError::Gone | LoadError::Network) => false,
            Err(LoadError::RateLimited(until)) => {
                retry_at = Some(until);
                true
            }
            Err(LoadError::Access) => true,
        };
        if from_queue {
            rechecked.push(card.clone());
        }
        attempted += 1;
        if stop {
            break;
        }
    }
    (rechecked, retry_at)
}

async fn collect(
    search: Url,
    limit: usize,
    checkpoint: &HashSet<String>,
    staged: &HashSet<String>,
    mut fetch: impl AsyncFnMut(Url) -> Result<Vec<u8>, LoadError>,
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
    let mut access_restricted = false;
    for page in 0..MAX_PAGES {
        let mut url = search.clone();
        if page != 0 {
            url.set_path(MORE);
            url.query_pairs_mut()
                .append_pair("start", &offset.to_string());
        }
        let results = match fetch(url.clone()).await {
            Ok(bytes) => search_page(&url, &bytes, page == 0),
            Err(LoadError::Missing | LoadError::Gone) if page != 0 => break,
            Err(LoadError::RateLimited(until)) if items.is_empty() => {
                return Err(SearchError::RateLimited(until));
            }
            Err(LoadError::RateLimited(until)) => {
                cooldown = Some(until);
                access_restricted = true;
                Err(ACCESS)
            }
            Err(LoadError::Access) => {
                access_restricted = true;
                Err(ACCESS)
            }
            Err(_) => Err(NETWORK),
        };
        let results = match results {
            Ok(results) => results,
            Err(message) if items.is_empty() => return Err(message.into()),
            Err(_) => {
                message = Some(PARTIAL.to_owned());
                complete = false;
                break;
            }
        };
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
        access_restricted,
    })
}

pub(crate) async fn search(
    url: Url,
    limit: u32,
    checkpoint: &HashSet<String>,
    staged: &HashSet<String>,
) -> Result<SearchResult, SearchError> {
    let client = client().map_err(|_| SearchError::Failure(NETWORK))?;
    let mut fetch = move |url| load(client.clone(), url);
    if job_id(&url).is_some() {
        return single_posting(url, &mut fetch).await;
    }
    collect(url, limit as usize, checkpoint, staged, fetch).await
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
            access_restricted: false,
        }),
        Err(LoadError::RateLimited(until)) => Err(SearchError::RateLimited(until)),
        Err(LoadError::Network) => Err(NETWORK.into()),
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
            assert!(redirect_target(&url, location, Some("123")).is_none());
        }
    }

    #[tokio::test(start_paused = true)]
    async fn cancelled_wait_preserves_the_next_request_time() {
        let mut next = None;
        wait_for_request(&mut next).await;
        let expected = next;
        assert!(
            tokio::time::timeout(Duration::from_secs(1), wait_for_request(&mut next))
                .await
                .is_err()
        );
        assert_eq!(next, expected);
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
        let started = Instant::now();
        let result = collect(
            search_url("Rust", 3).unwrap(),
            3,
            &HashSet::new(),
            &HashSet::new(),
            async |url| {
                wait_for_request(&mut next).await;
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
        assert!((Duration::from_secs(120)..Duration::from_secs(121)).contains(&started.elapsed()));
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

    #[tokio::test(start_paused = true)]
    async fn scheduled_details_reserve_capacity_for_new_cards_and_stop_on_429() {
        let rows_from = |ids: &[u32]| {
            let html: String = ids.iter().map(|&id| card(id, "Engineer")).collect();
            search_page(&search_url("Rust", 10).unwrap(), html.as_bytes(), true)
                .unwrap()
                .cards
        };
        let mut rows = rows_from(&[1, 2, 3, 4]);
        let pending = rows_from(&[20, 21, 22, 23]);
        let mut calls = Vec::new();
        let mut next = None;
        let started = Instant::now();
        let (rechecked, until) = enrich(&mut rows, pending, MAX_SCHEDULED_DETAILS, async |url| {
            wait_for_request(&mut next).await;
            let id = job_id(&url)
                .expect("canonical posting")
                .parse::<u32>()
                .unwrap();
            calls.push(id);
            match id {
                20 | 1 => {
                    Ok(b"<div class='show-more-less-html__markup'>Build tools.</div>".to_vec())
                }
                21 => Err(LoadError::Gone),
                2 => Err(LoadError::RateLimited(1900)),
                _ => panic!("unexpected detail request {id}"),
            }
        })
        .await;
        assert_eq!(calls, [20, 21, 1, 2]);
        assert!((Duration::from_secs(180)..Duration::from_secs(181)).contains(&started.elapsed()));
        assert_eq!(until, Some(1900));
        assert_eq!(rechecked[0].description, "Build tools.");
        assert!(rechecked[1].description.is_empty());
        assert_eq!(rows[0].description, "Build tools.");
        assert!(rows[1].description.is_empty());
    }

    #[test]
    fn retry_after_accepts_seconds_and_http_dates() {
        assert_eq!(retry_at(Some(" 240 "), 1000), 1240);
        assert_eq!(retry_at(Some("0"), 1000), 1060);
        assert_eq!(retry_at(None, 1000), 2800);
        assert_eq!(retry_at(Some("invalid"), 1000), 2800);
        assert_eq!(retry_at(Some("Thu, 01 Jan 1970 01:00:00 GMT"), 1000), 3600);
        assert_eq!(retry_at(Some("Thu, 01 Jan 1970 00:00:00 GMT"), 1000), 1060);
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
