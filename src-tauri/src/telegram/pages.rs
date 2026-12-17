//! Read a single public vacancy. Never open a browser, submit a form or follow links from the page.
use crate::{
    boards::{Listing, job_listing, network, visit_job_postings},
    catalog_identity, job_boards, source_requests,
};
use dom_query::Document;
use reqwest::{StatusCode, Url, header};
use std::time::Duration;
use tauri::AppHandle;

const PAGE_LIMIT: usize = 3 * 1024 * 1024;
const TIME_LIMIT: Duration = Duration::from_secs(10);

fn source(host: &str) -> Option<&'static source_requests::Source> {
    use source_requests::*;
    Some(match host {
        "talanto.work" => &TALANTO,
        "hh.ru" | "hh.kz" | "rabota.by" => &HH,
        "geekjob.ru" | "www.geekjob.ru" => &GEEKJOB,
        "getmatch.ru" | "www.getmatch.ru" => &GETMATCH,
        "jobs.lever.co" | "jobs.eu.lever.co" => &LEVER,
        "jobs.ashbyhq.com" => &ASHBY,
        "boards.greenhouse.io" | "job-boards.greenhouse.io" | "job-boards.eu.greenhouse.io" => {
            &GREENHOUSE
        }
        _ => return None,
    })
}

pub(super) async fn fetch(url: &Url, app: &AppHandle) -> Option<Listing> {
    let bytes = tokio::time::timeout(TIME_LIMIT, download(url, app))
        .await
        .ok()??;
    parse(url, &bytes)
}

async fn download(url: &Url, app: &AppHandle) -> Option<Vec<u8>> {
    network::public_url(url.as_str()).ok()?;
    let host = url.domain()?;
    if !host.contains('.')
        || host.ends_with('.')
        || host == "linkedin.com"
        || host.ends_with(".linkedin.com")
    {
        return None;
    }
    let permit = match source(host) {
        Some(rate) => Some(rate.acquire().await.ok()?),
        None => None,
    };
    // Public client checks every DNS answer and pins the validated addresses.
    // It has neither automatic redirects nor a proxy, cookie jar or account credentials.
    let client = network::public_client(url)
        .await
        .ok()?
        .retry(reqwest::retry::never())
        .build()
        .ok()?;
    let response = client.get(url.clone()).send().await.ok()?;
    if let Some(permit) = permit {
        permit.check(&response, app).ok()?;
    }
    if !html_response(
        response.status(),
        response
            .headers()
            .get(header::CONTENT_TYPE)?
            .to_str()
            .ok()?,
        response.headers().contains_key(header::CONTENT_DISPOSITION),
    ) {
        return None;
    }
    network::bounded_bytes(response, PAGE_LIMIT).await.ok()
}

fn html_response(status: StatusCode, content_type: &str, disposition: bool) -> bool {
    let mime = content_type.split(';').next().unwrap_or_default().trim();
    status == StatusCode::OK
        && !disposition
        && (mime.eq_ignore_ascii_case("text/html")
            || mime.eq_ignore_ascii_case("application/xhtml+xml"))
}

pub(crate) fn parse(url: &Url, bytes: &[u8]) -> Option<Listing> {
    if url.domain() == Some("talanto.work") {
        // Check the requested UUID, is_active and is_locked. Never fall back to
        // arbitrary markup on an unavailable card with similar jobs below it.
        return job_boards::talanto_posting(url, bytes);
    }
    let doc = Document::from(std::str::from_utf8(bytes).ok()?);
    let mut count = 0;
    let mut listing = None;
    visit_job_postings(&doc, |row| {
        count += 1;
        if count > 1 {
            return false;
        }
        let mut job = job_listing(url, row);
        // A recommendation for another vacancy can be the only marked-up job.
        // Never use the page's own URL as a new destination or application link.
        if let Some(address) = row.get("url").or_else(|| row.get("@id")) {
            let reference = address.as_str().unwrap_or_default().trim();
            let key = url.join(reference).ok().and_then(|mut link| {
                link.set_fragment(None);
                catalog_identity::url_key(link.as_str())
            });
            if reference.is_empty()
                || key.is_none()
                || key != catalog_identity::url_key(url.as_str())
            {
                return true;
            }
        }
        job.url = url.as_str().into();
        job.skills.retain(|s| !s.trim().is_empty());
        if !job.title.is_empty() && !job.description.is_empty() {
            listing = Some(job);
        }
        true
    });
    match count {
        0 => visible_listing(url, &doc),
        1 => listing,
        _ => None,
    }
}

