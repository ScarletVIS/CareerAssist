use super::*;
use crate::boards::{job_listing, visit_job_postings};
use serde_json::Value;

fn employment_type(value: &str) -> Option<&'static str> {
    match value.trim().to_lowercase().as_str() {
        "full-time" | "full_time" | "полная занятость" | "полный рабочий день" => {
            Some("fullTime")
        }
        "part-time" | "part_time" | "частичная занятость" | "неполный рабочий день" => {
            Some("partTime")
        }
        "internship" | "intern" | "стажировка" => Some("internship"),
        _ => None,
    }
}

pub(super) fn metadata(location: &str, employment: Option<&str>) -> Option<Metadata> {
    let employment_type = employment.and_then(employment_type);
    (!location.is_empty() || employment_type.is_some()).then(|| Metadata {
        location: location.into(),
        employment_type: employment_type.map(String::from),
        ..Default::default()
    })
}

fn values(value: &Value) -> &[Value] {
    value
        .as_array()
        .map_or_else(|| std::slice::from_ref(value), Vec::as_slice)
}

fn structured_metadata(row: &Value) -> Option<Metadata> {
    let mut locations = Vec::new();
    for place in values(&row["jobLocation"]).iter().take(50) {
        let address = &place["address"];
        let country = &address["addressCountry"];
        let location = if let Some(name) = address.as_str().or_else(|| place.as_str()) {
            name.trim().to_owned()
        } else {
            let mut parts = vec![];
            for part in [
                address["addressLocality"].as_str(),
                address["addressRegion"].as_str(),
                country.as_str().or_else(|| country["name"].as_str()),
            ]
            .into_iter()
            .flatten()
            .map(str::trim)
            {
                if !part.is_empty() && !parts.contains(&part) {
                    parts.push(part);
                }
            }
            parts.join(", ")
        };
        if !location.is_empty() && !locations.contains(&location) {
            locations.push(location);
        }
    }
    let employment = values(&row["employmentType"])
        .iter()
        .filter_map(Value::as_str)
        .find(|value| employment_type(value).is_some());
    let mut details = metadata(&locations.join("; "), employment);
    if row["jobLocationType"] == "TELECOMMUTE" {
        details.get_or_insert_default().work_format = "remote".into();
    }
    details
}

// A lone posting without a URL can describe the requested detail page, never
// a search page. Explicit URLs must identify a public LinkedIn job.
pub(super) fn structured_postings(url: &Url, doc: &Document) -> Vec<Listing> {
    let mut jobs = vec![];
    let mut anonymous = None;
    let mut count = 0;
    visit_job_postings(doc, |row| {
        count += 1;
        let address = row.get("url").or_else(|| row.get("@id"));
        let explicit = address
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|href| !href.is_empty() && !href.starts_with(['?', '#']))
            .and_then(|href| url.join(href).ok());
        let id = match address {
            Some(_) => explicit.as_ref().and_then(job_id),
            None if count == 1 => job_id(url),
            None => None,
        };
        if let Some(id) = id {
            let mut job = job_listing(url, row);
            job.url = canonical_posting(id);
            job.metadata = structured_metadata(row);
            job.skills.retain(|skill| !skill.trim().is_empty());
            if address.is_none() {
                anonymous = Some(job);
            } else {
                jobs.push(job);
            }
        }
        count < 200
    });
    if count == 1 {
        jobs.extend(anonymous);
    }
    jobs
}

fn description(doc: &Document) -> String {
    for selector in [
        ".description__text .show-more-less-html__markup",
        ".jobs-description-content__text",
        "#job-details",
        "[itemprop='description']:not(meta)",
        ".show-more-less-html__markup",
    ] {
        let matches = doc.select(selector);
        if matches.length() == 1 {
            let text = plain(&matches.html());
            if !text.is_empty() {
                return text;
            }
        }
    }
    String::new()
}

