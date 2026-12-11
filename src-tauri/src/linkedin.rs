//! Bounded, user-initiated LinkedIn Jobs search through the public Apify actor API.
use crate::boards::{Listing, plain, response_bytes};
use reqwest::{Client, RequestBuilder, Response, Url, redirect, retry};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::HashSet, time::Duration};

const ENDPOINT: &str =
    "https://api.apify.com/v2/acts/ivanvs~fast-linkedin-job-scraper/run-sync-get-dataset-items";
const INPUT: &str = "Введите ключевые слова или ссылку LinkedIn Jobs Search с keywords. / Enter keywords or a LinkedIn Jobs search URL containing keywords.";
const FILTER: &str = "Фильтр ссылки не поддерживается. Упростите поиск LinkedIn или введите ключевые слова. / Unsupported search filter. Simplify the LinkedIn search or enter keywords.";
const TOKEN: &str =
    "Проверьте токен Apify и доступ к актору. / Check the Apify token and actor access.";
const NETWORK: &str = "Статус запуска неизвестен. Проверьте Runs в Apify перед повтором. / Run status unknown. Check Apify Runs before retrying.";
const FORMAT: &str =
    "Не удалось прочитать карточки LinkedIn из ответа Apify. / Unexpected Apify job data.";

fn linkedin_url(input: &str) -> Result<Url, &'static str> {
    let url = Url::parse(input).map_err(|_| INPUT)?;
    let linkedin = url.domain().is_some_and(|name| {
        matches!(name, "linkedin.com" | "www.linkedin.com")
            || name.strip_suffix(".linkedin.com").is_some_and(|country| {
                country.len() == 2 && country.bytes().all(|c| c.is_ascii_lowercase())
            })
    });
    if !linkedin
        || url.scheme() != "https"
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(INPUT);
    }
    Ok(url)
}

fn search(input: &str, limit: u32) -> Result<Value, &'static str> {
    let input = input.trim();
    if !(1..=100).contains(&limit) {
        return Err("Выберите от 1 до 100 вакансий. / Select 1 to 100 vacancies.");
    }
    if input.is_empty() || input.len() > 4096 || input.chars().any(char::is_control) {
        return Err(INPUT);
    }
    let mut body = json!({"maxRecords":limit, "extractCompanyData":false});
    if input.contains("://") {
        let url = linkedin_url(input)?;
        if url.path().trim_end_matches('/') != "/jobs/search" {
            return Err(INPUT);
        }
        for (key, value) in url.query_pairs() {
            let val = value.trim();
            if val.is_empty() {
                continue;
            }
            if val.len() > 256 || val.chars().any(char::is_control) {
                return Err(FILTER);
            }
            match key.as_ref() {
                "keywords" | "location" => body[key.as_ref()] = json!(val),
                "geoId" | "distance" | "f_C" => {
                    let id = val.parse::<u64>().ok().filter(|n| *n > 0).ok_or(FILTER)?;
                    let field = if key == "f_C" { "companyId" } else { &key };
                    body[field] = json!(id);
                }
                "f_WT" if matches!(val, "1" | "2" | "3") => body["contractType"] = json!(val),
                "f_E" if matches!(val, "1" | "2" | "3" | "4" | "5" | "6") => {
                    body["experienceLevel"] = json!(val)
                }
                "f_JT" => {
                    let types: Vec<_> = val.split(',').collect();
                    if !types
                        .iter()
                        .all(|v| matches!(*v, "F" | "P" | "C" | "T" | "V" | "I"))
                    {
                        return Err(FILTER);
                    }
                    body["employmentTypes"] = json!(types);
                }
                "f_TPR" => {
                    let seconds = val
                        .strip_prefix('r')
                        .and_then(|n| n.parse::<u32>().ok())
                        .filter(|n| *n > 0 && n % 3600 == 0)
                        .ok_or(FILTER)?;
                    body["datePosted"] = json!(format!("{} hours", seconds / 3600));
                }
                // These describe navigation and tracking, not search criteria.
                "currentJobId" | "origin" | "trackingId" | "trk" | "position" | "refId" => {}
                _ => return Err(FILTER),
            }
        }
    } else if input.len() <= 256 && !input.to_ascii_lowercase().contains("linkedin.com/") {
        body["keywords"] = json!(input);
    }
    if body["keywords"].as_str().is_none() {
        return Err(INPUT);
    }
    Ok(body)
}

