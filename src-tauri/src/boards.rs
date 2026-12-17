mod directory;
mod feed;
pub(crate) mod network;

pub(crate) use crate::store::intake::Draft as Listing;
use crate::store::vacancy_searches::{Claim, Provider as SearchProvider};
pub(crate) use feed::{job_listing, job_postings, visit_job_postings};
pub(crate) use network::{get, response_bytes};
use reqwest::Url;
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashSet;
use tauri::AppHandle;

const INVALID: &str =
    "Проверьте ссылку выбранного источника. / Check the URL for the selected source.";
const FORMAT: &str = "Не удалось прочитать вакансии из ответа источника. / Could not read vacancies from the source response.";
const LIMIT: &str = "Выберите от 1 до 100 вакансий. / Select 1 to 100 vacancies.";

#[derive(Clone, Copy, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Provider {
    Ashby,
    Greenhouse,
    Lever,
    Custom,
}

fn field<'a>(row: &'a Value, key: &str) -> &'a str {
    row[key].as_str().unwrap_or_default()
}

// Keep the publisher's calendar day. RSS also uses RFC 822 month names.
fn feed_date(input: &str) -> Option<String> {
    if let Some(date) = crate::store::publications::date(input) {
        return Some(date);
    }
    let mut parts = input
        .split_whitespace()
        .skip_while(|part| part.ends_with(','));
    let day = parts.next()?.parse::<u8>().ok()?;
    let name = parts.next()?;
    let month = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ]
    .iter()
    .position(|m| m.eq_ignore_ascii_case(name))?
        + 1;
    let year = parts.next()?.parse::<u16>().ok()?;
    crate::store::publications::date(&format!("{year:04}-{month:02}-{day:02}"))
}

pub(crate) fn publication_day(value: &Value) -> Option<String> {
    let timestamp = if let Some(text) = value.as_str() {
        if let Some(day) = crate::store::publications::date(text) {
            return Some(day);
        }
        text.trim().parse::<u64>().ok()?
    } else {
        value.as_u64()?
    };
    // Lever publishes its timestamps as Unix milliseconds. Other feeds may use seconds.
    let seconds = match timestamp {
        millis @ 1_000_000_000_000..=9_999_999_999_999 => millis / 1000,
        seconds @ 1_000_000_000..=9_999_999_999 => seconds,
        _ => return None,
    };
    feed_date(&httpdate::fmt_http_date(
        std::time::UNIX_EPOCH + std::time::Duration::from_secs(seconds),
    ))
}

pub(crate) fn plain(html: &str) -> String {
    let doc = dom_query::Document::fragment(html);
    doc.select("script, style, template, noscript, iframe, [hidden], [aria-hidden='true']")
        .remove();
    doc.formatted_text().trim().to_owned()
}

struct Board {
    endpoint: String,
    company: String,
    job: Option<String>,
}

fn board(provider: Provider, input: &str) -> Result<Board, String> {
    let url = Url::parse(input.trim()).map_err(|_| INVALID)?;
    if url.scheme() != "https"
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(INVALID.into());
    }
    let parts = url.path().trim_matches('/').split('/').collect::<Vec<_>>();
    if parts.iter().any(|s| {
        s.is_empty()
            || s.len() > 200
            || !s
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    }) {
        return Err(INVALID.into());
    }
    let org = parts[0];
    let (endpoint, job) = match (provider, url.host_str(), parts.as_slice()) {
        (Provider::Ashby, Some("jobs.ashbyhq.com"), [_] | [_, _]) => (
            format!("https://api.ashbyhq.com/posting-api/job-board/{org}"),
            parts.get(1).copied(),
        ),
        (
            Provider::Greenhouse,
            Some("boards.greenhouse.io" | "job-boards.greenhouse.io"),
            [_] | [_, "jobs", _],
        ) => (
            format!("https://boards-api.greenhouse.io/v1/boards/{org}/jobs?content=true"),
            parts.get(2).copied(),
        ),
        (Provider::Lever, Some(host @ ("jobs.lever.co" | "jobs.eu.lever.co")), [_] | [_, _]) => (
            format!("https://api.{}/v0/postings/{org}?mode=json", &host[5..]),
            parts.get(1).copied(),
        ),
        _ => return Err(INVALID.into()),
    };
    Ok(Board {
        endpoint,
        company: org.into(),
        job: job.map(String::from),
    })
}

struct ScheduledSelection<'a> {
    provider: SearchProvider,
    known: &'a HashSet<String>,
    selected: Option<&'a HashSet<String>>,
}

