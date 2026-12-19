//! Public search and single-job API: https://himalayas.app/api
use super::*;
use crate::boards::plain;
use crate::store::intake::Metadata;
use careerassist::fit::RemoteScope;
use serde_json::Value;

const PROVIDER: Provider = Provider::Himalayas;
const FILTERS: &[&str] = &[
    "country",
    "worldwide",
    "exclude_worldwide",
    "ai_training",
    "languages",
    "seniority",
    "employment_type",
    "company",
    "timezone",
    "sort",
];

pub(crate) fn is_himalayas_card(url: &Url) -> bool {
    let slug = |s: &str| {
        !s.is_empty()
            && s.bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
    };
    url.scheme() == "https"
        && url.host_str() == Some(PROVIDER.host())
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && url
            .path()
            .trim_end_matches('/')
            .strip_prefix("/companies/")
            .and_then(|path| path.split_once("/jobs/"))
            .is_some_and(|(company, job)| slug(company) && slug(job))
}

fn canonical_card(url: &Url) -> Option<Url> {
    is_himalayas_card(url).then(|| PROVIDER.url(url.path().trim_end_matches('/')))
}

pub(super) fn target(url: &Url) -> Result<Target, String> {
    if let Some(card) = canonical_card(url) {
        return Ok(Target::Card(card));
    }
    if !matches!(
        url.path().trim_end_matches('/'),
        "/jobs" | "/jobs/api/search"
    ) {
        return Err(INVALID.into());
    }
    let mut catalog = Catalog::default();
    for (key, value) in url.query_pairs() {
        match key.as_ref() {
            "page" => catalog.first_page = page_number(&value)?,
            "q" => catalog.keywords = value.into_owned(),
            key if FILTERS.contains(&key) && !value.is_empty() => {
                catalog.params.push((key.into(), value.into_owned()));
            }
            _ => {}
        }
    }
    Ok(Target::Catalog(catalog))
}

pub(super) fn card_endpoint(card: &Url) -> Url {
    PROVIDER.url(&format!("/jobs/api{}", card.path()))
}

fn search_url(catalog: &Catalog, page: u32) -> Url {
    let mut url = PROVIDER.url("/jobs/api/search");
    if !catalog.keywords.is_empty() {
        url.query_pairs_mut().append_pair("q", &catalog.keywords);
    }
    url.query_pairs_mut().extend_pairs(&catalog.params);
    if !catalog.params.iter().any(|(key, _)| key == "sort") {
        url.query_pairs_mut().append_pair("sort", "recent");
    }
    url.query_pairs_mut().append_pair("page", &page.to_string());
    url
}

