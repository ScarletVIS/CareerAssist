mod feed;
mod network;

pub(crate) use crate::store::intake::Draft as Listing;
pub(crate) use feed::job_postings;
pub(crate) use network::{get, response_bytes};
use reqwest::Url;
use serde::Deserialize;
use serde_json::Value;

const INVALID: &str =
    "Проверьте ссылку выбранного источника. / Check the URL for the selected source.";
const FORMAT: &str = "Не удалось прочитать вакансии из ответа источника. / Could not read vacancies from the source response.";

#[derive(Clone, Copy, Deserialize)]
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

pub(crate) fn plain(html: &str) -> String {
    let doc = dom_query::Document::fragment(html);
    doc.select("script, style").remove();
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

fn listings(
    provider: Provider,
    board: &Board,
    bytes: &[u8],
    filter: &str,
    limit: usize,
) -> Result<Vec<Listing>, String> {
    let body: Value = serde_json::from_slice(bytes).map_err(|_| FORMAT)?;
    let rows = match provider {
        Provider::Lever => body.as_array(),
        _ => body["jobs"].as_array(),
    }
    .ok_or(FORMAT)?;
    let mut result = Vec::new();
    for row in rows {
        let (title, link) = match provider {
            Provider::Ashby if row["isListed"] == true => {
                (field(row, "title"), field(row, "jobUrl"))
            }
            Provider::Greenhouse => (field(row, "title"), field(row, "absolute_url")),
            Provider::Lever => (field(row, "text"), field(row, "hostedUrl")),
            _ => continue,
        };
        if !title.to_lowercase().contains(filter) || title.is_empty() || link.is_empty() {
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
        let description = match provider {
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
        result.push(Listing {
            title: title.into(),
            url: link.into(),
            company: board.company.clone(),
            description,
            skills: vec![],
            metadata: None,
        });
        if result.len() == limit {
            break;
        }
    }
    Ok(result)
}

#[tauri::command]
pub(crate) async fn board_vacancies(
    provider: Provider,
    input: String,
    filter: String,
    limit: u32,
) -> Result<Vec<Listing>, String> {
    if !(1..=100).contains(&limit) {
        return Err("Выберите от 1 до 100 вакансий. / Select 1 to 100 vacancies.".into());
    }
    let filter = filter.trim().to_lowercase();
    if matches!(provider, Provider::Custom) {
        let source = network::public_url(&input)?;
        let bytes = get(source.as_str()).await?;
        return feed::read(&source, &bytes, &filter, limit as usize);
    }
    let board = board(provider, &input)?;
    let bytes = get(&board.endpoint).await?;
    listings(provider, &board, &bytes, &filter, limit as usize)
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
                r#"{"jobs":[{"title":"Hidden","isListed":false},{"title":"Rust","descriptionPlain":"Work here","isListed":true,"jobUrl":"https://jobs.ashbyhq.com/Example/b"}]}"#,
            ),
            (
                Provider::Lever,
                "https://jobs.eu.lever.co/Example/b",
                r#"[{"id":"b","text":"Rust","hostedUrl":"https://jobs.eu.lever.co/Example/b","lists":[{"text":"About","content":"<li>Work here</li>"}]}]"#,
            ),
            (
                Provider::Greenhouse,
                "https://job-boards.greenhouse.io/Example/jobs/42",
                r#"{"jobs":[{"id":42,"title":"Rust","absolute_url":"https://jobs.example.org/rust","content":"&lt;p&gt;Work here&lt;/p&gt;"}]}"#,
            ),
        ];
        for (provider, input, response) in cases {
            let source = board(provider, input).unwrap();
            let jobs = listings(provider, &source, response.as_bytes(), "rust", 1).unwrap();
            assert_eq!(jobs.len(), 1);
            assert!(jobs[0].description.contains("Work here"));
            assert!(!jobs[0].description.contains('<'));
            assert_eq!(jobs[0].title, "Rust");
            assert!(
                listings(provider, &source, response.as_bytes(), "other", 1)
                    .unwrap()
                    .is_empty()
            );
        }
        assert!(board(Provider::Lever, "https://jobs.lever.co.example.test/acme").is_err());
    }

    #[test]
    fn custom_feeds_and_link_identity() {
        let base = Url::parse("https://work.example/jobs").unwrap();
        let rss = r#"<rss xmlns:media="http://search.yahoo.com/mrss/"><channel><item><title>Rust</title><media:content url="/logo.png"/><link>/one</link><description><![CDATA[<p>Build tools</p>]]></description></item></channel></rss>"#;
        let jobs = feed::read(&base, rss.as_bytes(), "", 10).unwrap();
        assert_eq!(
            (&jobs[0].description, &jobs[0].url),
            (
                &String::from("Build tools"),
                &String::from("https://work.example/one")
            )
        );
        let atom = r#"<feed xmlns="http://www.w3.org/2005/Atom"><entry><title>Role</title><link rel="self" href="/atom"/><link href="/role"/><summary>Details</summary></entry></feed>"#;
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