fn posting_locations(provider: Provider, row: &Value) -> String {
    let (primary, others) = match provider {
        Provider::Greenhouse => return field(&row["location"], "name").trim().into(),
        Provider::Lever => (
            field(&row["categories"], "location"),
            &row["categories"]["allLocations"],
        ),
        Provider::Ashby => (field(row, "location"), &row["secondaryLocations"]),
        Provider::Custom => return String::new(),
    };
    let secondary = others
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|value| value.as_str().or_else(|| value["location"].as_str()));
    let mut seen = HashSet::new();
    std::iter::once(primary)
        .chain(secondary)
        .map(str::trim)
        .filter(|location| !location.is_empty() && seen.insert(*location))
        .collect::<Vec<_>>()
        .join("; ")
}

pub(crate) fn matches_scheduled_filter(
    title: &str,
    description: &str,
    location: &str,
    lowercase_filter: &str,
) -> bool {
    lowercase_filter.is_empty()
        || [title, location, description]
            .iter()
            .any(|value| value.to_lowercase().contains(lowercase_filter))
}

fn listings(
    provider: Provider,
    board: &Board,
    bytes: &[u8],
    filter: &str,
    limit: usize,
    scheduled: Option<ScheduledSelection<'_>>,
) -> Result<Vec<Listing>, String> {
    let body: Value = serde_json::from_slice(bytes).map_err(|_| FORMAT)?;
    let rows = match provider {
        Provider::Lever => body.as_array(),
        _ => body["jobs"].as_array(),
    }
    .ok_or(FORMAT)?;
    let mut result = Vec::new();
    let mut selected_urls = HashSet::new();
    let mut dated_repeats = Vec::new();
    for row in rows {
        let (title, link) = match provider {
            Provider::Ashby if row["isListed"] == true => {
                (field(row, "title"), field(row, "jobUrl"))
            }
            Provider::Greenhouse => (field(row, "title"), field(row, "absolute_url")),
            Provider::Lever => (field(row, "text"), field(row, "hostedUrl")),
            _ => continue,
        };
        if title.trim().is_empty()
            || link.is_empty()
            || scheduled
                .as_ref()
                .and_then(|s| s.selected)
                .is_some_and(|seen| seen.contains(link))
        {
            continue;
        }
        let known = scheduled
            .as_ref()
            .is_some_and(|selection| selection.known.contains(link));
        if !known && result.len() == limit {
            continue;
        }
        let published_at = match provider {
            Provider::Ashby => publication_day(&row["publishedAt"]),
            Provider::Greenhouse => publication_day(&row["first_published"]),
            Provider::Lever => publication_day(&row["createdAt"]),
            Provider::Custom => None,
        };
        if let Some(selection) = &scheduled {
            if (known && published_at.is_none())
                || !Url::parse(link).is_ok_and(|url| selection.provider.accepts_url(&url))
            {
                continue;
            }
        } else if !filter.is_empty() && !title.to_lowercase().contains(filter) {
            continue;
        }
        if let Some(id) = &board.job {
            let matches = match provider {
                Provider::Greenhouse => {
                    row["id"].as_u64().map(|n| n.to_string()).as_ref() == Some(id)
                }
                Provider::Lever => field(row, "id") == id,
                _ => Url::parse(link)
                    .ok()
                    .is_some_and(|u| u.path().trim_end_matches('/').rsplit('/').next() == Some(id)),
            };
            if !matches {
                continue;
            }
        }
        let location = scheduled.as_ref().map(|_| posting_locations(provider, row));
        let description = match provider {
            // Existing postings are only used for their URL and day. Decode
            // the full body only if the active search needs it for filtering.
            _ if known
                && matches_scheduled_filter(
                    title,
                    "",
                    location.as_deref().unwrap_or(""),
                    filter,
                ) =>
            {
                String::new()
            }
            Provider::Greenhouse => {
                let content = field(row, "content");
                let decoded = plain(content);
                if content.contains("&lt;") && !content.contains('<') {
                    plain(&decoded)
                } else {
                    decoded
                }
            }
            Provider::Lever => {
                let mut blocks = vec![field(row, "descriptionPlain").to_owned()];
                for section in row["lists"].as_array().into_iter().flatten() {
                    blocks.push(field(section, "text").to_owned());
                    blocks.push(plain(field(section, "content")));
                }
                blocks.push(field(row, "additionalPlain").to_owned());
                blocks.retain(|s| !s.trim().is_empty());
                blocks.join("\n\n")
            }
            _ => field(row, "descriptionPlain").to_owned(),
        };
        let mut metadata = None;
        if let Some(location) = location {
            if !matches_scheduled_filter(title, &description, &location, filter) {
                continue;
            }
            if !selected_urls.insert(link) {
                continue;
            }
            if !location.is_empty() {
                metadata = Some(crate::store::intake::Metadata {
                    location,
                    ..Default::default()
                });
            }
        }
        let listing = Listing {
            title: title.into(),
            url: link.into(),
            company: board.company.clone(),
            description,
            skills: vec![],
            application_url: None,
            published_at,
            metadata,
        };
        if known {
            // Existing URLs are observations only. They never take a new posting's slot.
            dated_repeats.push(listing);
            continue;
        }
        result.push(listing);
        if result.len() == limit
            && scheduled
                .as_ref()
                .is_none_or(|selection| selection.known.is_empty())
        {
            break;
        }
    }
    result.extend(dated_repeats);
    Ok(result)
}

