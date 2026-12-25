use super::*;

const PAGE_SIZE: u32 = 20;
const FILTERS: &[&str] = &["sa", "pa", "l", "se", "sp"];

fn vacancy_id(segment: &str) -> Option<u64> {
    let (number, slug) = segment.split_once('-').unwrap_or((segment, ""));
    if !slug
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return None;
    }
    number.parse().ok().filter(|id| *id > 0)
}

fn card_url(id: u64) -> Url {
    Provider::Getmatch.url(&format!("/vacancies/{id}"))
}

pub(super) fn target(url: &Url) -> Result<Target, String> {
    let parts = url
        .path()
        .trim_end_matches('/')
        .split('/')
        .collect::<Vec<_>>();
    let ["", "vacancies", filters @ ..] = parts.as_slice() else {
        return Err(INVALID.into());
    };
    if let [segment] = filters
        && let Some(id) = vacancy_id(segment)
    {
        return Ok(Target::Card(card_url(id)));
    }
    if filters.len() > 4 {
        return Err(INVALID.into());
    }
    let mut catalog = Catalog::default();
    for (key, value) in url.query_pairs() {
        if value.is_empty() {
            continue;
        }
        match key.as_ref() {
            "p" => catalog.first_page = page_number(&value)?,
            "q" => catalog.keywords = value.into_owned(),
            key if FILTERS.contains(&key) => {
                catalog.params.push((key.into(), value.into_owned()));
            }
            _ => {}
        }
    }
    for &segment in filters {
        let (key, value) = match segment {
            "__seo" => continue,
            "moscow" | "russia" | "remote" | "relocate" => ("l", segment),
            "spb" => ("l", "saints_p"),
            "regions" => ("l", "regions_ru"),
            "junior" | "middle" | "senior" | "lead" | "c_level" => ("se", segment),
            value
                if value.bytes().any(|b| b.is_ascii_alphabetic())
                    && value
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')) =>
            {
                ("sp", value)
            }
            _ => return Err(INVALID.into()),
        };
        // The website writes expanded filters into the URL when the form changes.
        if !catalog.params.iter().any(|(existing, _)| existing == key) {
            catalog.params.push((key.into(), value.into()));
        }
    }
    Ok(Target::Catalog(catalog))
}

fn search_url(catalog: &Catalog, page: u32) -> Url {
    let mut url = Provider::Getmatch.url("/api/offers");
    let mut params = url.query_pairs_mut();
    params
        .append_pair("p", &page.to_string())
        .append_pair("offset", &((page - 1) * PAGE_SIZE).to_string())
        .append_pair("limit", &PAGE_SIZE.to_string())
        .extend_pairs(&catalog.params);
    for (key, default) in [("sa", "any"), ("pa", "all")] {
        if !catalog.params.iter().any(|(existing, _)| existing == key) {
            params.append_pair(key, default);
        }
    }
    drop(params);
    url
}

#[derive(Deserialize)]
struct Name {
    name: String,
}

#[derive(Deserialize)]
struct Offer {
    id: u64,
    is_active: bool,
    position: String,
    published_at: Option<String>,
    company: Option<Name>,
    skills_objects: Option<Vec<Name>>,
    offer_description: Option<String>,
    description_html: Option<String>,
}

impl Offer {
    fn listing(self) -> Option<Listing> {
        let title = self.position.trim();
        if !self.is_active || self.id == 0 || title.is_empty() {
            return None;
        }
        let description = self
            .description_html
            .filter(|description| !description.trim().is_empty())
            .or(self.offer_description)
            .unwrap_or_default();
        let (description, application_url) = board_description(&description);
        Some(Listing {
            title: title.into(),
            company: self.company.map(|company| company.name).unwrap_or_default(),
            skills: self
                .skills_objects
                .unwrap_or_default()
                .into_iter()
                .map(|skill| skill.name)
                .collect(),
            description,
            url: card_url(self.id).into(),
            application_url,
            published_at: self
                .published_at
                .as_deref()
                .and_then(crate::store::publications::date),
            metadata: None,
        })
    }
}

#[derive(Deserialize)]
struct Meta {
    total: u64,
    offset: u64,
    limit: u64,
}

#[derive(Deserialize)]
struct Page {
    meta: Meta,
    offers: Vec<Offer>,
}

impl Page {
    fn read(bytes: &[u8]) -> Result<Self, FetchError> {
        serde_json::from_slice(bytes).map_err(|_| FetchError::Failed(FORMAT.into()))
    }

    fn has_next(&self) -> bool {
        !self.offers.is_empty()
            && self.meta.limit > 0
            && self.meta.offset.saturating_add(self.meta.limit) < self.meta.total
    }

    fn listings(mut self) -> impl Iterator<Item = Listing> {
        // The website promotes older listings above recently published vacancies.
        self.offers
            .sort_by(|left, right| right.published_at.cmp(&left.published_at));
        self.offers.into_iter().filter_map(Offer::listing)
    }
}

