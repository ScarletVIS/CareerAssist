mod geekjob;
mod getmatch;
mod himalayas;
mod talanto;

pub(crate) use himalayas::is_himalayas_card;

use crate::{
    apply_target::board_description,
    boards::{Listing, job_listing, response_bytes, visit_job_postings},
    source_requests::{GEEKJOB, GETMATCH, HIMALAYAS, TALANTO},
};
use reqwest::{Client, StatusCode, Url, redirect, retry};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, time::Duration};
use tauri::AppHandle;

const INVALID: &str = "Введите ключевые слова или HTTPS-ссылку на поиск или вакансию выбранного источника. / Enter keywords or an HTTPS search or vacancy URL for this source.";
const LIMIT: &str = "Выберите от 1 до 100 вакансий. / Select 1 to 100 vacancies.";
const FORMAT: &str = "Не удалось прочитать вакансии из ответа источника. / Could not read vacancies from the source response.";
const CONNECTION: &str = "Не удалось подключиться к источнику. / Could not connect to the source.";
const MISSING: &str =
    "Вакансия не найдена или находится в архиве. / Vacancy unavailable or archived.";
const MAX_PAGES: usize = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Provider {
    Geekjob,
    Getmatch,
    Himalayas,
    Talanto,
}

impl Provider {
    fn host(self) -> &'static str {
        match self {
            Self::Geekjob => "geekjob.ru",
            Self::Getmatch => "getmatch.ru",
            Self::Himalayas => "himalayas.app",
            Self::Talanto => "talanto.work",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Geekjob => "GeekJob",
            Self::Getmatch => "getmatch",
            Self::Himalayas => "Himalayas",
            Self::Talanto => "Talanto",
        }
    }

    fn url(self, path: &str) -> Url {
        Url::parse(&format!("https://{}{path}", self.host())).expect("fixed HTTPS provider")
    }
}

#[derive(Serialize)]
pub(crate) struct SearchResult {
    pub(crate) rows: Vec<Listing>,
    pub(crate) message: Option<String>,
}

struct Catalog {
    params: Vec<(String, String)>,
    first_page: u32,
    keywords: String,
}

impl Default for Catalog {
    fn default() -> Self {
        Self {
            params: Vec::new(),
            first_page: 1,
            keywords: String::new(),
        }
    }
}

enum Target {
    Catalog(Catalog),
    Card(Url),
}

fn target(provider: Provider, input: &str, limit: u32) -> Result<Target, String> {
    if !(1..=100).contains(&limit) {
        return Err(LIMIT.into());
    }
    let input = input.trim();
    if input.len() > 4096 || input.chars().any(char::is_control) || input.contains('\\') {
        return Err(INVALID.into());
    }
    if !input.contains("://") && !input.starts_with("//") {
        let mut catalog = Catalog::default();
        if !input.is_empty() {
            match provider {
                Provider::Geekjob => catalog.params.push(("qs".into(), input.into())),
                Provider::Getmatch | Provider::Himalayas | Provider::Talanto => {
                    catalog.keywords = input.into()
                }
            }
        }
        return Ok(Target::Catalog(catalog));
    }
    let url = Url::parse(input).map_err(|_| INVALID)?;
    if url.scheme() != "https"
        || url.host_str() != Some(provider.host())
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(INVALID.into());
    }
    match provider {
        Provider::Geekjob => geekjob::target(&url),
        Provider::Getmatch => getmatch::target(&url),
        Provider::Himalayas => himalayas::target(&url),
        Provider::Talanto => talanto::target(&url),
    }
}

pub(crate) fn validate_search(provider: Provider, input: &str, limit: u32) -> Result<(), String> {
    catalog_target(provider, input, limit).map(|_| ())
}

fn catalog_target(provider: Provider, input: &str, limit: u32) -> Result<Catalog, String> {
    match target(provider, input, limit)? {
        Target::Catalog(catalog) => Ok(catalog),
        Target::Card(_) => Err("Для расписания введите ключевые слова или ссылку на список вакансий. / Enter keywords or a vacancy search URL for scheduled searches.".into()),
    }
}

fn page_number(value: &str) -> Result<u32, String> {
    value
        .parse()
        .ok()
        .filter(|page| (1..=1000).contains(page))
        .ok_or_else(|| INVALID.into())
}

enum FetchError {
    Missing,
    Failed(String),
}

impl FetchError {
    fn message(self) -> String {
        match self {
            Self::Missing => MISSING.into(),
            Self::Failed(message) => message,
        }
    }
}

struct Source<'a> {
    provider: Provider,
    app: &'a AppHandle,
    client: Client,
}