fn scheduled_board(provider: Provider, input: &str, limit: u32) -> Result<Board, String> {
    if !(1..=100).contains(&limit) {
        return Err(LIMIT.into());
    }
    let source = board(provider, input)?;
    if source.job.is_some() {
        return Err("Для расписания укажите ссылку на список вакансий компании. / Enter the company job board URL for a scheduled search.".into());
    }
    Ok(source)
}

pub(crate) fn validate_search(provider: Provider, input: &str, limit: u32) -> Result<(), String> {
    if input == directory::QUERY && !matches!(provider, Provider::Custom) {
        return (1..=100)
            .contains(&limit)
            .then_some(())
            .ok_or_else(|| LIMIT.into());
    }
    scheduled_board(provider, input, limit).map(|_| ())
}

enum FetchError {
    Company(String),
    Interrupted(String),
}

async fn fetch_board(
    app: &AppHandle,
    provider: Provider,
    endpoint: String,
) -> Result<Vec<u8>, FetchError> {
    let rate = match provider {
        Provider::Greenhouse => &crate::source_requests::GREENHOUSE,
        Provider::Lever => &crate::source_requests::LEVER,
        Provider::Ashby => &crate::source_requests::ASHBY,
        Provider::Custom => return Err(FetchError::Company(INVALID.into())),
    };
    let permit = rate.acquire().await.map_err(FetchError::Interrupted)?;
    let response = network::request(&endpoint)
        .await
        .map_err(FetchError::Interrupted)?;
    permit
        .check(&response, app)
        .map_err(FetchError::Interrupted)?;
    let server_error = response.status().is_server_error();
    network::checked_bytes(response).await.map_err(|message| {
        if server_error || message == network::CONNECT {
            FetchError::Interrupted(message)
        } else {
            FetchError::Company(message)
        }
    })
}

pub(crate) async fn scheduled_vacancies(
    app: &AppHandle,
    provider: Provider,
    claim: &mut Claim,
    stop: Option<&crate::scheduled_sources::Cancellation>,
) -> Result<(Vec<Listing>, Option<String>), String> {
    if claim.input == directory::QUERY {
        let batch = directory::batch(provider, &claim.catalog_cursor).await?;
        return directory::scan(
            provider,
            claim,
            batch,
            |endpoint| fetch_board(app, provider, endpoint),
            |done, total| {
                if let Some(stop) = stop {
                    stop.report_companies(done, total);
                }
            },
        )
        .await;
    }
    let source = scheduled_board(provider, &claim.input, claim.limit)?;
    let bytes = fetch_board(app, provider, source.endpoint.clone())
        .await
        .map_err(|error| match error {
            FetchError::Company(message) | FetchError::Interrupted(message) => message,
        })?;
    let rows = listings(
        provider,
        &source,
        &bytes,
        &claim.filter.trim().to_lowercase(),
        claim.limit as usize,
        Some(ScheduledSelection {
            selected: None,
            provider: claim.provider,
            known: &claim.known,
        }),
    )?;
    Ok((rows, None))
}