fn matches(row: &Listing, keywords: &[&str]) -> bool {
    if keywords.is_empty() {
        return true;
    }
    let searchable = format!(
        "{}\n{}\n{}\n{}",
        row.title,
        row.company,
        row.description,
        row.skills.join(" ")
    )
    .to_lowercase();
    keywords.iter().all(|word| {
        if word.chars().count() <= 2 && word.chars().all(char::is_alphanumeric) {
            return searchable
                .split(|ch: char| !ch.is_alphanumeric())
                .any(|value| value == *word);
        }
        searchable.contains(word)
    })
}

async fn collect(
    source: &Source<'_>,
    catalog: &Catalog,
    limit: usize,
    rows: &mut Vec<Listing>,
) -> Result<(), FetchError> {
    let keywords = catalog.keywords.to_lowercase();
    let words: Vec<_> = keywords.split_whitespace().collect();
    let mut seen = HashSet::new();
    for page in catalog.first_page..catalog.first_page + MAX_PAGES as u32 {
        let data = source.get(&search_url(catalog, page)).await?;
        let result = Page::read(&data)?;
        let has_next = result.has_next();
        for listing in result.listings() {
            if matches(&listing, &words) && seen.insert(listing.url.clone()) {
                rows.push(listing);
                if rows.len() == limit {
                    return Ok(());
                }
            }
        }
        if !has_next {
            break;
        }
    }
    Ok(())
}

pub(super) async fn search(
    source: &Source<'_>,
    catalog: Catalog,
    limit: usize,
) -> Result<SearchResult, String> {
    let mut rows = Vec::with_capacity(limit);
    let problem = collect(source, &catalog, limit, &mut rows).await.err();
    collect_rows(rows, problem)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translates_public_filter_links_and_normalizes_renamed_vacancies() {
        let Target::Catalog(query) = target(
            &Url::parse(
                "https://getmatch.ru/vacancies/python/spb/senior?sa=250000&pa=7d&p=2&s=catalog",
            )
            .unwrap(),
        )
        .unwrap() else {
            panic!("expected a catalog");
        };
        assert_eq!(
            search_url(&query, query.first_page).as_str(),
            "https://getmatch.ru/api/offers?p=2&offset=20&limit=20&sa=250000&pa=7d&sp=python&l=saints_p&se=senior"
        );
        let Target::Card(card) = target(
            &Url::parse("https://getmatch.ru/vacancies/37543-konsultant-1s-analitik?s=offers")
                .unwrap(),
        )
        .unwrap() else {
            panic!("expected a vacancy");
        };
        assert_eq!(card.as_str(), "https://getmatch.ru/vacancies/37543");
    }

    #[test]
    fn reads_active_offers_and_retains_public_descriptions_and_skills() {
        let input = br#"{
          "meta":{"total":52,"offset":0,"limit":20},
          "offers":[
            {"id":42,"position":"Backend Developer","is_active":true,"company":{"name":"Example"},
             "skills_objects":[{"name":"Go"}],"description_html":"<p>Distributed systems</p>",
             "offer_description":"<b>Summary</b>"},
            {"id":44,"position":"Archived","is_active":false}
          ]
        }"#;
        let page = Page::read(input).ok().unwrap();
        assert!(page.has_next());
        let rows = page
            .offers
            .into_iter()
            .filter_map(Offer::listing)
            .collect::<Vec<_>>();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].url, "https://getmatch.ru/vacancies/42");
        assert_eq!(rows[0].company, "Example");
        assert_eq!(rows[0].description, "Distributed systems");
        assert_eq!(rows[0].skills, ["Go"]);
        assert!(matches(&rows[0], &["go", "backend"]));
        assert!(!matches(&rows[0], &["rust"]));
    }

    #[test]
    fn keeps_the_explicit_application_destination_separate_from_the_offer_url() {
        let offer: Offer = serde_json::from_str(
            r#"{
            "id":42,"position":"Engineer","is_active":true,
            "description_html":"<p>Apply: https://company.example/jobs/7</p>",
            "url":"/vacancies/42-engineer"
        }"#,
        )
        .unwrap();
        let draft = offer.listing().unwrap();
        assert_eq!(draft.url, "https://getmatch.ru/vacancies/42");
        assert_eq!(
            draft.application_url.as_deref(),
            Some("https://company.example/jobs/7")
        );
    }

    #[test]
    fn recent_postings_precede_older_promoted_offers() {
        let input = br#"{
          "meta":{"total":2,"offset":0,"limit":20},
          "offers":[
            {"id":42,"position":"Engineer","is_active":true,"published_at":"2026-11-30T13:02:00"},
            {"id":44,"position":"Developer","is_active":true,"published_at":"2026-12-01T07:30:00"}
          ]
        }"#;
        let page = Page::read(input).ok().unwrap();
        let latest = page.listings().next().unwrap();
        assert_eq!(latest.title, "Developer");
        assert_eq!(latest.published_at.as_deref(), Some("2026-12-01"));
    }
}
