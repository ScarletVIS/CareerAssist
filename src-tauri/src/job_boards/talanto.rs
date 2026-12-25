use super::*;
use crate::store::intake::Metadata;
use serde_json::Value;
use std::collections::HashMap;

// Only forward public search filters, never account settings or tracking parameters.
const FILTERS: &[&str] = &[
    "search_in",
    "levels",
    "work_formats",
    "regions",
    "remote_types",
    "remote_regions",
    "work_types",
    "company_types",
    "english_levels",
    "vacancy_langs",
    "currencies",
    "job_sources",
    "specializations",
    "company_domains",
    "geo_regions",
    "countries",
    "remote_from",
    "relocation",
    "exclude_skills",
    "exclude_levels",
    "exclude_work_formats",
    "exclude_regions",
    "exclude_countries",
    "exclude_company_domains",
    "salary_min",
    "salary_max",
    "salary_currency",
    "salary_input_currency",
    "sort",
    "period",
    "skill",
    "skills_or",
    "has_salary",
];

fn card_url(id: &str) -> Option<Url> {
    if id.len() != 36
        || !id.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_hexdigit(),
        })
    {
        return None;
    }
    Some(Provider::Talanto.url(&format!("/jobs/{}", id.to_ascii_lowercase())))
}

pub(super) fn target(url: &Url) -> Result<Target, String> {
    let path = url.path().trim_end_matches('/');
    if !path.is_empty() {
        return path
            .strip_prefix("/jobs/")
            .and_then(card_url)
            .map(Target::Card)
            .ok_or_else(|| INVALID.into());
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

fn search_url(catalog: &Catalog, page: u32) -> Url {
    let mut url = Provider::Talanto.url("/");
    if !catalog.keywords.is_empty() {
        url.query_pairs_mut().append_pair("q", &catalog.keywords);
    }
    if !catalog.params.is_empty() {
        url.query_pairs_mut().extend_pairs(&catalog.params);
    }
    if page > 1 {
        url.query_pairs_mut().append_pair("page", &page.to_string());
    }
    url
}

fn invalid_format() -> FetchError {
    FetchError::Failed(FORMAT.into())
}

// Talanto embeds its public page data in Next.js Flight chunks. Join them before
// decoding records, since even a single description may span multiple scripts.
fn flight(bytes: &[u8]) -> Result<String, FetchError> {
    let html = std::str::from_utf8(bytes).map_err(|_| invalid_format())?;
    let doc = dom_query::Document::from(html);
    let mut data = String::new();
    for script in doc.select("script").iter() {
        let text = script.text();
        if let Some(payload) = text
            .trim()
            .trim_end_matches(';')
            .strip_prefix("self.__next_f.push(")
            .and_then(|s| s.strip_suffix(')'))
            && let Ok((1, chunk)) = serde_json::from_str::<(u8, String)>(payload)
        {
            data.push_str(&chunk);
        }
    }
    Ok(data)
}

fn find_props(value: Value, key: &str) -> Option<Value> {
    match value {
        Value::Object(obj) if obj.contains_key(key) => Some(Value::Object(obj)),
        Value::Object(mut obj) => find_props(obj.remove("children")?, key),
        Value::Array(items) => items.into_iter().find_map(|item| find_props(item, key)),
        _ => None,
    }
}

struct Page<'a> {
    props: Value,
    texts: HashMap<&'a str, &'a str>,
}

impl<'a> Page<'a> {
    fn read(mut data: &'a str, key: &str) -> Result<Self, FetchError> {
        let mut texts = HashMap::new();
        let mut props = None;
        while !data.is_empty() {
            let (id, record) = data.split_once(':').ok_or_else(invalid_format)?;
            // T records have a hexadecimal UTF-8 byte count and no trailing newline.
            if let Some(text) = record.strip_prefix('T') {
                let (size, rest) = text.split_once(',').ok_or_else(invalid_format)?;
                let len = usize::from_str_radix(size, 16).map_err(|_| invalid_format())?;
                let (value, tail) = rest.split_at_checked(len).ok_or_else(invalid_format)?;
                texts.insert(id, value);
                data = tail;
            } else {
                let (line, tail) = record.split_once('\n').unwrap_or((record, ""));
                if props.is_none()
                    && line.contains(key)
                    && let Ok(value) = serde_json::from_str(line)
                {
                    props = find_props(value, key);
                }
                data = tail;
            }
        }
        Ok(Self {
            props: props.ok_or_else(invalid_format)?,
            texts,
        })
    }

    fn text<'b>(&'b self, field: &'b Value) -> Result<&'b str, FetchError> {
        let value = field.as_str().unwrap_or_default();
        match value.strip_prefix('$') {
            Some(id) if id.starts_with('$') => Ok(id),
            Some(id) => self.texts.get(id).copied().ok_or_else(invalid_format),
            None => Ok(value),
        }
    }
}

fn metadata(job: &Value) -> Option<Metadata> {
    let mut details = Metadata {
        location: job["location"].as_str().unwrap_or_default().trim().into(),
        work_format: match job["remote_type"].as_str() {
            Some(format @ ("remote" | "hybrid" | "office")) => format.into(),
            _ => String::new(),
        },
        employment_type: match job["employment_type"].as_str() {
            Some("full") => Some("fullTime".into()),
            Some("part") => Some("partTime".into()),
            Some("internship") => Some("internship".into()),
            _ => None,
        },
        ..Default::default()
    };
    let amount = |field: &str| u32::try_from(job[field].as_u64()?).ok().filter(|n| *n > 0);
    let (min, max) = (amount("salary_min"), amount("salary_max"));
    if let Some(currency) = job["salary_currency"].as_str()
        && currency.len() == 3
        && currency.bytes().all(|b| b.is_ascii_uppercase())
        && (min.is_some() || max.is_some())
        && !min.zip(max).is_some_and(|(lo, hi)| lo > hi)
    {
        details.salary_min = min;
        details.salary = max;
        details.currency = currency.into();
        details.salary_basis_unknown = true;
        if let Some(unit @ ("hour" | "month" | "year")) = job["salary_unit"].as_str() {
            details.period = unit.into();
        }
    }
    (details != Metadata::default()).then_some(details)
}

pub(super) fn read_card(url: &Url, bytes: &[u8]) -> Result<Listing, FetchError> {
    let data = flight(bytes)?;
    let page = Page::read(&data, "initialJob")?;
    let job = &page.props["initialJob"];
    if job["is_locked"] != false || job["is_active"] != true {
        return Err(FetchError::Missing);
    }
    if job["id"].as_str().and_then(card_url).as_ref() != Some(url) {
        return Err(invalid_format());
    }
    let title = page.text(&job["title"])?.trim();
    let (description, application_url) = board_description(page.text(&job["description"])?);
    if title.is_empty() || description.is_empty() {
        return Err(FetchError::Missing);
    }
    Ok(Listing {
        title: title.into(),
        company: page.text(&job["company"])?.trim().into(),
        skills: job["skills"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .collect(),
        description,
        url: url.as_str().into(),
        application_url,
        published_at: job["published_at"]
            .as_str()
            .and_then(crate::store::publications::date),
        metadata: metadata(job),
    })
}

struct Offer {
    url: Url,
    title: String,
    published_at: Option<String>,
}

impl Offer {
    // A known URL still contributes new publication dates without fetching the card.
    fn observation(self) -> Option<Listing> {
        if self.title.is_empty() {
            return None;
        }
        Some(Listing {
            title: self.title,
            url: self.url.into(),
            published_at: Some(self.published_at?),
            company: String::new(),
            description: String::new(),
            skills: Vec::new(),
            application_url: None,
            metadata: None,
        })
    }
}

fn cards(bytes: &[u8], page: u32) -> Result<(Vec<Offer>, bool), FetchError> {
    let data = flight(bytes)?;
    let props = Page::read(&data, "initialJobs")?.props;
    if props["initialLoadError"] == true {
        return Err(invalid_format());
    }
    let jobs = props["initialJobs"].as_array().ok_or_else(invalid_format)?;
    let total = props["initialTotal"].as_u64().ok_or_else(invalid_format)?;
    let offset = props["initialParams"]["offset"]
        .as_str()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or_else(|| u64::from(page - 1) * jobs.len() as u64);
    let more = !jobs.is_empty() && offset.saturating_add(jobs.len() as u64) < total;
    let offers = jobs
        .iter()
        .filter(|job| job["is_locked"] == false)
        .filter_map(|job| {
            Some(Offer {
                url: card_url(job["id"].as_str()?)?,
                title: job["title"].as_str().unwrap_or_default().trim().into(),
                published_at: job["published_at"]
                    .as_str()
                    .and_then(crate::store::publications::date),
            })
        })
        .collect();
    Ok((offers, more))
}

pub(super) async fn search(
    source: &Source<'_>,
    catalog: Catalog,
    limit: usize,
    known: &HashSet<String>,
) -> Result<SearchResult, String> {
    let mut rows = Vec::with_capacity(limit);
    let mut seen = HashSet::new();
    for page in (catalog.first_page..=1000).take(MAX_PAGES) {
        let result = source
            .get(&search_url(&catalog, page))
            .await
            .and_then(|body| cards(&body, page));
        let (offers, more) = match result {
            Ok(result) => result,
            Err(error) => return collect_rows(rows, Some(error)),
        };
        for offer in offers {
            if !seen.insert(offer.url.clone()) {
                continue;
            }
            if known.contains(offer.url.as_str()) {
                rows.extend(offer.observation());
            } else {
                match source.card(&offer.url).await {
                    Ok(row) => rows.push(row),
                    Err(FetchError::Missing) => {}
                    Err(error) => return collect_rows(rows, Some(error)),
                }
            }
            if seen.len() == limit {
                return collect_rows(rows, None);
            }
        }
        if !more {
            break;
        }
    }
    collect_rows(rows, None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const ID: &str = "01234567-89ab-4cde-b012-3456789abcde";

    fn html(chunks: &[&str]) -> Vec<u8> {
        chunks
            .iter()
            .map(|chunk| format!("<script>self.__next_f.push({})</script>", json!([1, chunk])))
            .collect::<String>()
            .into_bytes()
    }

    fn props(value: Value) -> String {
        format!(
            "4:{}\n",
            json!(["$", "$L2", null, {"children":["$", "$L3", null, value]}])
        )
    }

    #[test]
    fn accepts_public_searches_and_canonical_card_links_only() {
        let url = format!(
            "https://talanto.work/jobs/{}?utm_source=jobs#top",
            ID.to_uppercase()
        );
        let Target::Card(card) = super::super::target(Provider::Talanto, &url, 1).unwrap() else {
            panic!()
        };
        assert_eq!(card, card_url(ID).unwrap());
        assert!(validate_search(Provider::Talanto, &url, 1).is_err());
        for invalid in [
            "https://talanto.work/jobs/example",
            "https://talanto.work.evil.example/",
            "https://talanto.work/?page=0",
            "https://talanto.work/api/jobs",
            "https://user@talanto.work/",
        ] {
            assert!(super::super::target(Provider::Talanto, invalid, 1).is_err());
        }
        let query = catalog_target(Provider::Talanto, "C++ dev", 20).unwrap();
        assert_eq!(
            search_url(&query, 1).as_str(),
            "https://talanto.work/?q=C%2B%2B+dev"
        );
        let query = catalog_target(
            Provider::Talanto,
            "https://talanto.work/?work_formats=remote&q=Rust&page=2&utm_source=x",
            20,
        )
        .unwrap();
        assert_eq!(
            search_url(&query, query.first_page).as_str(),
            "https://talanto.work/?q=Rust&work_formats=remote&page=2"
        );
    }

    #[test]
    fn only_public_cards_are_fetched_and_known_dates_survive_pagination() {
        let mut page = json!({"initialJobs":[
            {"id": ID, "is_locked":false, "title":"Developer", "published_at":"2026-12-10T12:00:00Z"},
            {"id":"11234567-89ab-4cde-b012-3456789abcde","is_locked":true},
            {"id":"https://example.org/","is_locked":false}
        ], "initialTotal":4, "initialLoadError":false});
        let (mut offers, more) = cards(&html(&[&props(page.clone())]), 1).ok().unwrap();
        assert!(more);
        assert_eq!(offers.len(), 1);
        let row = offers.pop().unwrap().observation().unwrap();
        assert_eq!(row.url, card_url(ID).unwrap().as_str());
        assert_eq!(row.published_at.as_deref(), Some("2026-12-10"));
        page["initialJobs"] = json!([]);
        let (rows, more) = cards(&html(&[&props(page.clone())]), 2).ok().unwrap();
        assert!(!more && rows.is_empty());
        page["initialLoadError"] = json!(true);
        assert!(cards(&html(&[&props(page)]), 1).is_err());
        assert!(cards(b"<html>maintenance</html>", 1).is_err());
    }

    #[test]
    fn description_can_be_inline_or_a_multibyte_text_record_split_between_scripts() {
        let url = card_url(ID).unwrap();
        let mut job = json!({"id":ID, "is_locked":false, "is_active":true, "title":"Developer",
            "company":"Studio", "skills":[" Rust ", "", "SQL"], "description":"$30",
            "location":"Berlin", "remote_type":"hybrid", "employment_type":"full",
            "salary_currency":"EUR","salary_min":3200,"salary_max":4000,"salary_unit":"month",
            "published_at":"2026-12-12T00:01:02Z"});
        let description = "<p>Пишем на Rust &amp; SQL</p>";
        let text = format!("30:T{:x},{description}", description.len());
        let read = |job: &Value, prefix: &str| {
            let record = props(json!({"initialJob":job}));
            read_card(&url, &html(&[prefix, &record[..8], &record[8..]]))
        };
        let row = read(&job, &text).ok().unwrap();
        assert_eq!(row.description, "Пишем на Rust & SQL");
        assert_eq!(row.skills, ["Rust", "SQL"]);
        assert_eq!(row.published_at.as_deref(), Some("2026-12-12"));
        let details = row.metadata.as_ref().unwrap();
        assert_eq!(details.location, "Berlin");
        assert_eq!(details.work_format, "hybrid");
        assert_eq!(details.employment_type.as_deref(), Some("fullTime"));
        assert!(details.salary_basis_unknown);
        assert_eq!(details.salary_min, Some(3200));
        assert!(read(&job, "30:Tfff,short").is_err());
        assert!(read(&job, "").is_err());
        job["description"] = json!(description);
        assert_eq!(read(&job, "").ok().unwrap(), row);
        job["url"] = json!("https://telegram.me/example_jobs/42");
        job["description"] = json!("<p>Apply: https://company.example/jobs/7</p>");
        let direct = read(&job, "").ok().unwrap();
        assert_eq!(
            direct.application_url.as_deref(),
            Some("https://company.example/jobs/7")
        );
        assert_eq!(direct.url, url.as_str());
        for (key, value) in [
            ("is_active", json!(false)),
            ("is_locked", json!(true)),
            ("id", json!("other")),
        ] {
            let mut changed = job.clone();
            changed[key] = value;
            assert!(read(&changed, "").is_err());
        }
    }
}
