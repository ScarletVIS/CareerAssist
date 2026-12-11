//! Search of public LinkedIn Jobs pages.
use crate::{
    boards::{Listing, plain, response_bytes},
    linkedin_searches,
};
use dom_query::Document;
use reqwest::{Client, Url, header::RETRY_AFTER, redirect, retry};
use serde::Serialize;
use std::{
    collections::HashSet,
    time::{Duration, UNIX_EPOCH},
};

const SEARCH: &str = "https://www.linkedin.com/jobs/search/";
const MORE: &str = "/jobs-guest/jobs/api/seeMoreJobPostings/search";
const MAX_PAGES: usize = 12;
const DEFAULT_COOLDOWN_SECS: i64 = 30 * 60;
const INPUT: &str = "Введите ключевые слова или ссылку на поиск LinkedIn Jobs с параметром keywords. / Enter keywords or a LinkedIn Jobs search URL containing keywords.";
const FILTER: &str = "Фильтр ссылки не поддерживается. Упростите поиск LinkedIn или введите ключевые слова. / Unsupported search filter. Simplify the LinkedIn search or enter keywords.";
const ACCESS: &str = "LinkedIn ограничил доступ к публичному поиску. Откройте поиск на LinkedIn или повторите позже. / LinkedIn restricted access to public search. Open the search on LinkedIn or try again later.";
const NETWORK: &str = "Не удалось загрузить публичный поиск LinkedIn. Проверьте сеть и повторите позже. / Could not load public LinkedIn search. Check your connection and try again later.";
const FORMAT: &str = "Не удалось прочитать публичную выдачу LinkedIn. Откройте поиск на LinkedIn. / Could not read the public LinkedIn results. Open the search on LinkedIn.";
const PARTIAL: &str = "Показаны полученные вакансии. Не удалось загрузить остальные результаты LinkedIn. / Showing the vacancies received so far. The remaining LinkedIn results could not be loaded.";
const CONTINUE: &str = "Найдено больше вакансий, чем задано на одну проверку. Поиск продолжится при следующей проверке. / There are more vacancies than the per-check limit. The search will continue on the next check.";
const DETAILS: &str = "Часть описаний LinkedIn загрузить не удалось. / Some LinkedIn descriptions could not be loaded.";