fn metadata(job: &Value) -> Metadata {
    let locations = job["locationRestrictions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect::<Vec<_>>();
    let location = locations.join("; ");
    // An empty country list alone does not rule out a time zone restriction.
    let remote_scope = if !locations.is_empty() {
        let scope = RemoteScope::Restricted {
            countries: vec![],
            cities: vec![],
            locations,
        };
        scope.validate().is_ok().then_some(scope)
    } else if job["locationRestrictions"]
        .as_array()
        .is_some_and(Vec::is_empty)
        && job["timezoneRestrictions"]
            .as_array()
            .is_some_and(Vec::is_empty)
    {
        Some(RemoteScope::Worldwide)
    } else {
        None
    };
    let mut details = Metadata {
        work_format: "remote".into(),
        location,
        remote_scope,
        employment_type: match job["employmentType"].as_str() {
            Some("Full Time") => Some("fullTime".into()),
            Some("Part Time") => Some("partTime".into()),
            Some("Intern") => Some("internship".into()),
            _ => None,
        },
        ..Default::default()
    };
    let amount = |field: &str| u32::try_from(job[field].as_u64()?).ok().filter(|n| *n > 0);
    let (min, max) = (amount("minSalary"), amount("maxSalary"));
    let period = match job["salaryPeriod"].as_str() {
        Some("annual") | None => "year",
        Some("monthly") => "month",
        Some("hourly") => "hour",
        _ => return details,
    };
    if let Some(currency) = job["currency"].as_str()
        && currency.len() == 3
        && currency.bytes().all(|b| b.is_ascii_uppercase())
        && (min.is_some() || max.is_some())
        && !min.zip(max).is_some_and(|(lo, hi)| lo > hi)
    {
        details.salary_min = min;
        details.salary = max;
        details.currency = currency.into();
        details.period = period.into();
        details.salary_basis_unknown = true;
    }
    details
}

fn invalid() -> FetchError {
    FetchError::Failed(FORMAT.into())
}

fn listing(job: &Value, now: i64) -> Result<Listing, FetchError> {
    if job["expiryDate"]
        .as_i64()
        .is_some_and(|expiry| expiry <= now)
    {
        return Err(FetchError::Missing);
    }
    let card = job["guid"]
        .as_str()
        .and_then(|s| Url::parse(s).ok())
        .and_then(|url| canonical_card(&url))
        .ok_or_else(invalid)?;
    let field = |key: &str| job[key].as_str().unwrap_or_default().trim();
    let title = field("title");
    let description = plain(field("description"));
    if title.is_empty() || description.is_empty() {
        return Err(invalid());
    }
    let application_url = job["applicationLink"]
        .as_str()
        .filter(|s| {
            Url::parse(s)
                .ok()
                .and_then(|url| canonical_card(&url))
                .as_ref()
                == Some(&card)
        })
        .map(String::from);
    Ok(Listing {
        title: title.into(),
        company: field("companyName").into(),
        description,
        url: card.into(),
        application_url,
        // pubDate is the last edit. Only record the first observation locally.
        published_at: None,
        // API categories include job families and industries, not required skills.
        skills: vec![],
        metadata: Some(metadata(job)),
    })
}

pub(super) fn read_card(url: &Url, bytes: &[u8]) -> Result<Listing, FetchError> {
    let data: Value = serde_json::from_slice(bytes).map_err(|_| invalid())?;
    let row = listing(&data["job"], crate::linkedin_searches::now())?;
    if row.url != url.as_str() {
        return Err(invalid());
    }
    Ok(row)
}

fn read_page(bytes: &[u8], now: i64) -> Result<Option<Vec<Listing>>, FetchError> {
    let data: Value = serde_json::from_slice(bytes).map_err(|_| invalid())?;
    let jobs = data["jobs"].as_array().ok_or_else(invalid)?;
    if jobs.is_empty() {
        return Ok(None);
    }
    let mut rows = Vec::new();
    let mut malformed = false;
    for job in jobs {
        match listing(job, now) {
            Ok(row) => rows.push(row),
            Err(FetchError::Missing) => {}
            Err(FetchError::Failed(_)) => malformed = true,
        }
    }
    if rows.is_empty() && malformed {
        return Err(invalid());
    }
    Ok(Some(rows))
}

pub(super) async fn search(
    source: &Source<'_>,
    catalog: Catalog,
    limit: usize,
    known: &HashSet<String>,
) -> Result<SearchResult, String> {
    let mut rows = Vec::with_capacity(limit);
    let mut seen = HashSet::new();
    // Search pages may be short and totalCount is approximate. Only an empty
    // page signals the end. Count known postings toward the scan limit.
    for page in (catalog.first_page..=1000).take(MAX_PAGES) {
        let result = source
            .get(&search_url(&catalog, page))
            .await
            .and_then(|body| read_page(&body, crate::linkedin_searches::now()));
        let batch = match result {
            Ok(Some(batch)) => batch,
            Ok(None) => break,
            Err(error) => return collect_rows(rows, Some(error)),
        };
        for row in batch {
            if seen.insert(row.url.clone()) {
                if !known.contains(&row.url) {
                    rows.push(row);
                }
                if seen.len() == limit {
                    return collect_rows(rows, None);
                }
            }
        }
    }
    collect_rows(rows, None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const CARD: &str = "https://himalayas.app/companies/example/jobs/platform-engineer";

    fn example() -> Value {
        json!({
            "guid": CARD,
            "title":" Platform engineer ",
            "companyName":"Example",
            "description":"<script>ignored()</script><p>Linux &amp; Rust</p>",
            "applicationLink":format!("{CARD}?utm_source=api"),
            "locationRestrictions":["Canada", "Japan"],
            "employmentType":"Full Time",
            "minSalary":90000, "maxSalary":130000, "currency":"USD", "salaryPeriod":"annual",
            "pubDate":1704067200, "expiryDate":4102444800i64
        })
    }

    #[test]
    fn himalayas_search_accepts_keywords_and_public_filters_only() {
        for input in [
            "",
            "https://himalayas.app/jobs",
            "https://himalayas.app/jobs/",
        ] {
            let catalog = catalog_target(PROVIDER, input, 5).unwrap();
            assert_eq!(
                search_url(&catalog, 1).as_str(),
                "https://himalayas.app/jobs/api/search?sort=recent&page=1"
            );
        }
        let catalog = catalog_target(PROVIDER, "C++ & Rust", 20).unwrap();
        assert_eq!(
            search_url(&catalog, 2).query(),
            Some("q=C%2B%2B+%26+Rust&sort=recent&page=2")
        );
        let catalog = catalog_target(
            PROVIDER,
            "https://himalayas.app/jobs?q=rust&country=CA&sort=relevant&page=3&token=secret#x",
            20,
        )
        .unwrap();
        assert_eq!(
            search_url(&catalog, catalog.first_page).query(),
            Some("q=rust&country=CA&sort=relevant&page=3")
        );
        assert!(validate_search(PROVIDER, CARD, 10).is_err());
        for url in [
            "https://himalayas.app/jobs?page=0",
            "https://himalayas.app.example/jobs",
            "https://user@himalayas.app/jobs",
            "https://himalayas.app/companies/example/jobs/a/b",
            "https://himalayas.app/jobs/rss",
            "http://himalayas.app/jobs",
        ] {
            assert!(super::super::target(PROVIDER, url, 20).is_err(), "{url}");
        }
    }

    #[test]
    fn himalayas_edits_do_not_count_as_reposts_or_duplicate_rss_imports() {
        use crate::store;
        let mut db = store::open(std::path::Path::new(":memory:")).unwrap();
        let mut job = example();
        let mut rss = listing(&job, 0).ok().unwrap();
        rss.url = format!("{CARD}?utm_source=rss");
        rss.title = "Old title".into();
        rss.description = "First draft".into();
        let id = store::intake::save(&mut db, &rss).unwrap().id;
        for update in [1704067200, 1705067200] {
            job["pubDate"] = json!(update);
            let row = listing(&job, 0).ok().unwrap();
            assert_eq!(store::intake::save(&mut db, &row).unwrap().id, id);
        }
        assert_eq!(
            store::publications::history(&db, Some(id)).unwrap().len(),
            1
        );
    }

    #[test]
    fn himalayas_card_and_search_share_a_checked_identity_and_metadata() {
        let Target::Card(url) =
            super::super::target(PROVIDER, &format!("{CARD}/?utm_source=rss#apply"), 1).unwrap()
        else {
            panic!()
        };
        assert_eq!(url.as_str(), CARD);
        assert_eq!(
            card_endpoint(&url).as_str(),
            "https://himalayas.app/jobs/api/companies/example/jobs/platform-engineer"
        );
        let row = read_card(&url, json!({"job":example()}).to_string().as_bytes())
            .ok()
            .unwrap();
        assert_eq!(row.url, CARD);
        assert_eq!(row.title, "Platform engineer");
        assert_eq!(row.description, "Linux & Rust");
        assert_eq!(row.application_url, Some(format!("{CARD}?utm_source=api")));
        assert!(row.published_at.is_none());
        let meta = row.metadata.as_ref().unwrap();
        assert_eq!(meta.work_format, "remote");
        assert_eq!(meta.location, "Canada; Japan");
        assert_eq!(meta.employment_type.as_deref(), Some("fullTime"));
        assert_eq!((meta.salary_min, meta.salary), (Some(90000), Some(130000)));
        assert_eq!(meta.period, "year");
        assert!(meta.salary_basis_unknown);
        let mut expired = example();
        expired["expiryDate"] = json!(1);
        let mut wrong = example();
        wrong["guid"] = json!("https://other.example/companies/example/jobs/platform-engineer");
        assert!(read_card(&url, json!({"job":wrong}).to_string().as_bytes()).is_err());
        let page = json!({"jobs":[expired,wrong,example()]});
        assert_eq!(
            read_page(page.to_string().as_bytes(), 2)
                .ok()
                .unwrap()
                .unwrap(),
            [row]
        );
        assert!(read_page(br#"{"jobs":[]}"#, 2).ok().unwrap().is_none());
        assert!(read_page(br#"{"error":"down"}"#, 2).is_err());
    }
}