fn request(input: &str, token: &str, limit: u32) -> Result<RequestBuilder, String> {
    let body = search(input, limit)?;
    let token = token.trim();
    if token.is_empty() || token.len() > 4096 || !token.bytes().all(|c| c.is_ascii_graphic()) {
        return Err(TOKEN.into());
    }
    let client = Client::builder()
        .no_proxy()
        .redirect(redirect::Policy::none())
        .retry(retry::never())
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(190))
        .build()
        .map_err(|_| NETWORK)?;
    let mut endpoint = Url::parse(ENDPOINT).map_err(|_| NETWORK)?;
    endpoint.query_pairs_mut().extend_pairs([
        ("timeout", "180"),
        ("restartOnError", "false"),
        ("maxTotalChargeUsd", "1"),
        ("limit", &limit.to_string()),
        ("fields", "url,shortTitle,title,description,company,skills"),
    ]);
    Ok(client.post(endpoint).bearer_auth(token).json(&body))
}

#[derive(Deserialize)]
struct Job {
    title: Option<String>,
    #[serde(rename = "shortTitle")]
    short_title: Option<String>,
    skills: Option<String>,
    url: String,
    description: Option<String>,
    company: Option<Company>,
}

#[derive(Deserialize)]
struct Company {
    name: Option<String>,
}

fn listing_url(input: &str) -> Result<String, &'static str> {
    let url = linkedin_url(input).map_err(|_| FORMAT)?;
    let slug = url
        .path()
        .trim_end_matches('/')
        .strip_prefix("/jobs/view/")
        .ok_or(FORMAT)?;
    let id = slug.rsplit('-').next().unwrap_or_default();
    if slug.contains('/')
        || id.is_empty()
        || id.len() > 20
        || !id.bytes().all(|c| c.is_ascii_digit())
    {
        return Err(FORMAT);
    }
    Ok(format!("https://www.linkedin.com/jobs/view/{id}"))
}

fn listings(bytes: &[u8], limit: u32) -> Result<Vec<Listing>, String> {
    let jobs: Vec<Job> = serde_json::from_slice(bytes).map_err(|_| FORMAT)?;
    let mut listings = Vec::new();
    let mut seen = HashSet::new();
    for job in jobs {
        let url = listing_url(&job.url)?;
        if !seen.insert(url.clone()) {
            continue;
        }
        let title = [job.short_title.as_deref(), job.title.as_deref()]
            .into_iter()
            .flatten()
            .map(str::trim)
            .find(|title| !title.is_empty())
            .ok_or(FORMAT)?;
        let description = job.description.unwrap_or_default();
        // Some actor versions expose escaped markup from the job posting's JSON-LD.
        let description = if description.contains("&lt;br")
            || description.contains("&lt;p&gt;")
            || description.contains("&lt;ul&gt;")
        {
            plain(&plain(&description))
        } else {
            plain(&description)
        };
        listings.push(Listing {
            title: title.into(),
            company: job.company.and_then(|c| c.name).unwrap_or_default(),
            description,
            url,
            metadata: None,
            skills: job
                .skills
                .as_deref()
                .unwrap_or_default()
                .split([',', ';', '\n'])
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect(),
        });
        if listings.len() >= limit as usize {
            break;
        }
    }
    Ok(listings)
}

async fn read(response: Response, limit: u32) -> Result<Vec<Listing>, String> {
    let status = response.status();
    if !status.is_success() {
        return Err(match status.as_u16() {
            401 | 403 => TOKEN.to_owned(),
            402 => "Проверьте баланс и тариф в Apify. / Check your Apify balance and plan.".into(),
            _ => format!("Apify HTTP {}. {NETWORK}", status.as_u16()),
        });
    }
    let bytes = response_bytes(response)
        .await
        .map_err(|message| format!("{message} {NETWORK}"))?;
    listings(&bytes, limit)
}