fn linkedin_url(url: &Url) -> bool {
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

fn job_id(url: &Url) -> Option<&str> {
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
        .redirect(redirect::Policy::custom(|attempt| {
            if attempt.previous().len() < 4 && public_path(attempt.url()) {
                attempt.follow()
            } else {
                attempt.stop()
            }
        }))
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
    Network,
}

async fn load(client: Client, url: Url) -> Result<Vec<u8>, LoadError> {
    let response = client
        .get(url)
        .send()
        .await
        .map_err(|_| LoadError::Network)?;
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
        404 | 410 => Err(LoadError::Missing),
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

struct Card {
    listing: Listing,
    detail: Url,
}

struct SearchPage {
    cards: Vec<Card>,
    count: usize,
    has_more: bool,
}

#[derive(Debug, Serialize)]
pub(crate) struct SearchResult {
    pub(crate) rows: Vec<Listing>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) message: Option<String>,
    #[serde(skip)]
    pub(crate) complete: bool,
    #[serde(skip)]
    pub(crate) retry_at: Option<i64>,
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
    let cards: Vec<_> = nodes
        .iter()
        .filter_map(|node| {
            let href = node.select("a.base-card__full-link").attr("href")?;
            let mut detail = url.join(&href).ok()?;
            let id = job_id(&detail)?;
            let canonical = format!("https://www.linkedin.com/jobs/view/{id}");
            let title = node.select(".base-search-card__title").formatted_text();
            if title.trim().is_empty() {
                return None;
            }
            detail.set_query(None);
            detail.set_fragment(None);
            Some(Card {
                listing: Listing {
                    title: title.trim().into(),
                    company: node
                        .select(".base-search-card__subtitle")
                        .formatted_text()
                        .trim()
                        .into(),
                    url: canonical,
                    description: String::new(),
                    skills: vec![],
                    metadata: None,
                },
                detail,
            })
        })
        .collect();

    let count = nodes.length();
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

fn description(bytes: &[u8]) -> String {
    let Ok(html) = std::str::from_utf8(bytes) else {
        return String::new();
    };
    let doc = Document::from(html);
    let section = doc.select(".show-more-less-html__markup");
    plain(section.html().as_ref())
}

async fn collect(
    search: Url,
    limit: usize,
    checkpoint: &HashSet<String>,
    staged: &HashSet<String>,
    mut fetch: impl AsyncFnMut(Url) -> Result<Vec<u8>, LoadError>,
) -> Result<SearchResult, SearchError> {
    let mut items = Vec::new();
    let mut seen = HashSet::new();
    let mut offset = 0;
    let mut duplicate_pages = 0;
    let mut message = None;
    let mut complete = true;
    let mut more_next = false;
    let mut cooldown = None;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    for page in 0..MAX_PAGES {
        let mut url = search.clone();
        if page != 0 {
            url.set_path(MORE);
            url.query_pairs_mut()
                .append_pair("start", &offset.to_string());
        }
        let response = tokio::time::timeout_at(deadline, fetch(url.clone()))
            .await
            .unwrap_or(Err(LoadError::Network));
        let results = match response {
            Ok(bytes) => search_page(&url, &bytes, page == 0),
            Err(LoadError::Missing) if page != 0 => break,
            Err(LoadError::RateLimited(until)) if items.is_empty() => {
                return Err(SearchError::RateLimited(until));
            }
            Err(LoadError::RateLimited(until)) => {
                cooldown = Some(until);
                Err(ACCESS)
            }
            Err(LoadError::Access) => Err(ACCESS),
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
            .any(|card| checkpoint.contains(&card.listing.url));
        let mut overflow = false;
        for card in results.cards {
            let url = &card.listing.url;
            if !seen.insert(url.clone()) || checkpoint.contains(url) || staged.contains(url) {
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
    if message.is_none() {
        // Descriptions are optional when a posting expires or LinkedIn limits public access.
        let loaded = tokio::time::timeout(Duration::from_secs(20), async {
            for card in &mut items {
                match fetch(card.detail.clone()).await {
                    Ok(bytes) => card.listing.description = description(&bytes),
                    Err(LoadError::Missing) => continue,
                    Err(error) => return Err(error),
                }
            }
            Ok(())
        })
        .await;
        if let Ok(Err(LoadError::RateLimited(until))) = &loaded {
            cooldown = Some(*until);
        }
        if !matches!(loaded, Ok(Ok(()))) {
            message = Some(DETAILS.to_owned());
        }
    }
    if more_next && message.is_none() {
        message = Some(CONTINUE.to_owned());
    }
    Ok(SearchResult {
        rows: items.into_iter().map(|card| card.listing).collect(),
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
) -> Result<SearchResult, SearchError> {
    let client = client().map_err(|_| SearchError::Failure(NETWORK))?;
    collect(url, limit as usize, checkpoint, staged, move |url| {
        load(client.clone(), url)
    })
    .await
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

    #[tokio::test]
    async fn paginates_deduplicates_enriches_and_obeys_the_limit() {
        let mut requests = vec![];
        let result = collect(search_url("Rust", 3).unwrap(), 3, &HashSet::new(), &HashSet::new(), async |url| {
            requests.push(url.to_string());
            Ok(match url.path() {
                "/jobs/search/" => format!(
                    "{}{}<button class='infinite-scroller__show-more-button'></button>",
                    card(123, "Rust Engineer"), card(456, "Software Developer")
                ),
                MORE => match url.query() {
                    Some("keywords=Rust&start=2") => card(456, "Duplicate"),
                    Some("keywords=Rust&start=3") => format!("{}{}", card(789, "C &amp; Rust"), card(999, "Over the limit")),
                    _ => panic!("unexpected search offset {url}"),
                },
                "/jobs/view/456" => return Err(LoadError::Missing),
                "/jobs/view/123" | "/jobs/view/789" =>
                    "<div class='show-more-less-html__markup'><p>Build tools.</p><script>ignore()</script></div>".into(),
                _ => panic!("unexpected public request {url}"),
            }.into_bytes())
        }).await.unwrap();
        assert_eq!(requests.len(), 6);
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
        assert_eq!(jobs[0].description, "Build tools.");
        assert!(jobs[1].description.is_empty());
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
                    card(2, "Seen"),
                    card(3, "Another new card"),
                )
                .into_bytes()),
                "/jobs/view/1" | "/jobs/view/3" => Err(LoadError::Missing),
                _ => panic!("unexpected request after reaching the checkpoint: {url}"),
            },
        )
        .await
        .unwrap();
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