#[tauri::command]
pub(crate) async fn board_vacancies(
    provider: Provider,
    input: String,
    filter: String,
    limit: u32,
) -> Result<Vec<Listing>, String> {
    if !(1..=100).contains(&limit) {
        return Err(LIMIT.into());
    }
    let filter = filter.trim().to_lowercase();
    if matches!(provider, Provider::Custom) {
        let source = network::public_url(&input)?;
        let bytes = get(source.as_str()).await?;
        return feed::read(&source, &bytes, &filter, limit as usize);
    }
    let board = board(provider, &input)?;
    let bytes = get(&board.endpoint).await?;
    listings(provider, &board, &bytes, &filter, limit as usize, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ats_listing_contracts_and_single_job_links() {
        let cases = [
            (
                Provider::Ashby,
                "https://jobs.ashbyhq.com/Example/b",
                r#"{"jobs":[{"title":"Hidden","isListed":false},{"title":"Rust","publishedAt":"2024-01-01T00:30:00+03:00","descriptionPlain":"Work here","isListed":true,"jobUrl":"https://jobs.ashbyhq.com/Example/b"}]}"#,
            ),
            (
                Provider::Lever,
                "https://jobs.eu.lever.co/Example/b",
                r#"[{"id":"b","text":"Rust","createdAt":1704067200000,"hostedUrl":"https://jobs.eu.lever.co/Example/b","lists":[{"text":"About","content":"<li>Work here</li>"}]}]"#,
            ),
            (
                Provider::Greenhouse,
                "https://job-boards.greenhouse.io/Example/jobs/42",
                r#"{"jobs":[{"id":42,"title":"Rust","first_published":"2024-01-01","updated_at":"2025-01-02","absolute_url":"https://jobs.example.org/rust","content":"&lt;p&gt;Work here&lt;/p&gt;"}]}"#,
            ),
        ];
        for (provider, input, response) in cases {
            let source = board(provider, input).unwrap();
            assert!(validate_search(provider, input, 1).is_err());
            let jobs = listings(provider, &source, response.as_bytes(), "rust", 1, None).unwrap();
            assert_eq!(jobs.len(), 1);
            assert!(jobs[0].description.contains("Work here"));
            assert!(!jobs[0].description.contains('<'));
            assert_eq!(jobs[0].title, "Rust");
            assert_eq!(jobs[0].published_at.as_deref(), Some("2024-01-01"));
            assert!(
                listings(provider, &source, response.as_bytes(), "other", 1, None)
                    .unwrap()
                    .is_empty()
            );
        }
        assert!(board(Provider::Lever, "https://jobs.lever.co.example.test/acme").is_err());
    }

    #[test]
    fn validates_company_boards_before_scheduling() {
        for (provider, input) in [
            (
                Provider::Greenhouse,
                "https://job-boards.greenhouse.io/example",
            ),
            (Provider::Lever, "https://jobs.eu.lever.co/example/"),
            (Provider::Ashby, "https://jobs.ashbyhq.com/example"),
        ] {
            assert!(validate_search(provider, directory::QUERY, 100).is_ok());
            assert!(validate_search(provider, directory::QUERY, 0).is_err());
            assert!(validate_search(provider, directory::QUERY, 101).is_err());
            assert!(board(provider, directory::QUERY).is_err());
            assert!(validate_search(provider, input, 100).is_ok());
            assert!(validate_search(provider, input, 0).is_err());
            assert!(validate_search(provider, input, 101).is_err());
            assert!(validate_search(provider, "", 1).is_err());
            assert!(validate_search(provider, "https://example.org/jobs", 1).is_err());
        }
    }

    #[test]
    fn company_board_filters_include_secondary_locations() {
        let rows = [
            (
                Provider::Lever,
                serde_json::json!({"categories":{"location":"Paris","allLocations":["Paris","Belgrade, Serbia"]}}),
            ),
            (
                Provider::Ashby,
                serde_json::json!({"location":"Paris","secondaryLocations":[{"location":"Belgrade, Serbia"}]}),
            ),
        ];
        for (provider, row) in rows {
            let location = posting_locations(provider, &row);
            assert_eq!(location, "Paris; Belgrade, Serbia");
            assert!(matches_scheduled_filter(
                "Engineer", "", &location, "serbia"
            ));
        }
    }

    #[test]
    fn scheduled_selection_fills_limit_with_new_matching_posts_in_board_order() {
        let source = scheduled_board(
            Provider::Greenhouse,
            "https://boards.greenhouse.io/example",
            2,
        )
        .unwrap();
        let bytes = br#"{"jobs":[
            {"title":"Developer in Berlin","absolute_url":"https://careers.example/seen"},
            {"title":"Designer","absolute_url":"https://careers.example/design"},
            {"title":"Developer in Berlin","absolute_url":"http://careers.example/insecure"},
            {"title":"Backend developer","absolute_url":"https://careers.example/one","content":"&lt;p&gt;Build services in Berlin&lt;/p&gt;"},
            {"title":"Developer in Berlin","absolute_url":"https://careers.example/one"},
            {"title":"Engineer","absolute_url":"https://careers.example/two","location":{"name":"Berlin, Germany"}},
            {"title":"Developer in Berlin","absolute_url":"https://careers.example/three"}
        ]}"#;
        let known = HashSet::from(["https://careers.example/seen".to_owned()]);
        let jobs = listings(
            Provider::Greenhouse,
            &source,
            bytes,
            "berlin",
            2,
            Some(ScheduledSelection {
                selected: None,
                provider: SearchProvider::Greenhouse,
                known: &known,
            }),
        )
        .unwrap();
        assert_eq!(jobs.len(), 2);
        assert_eq!(jobs[0].url, "https://careers.example/one");
        assert_eq!(jobs[0].description, "Build services in Berlin");
        assert_eq!(jobs[1].url, "https://careers.example/two");
        assert_eq!(
            jobs[1].metadata.as_ref().unwrap().location,
            "Berlin, Germany"
        );
    }

    #[test]
    fn known_postings_after_the_new_job_limit_only_need_their_date_and_link() {
        let board =
            scheduled_board(Provider::Greenhouse, "https://boards.greenhouse.io/team", 1).unwrap();
        let bytes = br#"{"jobs":[
            {"title":"Engineer","absolute_url":"https://careers.example/new","content":"<b>New</b>"},
            {"title":"Engineer","absolute_url":"https://careers.example/another"},
            {"title":"Engineer","absolute_url":"https://careers.example/old","first_published":"2026-12-02","content":"<b>Old</b>"}
        ]}"#;
        let known = HashSet::from(["https://careers.example/old".to_owned()]);
        let jobs = listings(
            Provider::Greenhouse,
            &board,
            bytes,
            "engineer",
            1,
            Some(ScheduledSelection {
                selected: None,
                provider: SearchProvider::Greenhouse,
                known: &known,
            }),
        )
        .unwrap();
        assert_eq!(jobs.len(), 2);
        assert_eq!(jobs[0].description, "New");
        assert_eq!(jobs[1].url, "https://careers.example/old");
        assert_eq!(jobs[1].published_at.as_deref(), Some("2026-12-02"));
        assert!(jobs[1].description.is_empty());
    }

    #[test]
    fn custom_feeds_and_link_identity() {
        let base = Url::parse("https://work.example/jobs").unwrap();
        let rss = r#"<rss xmlns:media="http://search.yahoo.com/mrss/"><channel><item><title>Rust</title><pubDate>Tue, 2 Jan 2024 23:00:00 GMT</pubDate><media:content url="/logo.png"/><link>/one</link><description><![CDATA[<p>Build tools</p>]]></description></item></channel></rss>"#;
        let jobs = feed::read(&base, rss.as_bytes(), "", 10).unwrap();
        assert_eq!(jobs[0].published_at.as_deref(), Some("2024-01-02"));
        assert_eq!(
            (&jobs[0].description, &jobs[0].url),
            (
                &String::from("Build tools"),
                &String::from("https://work.example/one")
            )
        );
        let atom = r#"<feed xmlns="http://www.w3.org/2005/Atom"><entry><title>Role</title><updated>2024-01-02</updated><link rel="self" href="/atom"/><link href="/role"/><summary>Details</summary></entry></feed>"#;
        assert!(
            feed::read(&base, atom.as_bytes(), "role", 10).unwrap()[0]
                .published_at
                .is_none()
        );
        assert_eq!(
            feed::read(&base, atom.as_bytes(), "role", 10).unwrap()[0].url,
            "https://work.example/role"
        );
        let html = r#"<script type="application/ld+json">{"@type":"Organization"}</script><script type="application/ld+json">{"@graph":[{"@type":"JobPosting","title":"Rust","description":"<p>Code</p>","hiringOrganization":{"name":"Example"}}]}</script>"#;
        let jobs = feed::read(&base, html.as_bytes(), "", 1).unwrap();
        assert_eq!(jobs[0].url, base.as_str());
        assert_eq!(jobs[0].company, "Example");
        let two = format!("{html}{html}");
        assert!(
            feed::read(&base, two.as_bytes(), "", 1).unwrap()[0]
                .url
                .is_empty()
        );
        assert!(feed::read(&base, b"<html>Nothing here</html>", "", 1).is_err());
    }
}