#[tauri::command]
pub(crate) async fn linkedin_vacancies(
    input: String,
    token: String,
    limit: u32,
) -> Result<Vec<Listing>, String> {
    let response = request(&input, &token, limit)?
        .send()
        .await
        .map_err(|_| NETWORK)?;
    read(response, limit).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uses_one_capped_request_without_forwarding_tracking_or_credentials() {
        let req = request("https://de.linkedin.com/jobs/search/?keywords=Software+Engineer&geoId=123&f_WT=2&currentJobId=111&trk=private","test-token",10).unwrap().build().unwrap();
        let query: std::collections::HashMap<_, _> = req.url().query_pairs().collect();
        assert_eq!(req.url().as_str().split('?').next(), Some(ENDPOINT));
        assert_eq!(req.method(), reqwest::Method::POST);
        assert!(!req.url().as_str().contains("test-token"));
        assert!(req.headers()["authorization"].is_sensitive());
        assert_eq!(query["maxTotalChargeUsd"], "1");
        assert_eq!(query["restartOnError"], "false");
        assert_eq!(query["limit"], "10");
        let body: Value = serde_json::from_slice(req.body().unwrap().as_bytes().unwrap()).unwrap();
        assert_eq!(
            body,
            json!({"keywords":"Software Engineer","geoId":123,"contractType":"2","maxRecords":10,"extractCompanyData":false})
        );
        assert_eq!(
            search("Rust developer", 1).unwrap()["keywords"],
            "Rust developer"
        );
    }

    #[test]
    fn rejects_invalid_requests_before_starting_a_paid_run() {
        for input in [
            "",
            "https://example.org/jobs/search/?keywords=dev",
            "https://www.linkedin.com/in/person",
            "https://u:p@www.linkedin.com/jobs/search/?keywords=dev",
            "https://linkedin.com/jobs/search/?location=Paris",
            "https://linkedin.com/jobs/search/?keywords=dev&f_AL=true",
        ] {
            assert!(search(input, 10).is_err(), "{input}");
        }
        assert!(request("dev", "bad\nkey", 10).is_err());
        assert!(request("dev", "test-token", 101).is_err());
    }

    #[tokio::test]
    async fn maps_sync_dataset_response_and_rejects_errors_without_leaking_the_body() {
        use tauri::http::Response as Raw;
        let rows = json!([
            {"url":"https://www.linkedin.com/jobs/view/demo-123?trk=example","title":"Demo hiring Engineer in Paris | LinkedIn","shortTitle":"Engineer","skills":"Rust, SQL","company":{"name":"Demo"},"description":"Build&lt;br&gt;tools", "jobPoster":{"name":"ignored"}},
            {"url":"https://www.linkedin.com/jobs/view/123","title":"Duplicate"},
            {"url":"https://www.linkedin.com/jobs/view/456","title":"Designer","description":"Design","company":null}
        ]);
        let result = read(Raw::new(rows.to_string()).into(), 10).await.unwrap();
        assert_eq!(result.len(), 2);
        assert_eq!(result[0].url, "https://www.linkedin.com/jobs/view/123");
        assert_eq!(result[0].company, "Demo");
        assert_eq!(
            result[0].description.split_whitespace().collect::<Vec<_>>(),
            ["Build", "tools"]
        );
        assert_eq!(result[0].title, "Engineer");
        assert_eq!(result[0].skills, ["Rust", "SQL"]);
        assert!(result[1].skills.is_empty());
        for status in [307, 401, 402, 429, 500] {
            let response = Raw::builder()
                .status(status)
                .body("secret-response")
                .unwrap();
            assert!(
                !read(response.into(), 1)
                    .await
                    .unwrap_err()
                    .contains("secret-response")
            );
        }
        assert!(listings(br#"[{"url":"https://example.org","title":"Wrong"}]"#, 1).is_err());
    }
}
