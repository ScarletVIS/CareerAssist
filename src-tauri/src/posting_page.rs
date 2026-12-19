//! Read a single public vacancy. Never open a browser, submit a form or follow links from the page.
use crate::{
    boards::{Listing, job_listing, network, visit_job_postings},
    catalog_identity, job_boards,
    search_limits::Queues,
    source_requests,
};
use dom_query::Document;
use reqwest::{StatusCode, Url, header};
use std::time::Duration;
use tauri::AppHandle;

const PAGE_LIMIT: usize = 3 * 1024 * 1024;
const TIME_LIMIT: Duration = Duration::from_secs(10);

const UNREADABLE: &str = "Не удалось выделить одну вакансию. Проверьте ссылку или вставьте текст объявления. / Could not identify a single vacancy. Check the URL or paste the vacancy text.";

fn source(host: &str) -> Option<&'static source_requests::Source> {
    use source_requests::*;
    Some(match host {
        "talanto.work" => &TALANTO,
        "himalayas.app" => &HIMALAYAS,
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

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Origin {
    Telegram,
    Company,
}

#[tauri::command]
pub(crate) async fn company_vacancy(
    app: AppHandle,
    queues: tauri::State<'_, Queues>,
    input: String,
) -> Result<Listing, String> {
    let url = network::public_url(&input)?;
    let _permit = queues.external_fetch(true).await;
    fetch(&url, &app, Origin::Company).await
}

pub(crate) async fn fetch(url: &Url, app: &AppHandle, origin: Origin) -> Result<Listing, String> {
    let bytes = tokio::time::timeout(TIME_LIMIT, download(url, app))
        .await
        .map_err(|_| network::CONNECT)??;
    parse(url, &bytes, origin).ok_or_else(|| UNREADABLE.into())
}

async fn download(url: &Url, app: &AppHandle) -> Result<Vec<u8>, String> {
    network::public_url(url.as_str())?;
    let host = url.domain().ok_or(UNREADABLE)?;
    if !host.contains('.')
        || host.ends_with('.')
        || host == "linkedin.com"
        || host.ends_with(".linkedin.com")
    {
        return Err(UNREADABLE.into());
    }
    let permit = match source(host) {
        Some(rate) => Some(rate.acquire().await?),
        None => None,
    };
    // Public client checks every DNS answer and pins the validated addresses.
    // It has neither automatic redirects nor a proxy, cookie jar or account credentials.
    let client = network::public_client(url)
        .await?
        .retry(reqwest::retry::never())
        .build()
        .map_err(|_| network::CONNECT)?;
    let response = client
        .get(url.clone())
        .send()
        .await
        .map_err(|_| network::CONNECT)?;
    if let Some(permit) = permit {
        permit.check(&response, app)?;
    }
    if !html_response(
        response.status(),
        response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default(),
        response.headers().contains_key(header::CONTENT_DISPOSITION),
    ) {
        return Err("Нужна прямая ссылка на открытую HTML-страницу вакансии. / Enter a direct link to the public vacancy HTML page.".into());
    }
    network::bounded_bytes(response, PAGE_LIMIT).await
}

fn html_response(status: StatusCode, content_type: &str, disposition: bool) -> bool {
    let mime = content_type.split(';').next().unwrap_or_default().trim();
    status == StatusCode::OK
        && !disposition
        && (mime.eq_ignore_ascii_case("text/html")
            || mime.eq_ignore_ascii_case("application/xhtml+xml"))
}

fn same_page(url: &Url, reference: &str, origin: Origin) -> bool {
    let Ok(mut link) = url.join(reference) else {
        return false;
    };
    if reference.is_empty() {
        return false;
    }
    link.set_fragment(None);
    let mut page = url.clone();
    if origin == Origin::Company {
        // A direct link can point to the application section of a single posting.
        page.set_fragment(None);
        if link == page {
            return true;
        }
    }
    let key = catalog_identity::url_key(link.as_str());
    key.is_some() && key == catalog_identity::url_key(page.as_str())
}

pub(crate) fn parse(url: &Url, bytes: &[u8], origin: Origin) -> Option<Listing> {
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
        // A recommendation for another vacancy can be the only marked-up job.
        // Never use the page's own URL as a new destination or application link.
        if let Some(address) = row.get("url").or_else(|| row.get("@id"))
            && !same_page(url, address.as_str().unwrap_or_default().trim(), origin)
        {
            return true;
        }
        let mut job = job_listing(url, row);
        job.url = url.as_str().into();
        job.skills.retain(|s| !s.trim().is_empty());
        if !job.title.is_empty() && !job.description.is_empty() {
            listing = Some(job);
        }
        true
    });
    match count {
        0 => visible_listing(url, &doc, origin),
        1 => listing,
        _ => None,
    }
}