pub(super) fn read_posting(url: &Url, bytes: &[u8]) -> Result<Option<Listing>, LoadError> {
    let (Some(id), Ok(html)) = (job_id(url), std::str::from_utf8(bytes)) else {
        return Ok(None);
    };
    let doc = Document::from(html);
    if site_alerts::has_captcha(&doc) {
        return Err(LoadError::Captcha(None));
    }
    if access_wall(&doc) {
        return Err(LoadError::Access);
    }
    for href in [
        doc.select("link[rel='canonical']").attr("href"),
        doc.select("meta[property='og:url']").attr("content"),
    ]
    .into_iter()
    .flatten()
    {
        if let Ok(address) = url.join(&href)
            && job_id(&address).is_some_and(|found| found != id)
        {
            return Ok(None);
        }
    }

    // Guest fragments can expose their ID only as a JSON string in an HTML comment.
    let marker = doc.select("code#decoratedJobPostingId").html();
    if let Some((_, comment)) = marker.split_once("<!--")
        && let Some((value, _)) = comment.split_once("-->")
        && let Ok(found) = serde_json::from_str::<String>(value)
        && found != id
    {
        return Ok(None);
    }

    doc.select(".job-search-card, .similar-jobs, .jobs-company, .company-description")
        .remove();
    let title = doc
        .select_single(
            ".top-card-layout__title, .topcard__title,
             .job-details-jobs-unified-top-card__job-title, h1[itemprop='title']",
        )
        .formatted_text();
    let company = doc
        .select_single(
            ".topcard__org-name-link, .job-details-jobs-unified-top-card__company-name,
             [itemprop='hiringOrganization'] [itemprop='name']",
        )
        .formatted_text();
    let location = doc
        .select_single(
            ".topcard__flavor--bullet:not(.topcard__flavor--metadata),
             .job-details-jobs-unified-top-card__primary-description-container .tvm__text",
        )
        .formatted_text();
    let employment = doc
        .select(".description__job-criteria-item")
        .iter()
        .find_map(|item| {
            let label = item
                .select(".description__job-criteria-subheader")
                .formatted_text();
            matches!(
                label.trim().to_lowercase().as_str(),
                "employment type" | "тип занятости"
            )
            .then(|| {
                item.select(".description__job-criteria-text")
                    .formatted_text()
            })
        });
    let mut posting = Listing {
        title: title.trim().into(),
        company: company.trim().into(),
        description: description(&doc),
        skills: vec![],
        url: canonical_posting(id),
        application_url: None,
        published_at: [
            doc.select(
                ".top-card-layout time[datetime], .posted-time-ago__text[datetime],
                 time[itemprop='datePosted']",
            )
            .attr("datetime"),
            doc.select("meta[itemprop='datePosted']").attr("content"),
        ]
        .into_iter()
        .flatten()
        .find_map(|date| crate::store::publications::date(&date)),
        metadata: metadata(location.trim(), employment.as_deref()),
    };
    for data in structured_postings(url, &doc) {
        if data.url == posting.url {
            apply_details(&mut posting, data);
        }
    }
    let has_fields = !posting.title.is_empty()
        || !posting.company.is_empty()
        || !posting.description.is_empty()
        || posting.published_at.is_some()
        || posting.metadata.is_some();
    Ok(has_fields.then_some(posting))
}