fn visible_listing(url: &Url, doc: &Document) -> Option<Listing> {
    doc.select("script, style, template, noscript, iframe, nav, footer, aside, form, button, [hidden], [aria-hidden='true']").remove();
    let title = doc.select("h1");
    if title.length() != 1 {
        return None;
    }
    let title = title.formatted_text().trim().to_owned();
    let body = doc.select("[data-qa='vacancy-description'], .vacancy-description, .job-description, #job-description, #job-details, [itemprop='description']:not(meta)");
    let description = match body.length() {
        1 => body.formatted_text(),
        0 => {
            // A bare main element alone could be an employer profile, a login
            // page or a search result. Require a job-specific section heading.
            let main = doc.select("main");
            if main.length() != 1
                || !main.select("h2, h3, strong").iter().any(|h| {
                    let text = h.text().trim().trim_end_matches(':').to_lowercase();
                    matches!(
                        text.as_str(),
                        "requirements"
                            | "responsibilities"
                            | "qualifications"
                            | "what you'll do"
                            | "требования"
                            | "обязанности"
                            | "задачи"
                            | "чем предстоит заниматься"
                            | "requisitos"
                            | "responsabilidades"
                    )
                })
            {
                return None;
            }
            main.formatted_text()
        }
        _ => return None,
    };
    let description = description.trim();
    if title.is_empty() || description.is_empty() || title == description {
        return None;
    }
    Some(Listing {
        title,
        company: String::new(),
        description: description.into(),
        skills: vec![],
        url: url.as_str().into(),
        application_url: None,
        published_at: None,
        metadata: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn employer(html: &str) -> Option<Listing> {
        parse(
            &Url::parse("https://example.org/jobs/42").unwrap(),
            html.as_bytes(),
        )
    }

    #[test]
    fn accept_only_complete_html_pages_without_download_headers() {
        assert!(html_response(
            StatusCode::OK,
            "Text/HTML; charset=UTF-8",
            false
        ));
        assert!(!html_response(StatusCode::FOUND, "text/html", false));
        assert!(!html_response(StatusCode::OK, "application/pdf", false));
        assert!(!html_response(StatusCode::OK, "text/html", true));
    }

    #[test]
    fn one_structured_job_keeps_its_public_source_and_no_application_target() {
        let listing = employer(r#"<script type="application/ld+json">
            {"@graph":[{"@type":"Organization"},{"@type":"JobPosting","url":"/jobs/42?utm_source=feed",
             "title":"PHP Engineer","hiringOrganization":{"name":"Example"},
             "skills":"PHP, SQL, ", "description":"<p>Maintain APIs &amp; libraries</p><style>hidden</style><div hidden>hidden</div>"}]}
            </script><form action="https://wrong.example">Send</form>"#).unwrap();
        assert_eq!(listing.title, "PHP Engineer");
        assert_eq!(listing.company, "Example");
        assert_eq!(listing.skills, ["PHP", "SQL"]);
        assert_eq!(listing.description, "Maintain APIs & libraries");
        assert_eq!(listing.url, "https://example.org/jobs/42");
        assert!(listing.application_url.is_none());
    }

    #[test]
    fn ignore_other_jobs_catalogs_and_unrelated_employer_text() {
        for html in [
            r#"<script type="application/ld+json">{"@type":"JobPosting","url":"/jobs/43","title":"Other","description":"Unrelated"}</script><h1>Engineer</h1><div class="job-description">Fallback</div>"#,
            r#"<script type="application/ld+json">[{"@type":"JobPosting","title":"First","description":"First role"},{"@type":"JobPosting","title":"Second","description":"Second role"}]</script>"#,
            r#"<main><h1>Example company</h1>About us<h2>Jobs</h2>Find jobs here</main>"#,
            r#"<h1>Our jobs</h1><div class="job-description">One</div><div class="job-description">Two</div>"#,
            r#"<h1>Job</h1><div class="job-description" hidden>Hidden</div>"#,
        ] {
            assert!(employer(html).is_none(), "{html}");
        }
    }

    #[test]
    fn read_only_the_visible_single_job_body() {
        let job = employer(
            r#"
            <h1>PHP Engineer</h1><nav>Subscribe</nav>
            <div class="job-description"><script>script</script><div aria-hidden="true">hidden</div>
            <p>PHP &amp; SQL</p><form>Send</form><aside>Related vacancies</aside></div>"#,
        )
        .unwrap();
        assert_eq!(job.description, "PHP & SQL");
        let job =
            employer("<main><h1>Разработчик</h1><h2>Требования</h2><p>Rust</p></main>").unwrap();
        assert!(job.description.contains("Rust"));
    }

    #[test]
    fn talanto_uses_the_exact_active_card_even_if_recommendations_are_present() {
        let id = "11111111-1111-4111-8111-111111111111";
        let url = Url::parse(&format!("https://talanto.work/jobs/{id}")).unwrap();
        let page = |actual_id: &str, locked: bool| {
            let record = json!({"initialJob":{"id":actual_id, "is_locked":locked, "is_active":true,
                "title":"PHP Engineer","company":"Example","description":"<p>Maintain APIs</p>"}});
            let flight = json!([1, format!("1:{record}\n")]);
            let html = format!(
                r#"<script>self.__next_f.push({flight})</script>
                <h1>Similar Jobs</h1><div class="job-description">Other job</div>"#
            );
            parse(&url, html.as_bytes())
        };
        assert_eq!(page(id, false).unwrap().description, "Maintain APIs");
        assert!(page(id, true).is_none());
        assert!(page("22222222-1111-4111-8111-111111111111", false).is_none());
    }
}