impl<'a> Source<'a> {
    fn new(app: &'a AppHandle, provider: Provider) -> Result<Self, String> {
        let client = Client::builder()
            .no_proxy()
            .redirect(redirect::Policy::none())
            .retry(retry::never())
            .user_agent(concat!("CareerAssist/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(8))
            .timeout(Duration::from_secs(20))
            .build()
            .map_err(|_| CONNECTION)?;
        Ok(Self {
            provider,
            app,
            client,
        })
    }

    async fn get(&self, url: &Url) -> Result<Vec<u8>, FetchError> {
        let rate = match self.provider {
            Provider::Geekjob => &GEEKJOB,
            Provider::Getmatch => &GETMATCH,
            Provider::Himalayas => &HIMALAYAS,
            Provider::Talanto => &TALANTO,
        };
        let permit = rate.acquire().await.map_err(FetchError::Failed)?;
        let response = self
            .client
            .get(url.clone())
            .send()
            .await
            .map_err(|_| FetchError::Failed(CONNECTION.into()))?;
        permit
            .check(&response, self.app)
            .map_err(FetchError::Failed)?;
        let status = response.status();
        if matches!(status, StatusCode::NOT_FOUND | StatusCode::GONE) {
            return Err(FetchError::Missing);
        }
        if !status.is_success() {
            return Err(FetchError::Failed(format!(
                "{} HTTP {}. Не удалось получить вакансии. / Could not load vacancies.",
                self.provider.label(),
                status.as_u16()
            )));
        }
        response_bytes(response).await.map_err(FetchError::Failed)
    }

    async fn card(&self, url: &Url) -> Result<Listing, FetchError> {
        if self.provider == Provider::Himalayas {
            let bytes = self.get(&himalayas::card_endpoint(url)).await?;
            return himalayas::read_card(url, &bytes);
        }
        let bytes = self.get(url).await?;
        if self.provider == Provider::Talanto {
            return talanto::read_card(url, &bytes);
        }
        read_card(url, &bytes)
    }
}

pub(crate) fn talanto_posting(url: &Url, bytes: &[u8]) -> Option<Listing> {
    let Target::Card(card) = target(Provider::Talanto, url.as_str(), 1).ok()? else {
        return None;
    };
    talanto::read_card(&card, bytes).ok()
}

fn read_card(url: &Url, bytes: &[u8]) -> Result<Listing, FetchError> {
    let html = std::str::from_utf8(bytes).map_err(|_| FetchError::Failed(FORMAT.into()))?;
    let doc = dom_query::Document::from(html);
    let mut listing = None;
    let provider = if url.domain() == Some(Provider::Geekjob.host()) {
        Provider::Geekjob
    } else {
        Provider::Getmatch
    };
    visit_job_postings(&doc, |data| {
        // A closed card can contain only a recommendation. Never borrow its
        // contacts for another ID, even when there is only one JobPosting.
        if let Some(address) = data.get("url").and_then(|v| v.as_str())
            && !url.join(address).is_ok_and(|address| {
                matches!(target(provider, address.as_str(), 1), Ok(Target::Card(card)) if &card == url)
            })
        {
            return true;
        }
        if listing.is_some() {
            // A second posting can be a recommendation for another job.
            listing = None;
            return false;
        }
        let mut row = job_listing(url, data);
        if let Some(raw) = data["description"].as_str() {
            (row.description, row.application_url) = board_description(raw);
        }
        listing = Some(row);
        true
    });
    let mut row = listing
        .filter(|job| !job.title.is_empty())
        .ok_or(FetchError::Missing)?;
    // Use the same stable provider URL for direct and search imports.
    row.url = url.as_str().into();
    Ok(row)
}

fn collect_rows(rows: Vec<Listing>, problem: Option<FetchError>) -> Result<SearchResult, String> {
    let message = problem.map(FetchError::message);
    if rows.is_empty()
        && let Some(error) = message
    {
        return Err(error);
    }
    Ok(SearchResult { rows, message })
}

#[tauri::command]
pub(crate) async fn open_himalayas_job(url: String) -> Result<(), String> {
    let Target::Card(card) = target(Provider::Himalayas, &url, 1)? else {
        return Err(INVALID.into());
    };
    crate::browser_link::open(card.as_str()).await
}

#[tauri::command]
pub(crate) async fn job_board_vacancies(
    app: AppHandle,
    provider: Provider,
    input: String,
    limit: u32,
) -> Result<SearchResult, String> {
    match target(provider, &input, limit)? {
        Target::Card(url) => {
            let row = Source::new(&app, provider)?
                .card(&url)
                .await
                .map_err(FetchError::message)?;
            collect_rows(vec![row], None)
        }
        Target::Catalog(catalog) => search(&app, provider, catalog, limit, &HashSet::new()).await,
    }
}

pub(crate) async fn scheduled_board_vacancies(
    app: &AppHandle,
    provider: Provider,
    input: &str,
    limit: u32,
    known: &HashSet<String>,
) -> Result<SearchResult, String> {
    let mut catalog = catalog_target(provider, input, limit)?;
    if provider == Provider::Geekjob {
        geekjob::prefer_recent(&mut catalog);
    }
    search(app, provider, catalog, limit, known).await
}

async fn search(
    app: &AppHandle,
    provider: Provider,
    catalog: Catalog,
    limit: u32,
    known: &HashSet<String>,
) -> Result<SearchResult, String> {
    let source = Source::new(app, provider)?;
    match provider {
        Provider::Geekjob => geekjob::search(&source, catalog, limit as usize, known).await,
        Provider::Getmatch => getmatch::search(&source, catalog, limit as usize).await,
        Provider::Himalayas => himalayas::search(&source, catalog, limit as usize, known).await,
        Provider::Talanto => talanto::search(&source, catalog, limit as usize, known).await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recurring_searches_accept_keywords_or_catalogs_and_bound_input() {
        for provider in [
            Provider::Geekjob,
            Provider::Getmatch,
            Provider::Himalayas,
            Provider::Talanto,
        ] {
            assert!(validate_search(provider, "", 20).is_ok());
            assert!(validate_search(provider, "Rust developer", 20).is_ok());
            assert!(validate_search(provider, "Rust", 101).is_err());
            for url in [
                "http://geekjob.ru/vacancies",
                "https://geekjob.ru.example/vacancies",
                "https://getmatch.ru@other.example/vacancies",
                "https://user@getmatch.ru/vacancies",
                "//getmatch.ru/vacancies",
            ] {
                assert!(validate_search(provider, url, 20).is_err(), "{url}");
            }
        }
        assert!(
            validate_search(
                Provider::Geekjob,
                "https://geekjob.ru/vacancy/6b1b9ab03e6366baf208ff3f",
                20
            )
            .is_err()
        );
        assert!(
            validate_search(
                Provider::Getmatch,
                "https://getmatch.ru/vacancies/37187",
                20
            )
            .is_err()
        );
    }

    #[test]
    fn a_failed_later_request_keeps_rows_and_explains_the_interruption() {
        let error = || FetchError::Failed("HTTP 429".into());
        assert_eq!(
            collect_rows(Vec::new(), Some(error())).err().as_deref(),
            Some("HTTP 429")
        );
        let row = Listing {
            title: "Rust".into(),
            company: String::new(),
            skills: vec![],
            description: "Build tooling".into(),
            url: "https://geekjob.ru/vacancy/6b1b9ab03e6366baf208ff3f".into(),
            application_url: None,
            published_at: None,
            metadata: None,
        };
        let response = collect_rows(vec![row], Some(error())).unwrap();
        assert_eq!(response.rows.len(), 1);
        assert_eq!(response.message.as_deref(), Some("HTTP 429"));
    }

    #[test]
    fn archived_pages_are_unavailable_and_active_posts_keep_the_canonical_url() {
        let url = Provider::Getmatch.url("/vacancies/42");
        let archived = br#"<script type="application/ld+json">{"@type":"Organization"}</script>"#;
        assert!(matches!(
            read_card(&url, archived),
            Err(FetchError::Missing)
        ));
        let public = br#"<script type="application/ld+json">
          {"@type":"JobPosting","title":"Engineer","hiringOrganization":{"name":"Example"},
           "description":"<p>Build software</p>","url":"/vacancies/42-engineer"}
        </script>"#;
        let row = read_card(&url, public).ok().unwrap();
        assert_eq!(row.url, url.as_str());
        assert_eq!(row.description, "Build software");
    }

    #[test]
    fn geekjob_keeps_the_application_link_of_the_requested_card_only() {
        let url = Provider::Geekjob.url("/vacancy/6b1b9ab03e6366baf208ff3f");
        let other = r#"{"@type":"JobPosting","title":"Other","description":"Apply: other@example.org","url":"/vacancy/ef1b9ab03e6366baf208ff3f"}"#;
        let job = r#"{"@type":"JobPosting","title":"Engineer","description":"<p>Apply: https://company.example/jobs/7</p>","url":"/vacancy/6b1b9ab03e6366baf208ff3f"}"#;
        let read = |jobs: &str| {
            let html = format!(r#"<script type="application/ld+json">[{jobs}]</script>"#);
            read_card(&url, html.as_bytes())
        };
        let row = read(&format!("{other},{job}")).ok().unwrap();
        assert_eq!(
            row.application_url.as_deref(),
            Some("https://company.example/jobs/7")
        );
        assert!(read(other).is_err());
    }
}