pub(super) async fn load_posting(
    url: &Url,
    require_title: bool,
    fetch: &mut impl AsyncFnMut(Url) -> Result<Vec<u8>, LoadError>,
) -> Result<Option<Listing>, LoadError> {
    let primary = match fetch(url.clone()).await {
        Ok(bytes) => read_posting(url, &bytes)?,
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
    let secondary = read_posting(url, &bytes)?;
    let combined = match (primary, secondary) {
        (Some(mut posting), Some(other)) => {
            apply_details(&mut posting, other);
            Some(posting)
        }
        (primary, secondary) => primary.or(secondary),
    };
    Ok(combined.filter(complete))
}

pub(super) fn apply_details(card: &mut Listing, posting: Listing) {
    if card.title.is_empty() {
        card.title = posting.title;
    }
    if card.company.is_empty() {
        card.company = posting.company;
    }
    if card.description.is_empty() {
        card.description = posting.description;
    }
    if card.skills.is_empty() {
        card.skills = posting.skills;
    }
    if card.published_at.is_none() {
        card.published_at = posting.published_at;
    }
    if let Some(details) = posting.metadata {
        let current = card.metadata.get_or_insert_default();
        if current.location.is_empty() {
            current.location = details.location;
        }
        if current.employment_type.is_none() {
            current.employment_type = details.employment_type;
        }
        if current.work_format.is_empty() {
            current.work_format = details.work_format;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn posting() -> Url {
        Url::parse("https://www.linkedin.com/jobs/view/123").unwrap()
    }

    #[tokio::test]
    async fn access_wall_stops_before_requesting_the_guest_fragment() {
        let result = load_posting(&posting(), true, &mut async |request: Url| {
            assert_eq!(request, posting());
            Ok(br#"<meta name="pageKey" content="authwall">"#.to_vec())
        })
        .await;
        assert_eq!(result, Err(LoadError::Access));
    }

    #[test]
    fn matches_the_requested_job_in_a_graph_and_combines_fields() {
        let html = r#"
            <h1 itemprop="title">Engineer</h1>
            <script type="application/ld+json">
            {"@graph":[
                {"@type":"JobPosting","url":"/jobs/view/999","title":"Other","description":"Wrong"},
                {"@type":"JobPosting","title":"Ambiguous","description":"Wrong"},
                {"@type":"JobPosting","url":"https://de.linkedin.com/jobs/view/dev-123?trk=x",
                 "hiringOrganization":{"name":"Example"},"skills":"Rust, , SQL",
                 "jobLocation":[{"address":{"addressLocality":"Berlin","addressRegion":"Berlin",
                       "addressCountry":{"name":"Germany"}}},{"address":"Paris"}],
                 "datePosted":"2026-12-05T13:00:00Z", "employmentType":["FULL_TIME"],
                 "jobLocationType":"TELECOMMUTE","description":"<p>Build &amp; test.</p>"}
            ]}</script>"#;
        let job = read_posting(&posting(), html.as_bytes()).unwrap().unwrap();
        assert_eq!(job.title, "Engineer");
        assert_eq!(job.company, "Example");
        assert_eq!(job.description, "Build & test.");
        assert_eq!(job.published_at.as_deref(), Some("2026-12-05"));
        assert_eq!(job.skills, ["Rust", "SQL"]);
        let details = job.metadata.unwrap();
        assert_eq!(details.location, "Berlin, Germany; Paris");
        assert_eq!(details.employment_type.as_deref(), Some("fullTime"));
        assert_eq!(details.work_format, "remote");
    }

    #[tokio::test]
    async fn keeps_location_separate_from_applicants_and_merges_guest_employment() {
        let job = load_posting(&posting(), true, &mut async |request: Url| {
            let html = match request.path() {
                "/jobs/view/123" => r#"
                    <h1 class="topcard__title">Developer</h1>
                    <span class="topcard__flavor topcard__flavor--bullet">Paris</span>
                    <figure class="topcard__flavor--metadata topcard__flavor--bullet">42 applicants</figure>
                    <section class="similar-jobs"><div class="show-more-less-html__markup">Other job</div></section>
                    <meta itemprop="datePosted" content="2026-12-01">"#,
                "/jobs-guest/jobs/api/jobPosting/123" => r#"
                    <code id="decoratedJobPostingId"><!--"123"--></code>
                    <section class="description__text"><div class="show-more-less-html__markup">Test software</div></section>
                    <div class="show-more-less-html__markup">Company profile</div>
                    <li class="description__job-criteria-item">
                      <h3 class="description__job-criteria-subheader">Тип занятости</h3>
                      <span class="description__job-criteria-text">Частичная занятость</span>
                    </li>"#,
                _ => panic!("unexpected request"),
            };
            Ok(html.as_bytes().to_vec())
        }).await.unwrap().unwrap();
        assert_eq!(job.title, "Developer");
        assert_eq!(job.description, "Test software");
        assert_eq!(job.published_at.as_deref(), Some("2026-12-01"));
        let details = job.metadata.unwrap();
        assert_eq!(details.location, "Paris");
        assert_eq!(details.employment_type.as_deref(), Some("partTime"));
    }

    #[test]
    fn rejects_a_different_posting_and_unrelated_json_ld() {
        for marker in [
            r#"<link rel="canonical" href="/jobs/view/other-456">"#,
            r#"<meta property="og:url" content="https://de.linkedin.com/jobs/view/456">"#,
            r#"<code id="decoratedJobPostingId"><!--"456"--></code>"#,
        ] {
            let html = format!("{marker}<div id='job-details'>Do not import</div>");
            assert!(read_posting(&posting(), html.as_bytes()).unwrap().is_none());
        }
        for href in ["https://example.com/jobs/view/123", "/jobs/view/456", ""] {
            let html = format!(
                r#"<script type="application/ld+json">
                {{"@type":"JobPosting","url":"{href}","title":"Other","description":"Other"}}
                </script>"#
            );
            assert!(read_posting(&posting(), html.as_bytes()).unwrap().is_none());
        }
    }
}