fn visible_listing(url: &Url, doc: &Document, origin: Origin) -> Option<Listing> {
    doc.select("script, style, template, noscript, iframe, nav, footer, aside, form, button, [hidden], [aria-hidden='true']").remove();
    let manual = origin == Origin::Company;
    if manual {
        doc.select(".t-tildalabel, .t-btn, [role='navigation'], [role='button']")
            .remove();
        if doc.select("article").length() > 1 {
            return None;
        }
    }
    let heading = doc.select("h1");
    let title = match heading.length() {
        1 => heading.formatted_text().trim().to_owned(),
        0 if manual => doc
            .select("meta[property='og:title']")
            .attr("content")
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| doc.select("title").text().trim().to_owned()),
        _ => return None,
    };
    let body = doc.select("[data-qa='vacancy-description'], .vacancy-description, .job-description, #job-description, #job-details, [itemprop='description']:not(meta)");
    let description = match body.length() {
        1 => body.formatted_text(),
        0 => {
            // Only an explicit import can use a standalone landing page. Telegram
            // enrichment still requires a single h1 and a dedicated main element.
            let mut main = doc.select("main");
            let mut headings = "h2, h3, strong";
            if manual {
                if main.length() == 0 {
                    main = doc.select("#allrecords, article");
                    if main.length() == 0 {
                        main = doc.select("body");
                    }
                }
                headings =
                    "h2, h3, h4, strong, b, [role='heading'], .t-card__title, .t-section__title";
            }
            if main.length() != 1
                || !main.select(headings).iter().any(|h| {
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
        company: if manual {
            doc.select("meta[property='og:site_name']")
                .attr("content")
                .map(|name| name.trim().to_owned())
                .unwrap_or_default()
        } else {
            String::new()
        },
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
            Origin::Telegram,
        )
    }

    #[test]
    fn standalone_company_page_keeps_its_sections_and_source_after_reopening() {
        let url = Url::parse("https://example.tilda.ws/backendtechlead").unwrap();
        let html = r#"<head><title>Careers</title>
            <meta property="og:title" content="Backend Tech Lead"></head>
            <body><div id="allrecords">
                <div class="t-title">Ищем <strong>Backend Tech Lead</strong> в команду Пример</div>
                <a class="t-btn" href="https://other.example">Apply</a>
                <div class="t-card__title">Требования:</div>
                <div class="t-card__descr"><ul><li>PHP и Laravel</li></ul></div>
                <div class="t-section__title">Что мы предлагаем:</div><p>Удалённая работа</p>
                <script>tracking</script><form>Subscribe</form><div hidden>Hidden</div>
            </div><div class="t-tildalabel">Site builder</div></body>"#;
        assert!(employer(html).is_none());
        let job = parse(&url, html.as_bytes(), Origin::Company).unwrap();
        assert_eq!(job.title, "Backend Tech Lead");
        assert_eq!(job.url, url.as_str());
        assert!(job.application_url.is_none());
        for part in [
            "команду Пример",
            "Требования:",
            "PHP и Laravel",
            "Удалённая работа",
        ] {
            assert!(job.description.contains(part), "{part}");
        }
        for noise in ["Apply", "Subscribe", "tracking", "Hidden", "Site builder"] {
            assert!(!job.description.contains(noise), "{noise}");
        }

        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("company.sqlite3");
        let mut db = crate::store::open(&file).unwrap();
        let saved = crate::store::intake::save(&mut db, &job).unwrap();
        assert!(!saved.existing);
        drop(db);
        let mut db = crate::store::open(&file).unwrap();
        let duplicate = crate::store::intake::save(&mut db, &job).unwrap();
        assert!(duplicate.existing);
        assert_eq!(duplicate.id, saved.id);
        let sources = crate::intake::sources(&db, saved.id).unwrap();
        assert_eq!(sources.len(), 1);
        assert_eq!(sources[0].url.as_deref(), Some(url.as_str()));
        assert_eq!(sources[0].description, job.description);
    }

    #[test]
    fn manual_import_matches_a_single_job_without_losing_the_original_anchor() {
        for path in ["/jobs/42", "/careers"] {
            let url = Url::parse(&format!("https://example.org{path}#apply")).unwrap();
            let html = format!(
                r#"<script type="application/ld+json">
                {{"@type":"JobPosting","url":"{path}","title":"Developer","description":"Build APIs."}}
                </script>"#
            );
            let job = parse(&url, html.as_bytes(), Origin::Company).unwrap();
            assert_eq!(job.url, url.as_str());
            assert_eq!(job.description, "Build APIs.");
        }
        let html = "<main><h1>Careers</h1><article><h2>Requirements</h2>Rust</article>
                    <article><h2>Requirements</h2>SQL</article></main>";
        let url = Url::parse("https://example.org/careers").unwrap();
        assert!(parse(&url, html.as_bytes(), Origin::Company).is_none());
    }

    #[test]
    fn company_page_can_use_the_document_title_and_site_name() {
        let url = Url::parse("https://careers.example/roles/42").unwrap();
        let html = br#"<title>Developer</title><meta property="og:site_name" content="Example">
            <article><h2>Responsibilities</h2><p>Design APIs.</p></article>"#;
        let job = parse(&url, html, Origin::Company).unwrap();
        assert_eq!(job.title, "Developer");
        assert_eq!(job.company, "Example");
        assert!(job.description.contains("Design APIs."));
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
            let url = Url::parse("https://example.org/jobs/42").unwrap();
            assert!(
                parse(&url, html.as_bytes(), Origin::Company).is_none(),
                "{html}"
            );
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
            parse(&url, html.as_bytes(), Origin::Telegram)
        };
        assert_eq!(page(id, false).unwrap().description, "Maintain APIs");
        assert!(page(id, true).is_none());
        assert!(page("22222222-1111-4111-8111-111111111111", false).is_none());
    }
}
