use super::*;

const FILTERS: &[&str] = &[
    "qs", "t", "s", "money", "pt", "ih", "rm", "rl", "na", "sort", "or",
];

pub(super) fn target(url: &Url) -> Result<Target, String> {
    let path = url.path().trim_end_matches('/');
    if let Some(id) = path.strip_prefix("/vacancy/").and_then(vacancy_id) {
        return Ok(Target::Card(card_url(&id)));
    }
    let mut catalog = Catalog::default();
    if path != "/vacancies" {
        let page = path.strip_prefix("/vacancies/").ok_or(INVALID)?;
        catalog.first_page = page_number(page)?;
    }
    for (key, value) in url.query_pairs() {
        if key == "page" {
            catalog.first_page = page_number(&value)?;
        } else if FILTERS.contains(&key.as_ref()) && !value.is_empty() {
            catalog.params.push((key.into_owned(), value.into_owned()));
        }
    }
    Ok(Target::Catalog(catalog))
}

fn vacancy_id(value: &str) -> Option<String> {
    (value.len() == 24 && value.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| value.to_ascii_lowercase())
}

fn card_url(id: &str) -> Url {
    Provider::Geekjob.url(&format!("/vacancy/{id}"))
}

fn search_url(catalog: &Catalog, page: u32) -> Url {
    let mut url = Provider::Geekjob.url("/json/find/vacancy");
    url.query_pairs_mut()
        .append_pair("page", &page.to_string())
        .extend_pairs(&catalog.params);
    url
}

pub(super) fn prefer_recent(catalog: &mut Catalog) {
    catalog.params.retain(|(key, _)| key != "sort");
    catalog.params.push(("sort".into(), "1".into()));
}

#[derive(Deserialize)]
struct Offer {
    id: String,
}

#[derive(Deserialize)]
struct Page {
    nextpage: u32,
    data: Vec<Offer>,
}

impl Page {
    fn read(bytes: &[u8]) -> Result<Self, FetchError> {
        serde_json::from_slice(bytes).map_err(|_| FetchError::Failed(FORMAT.into()))
    }

    fn cards(&self) -> impl Iterator<Item = Url> + '_ {
        self.data
            .iter()
            .filter_map(|row| vacancy_id(&row.id))
            .map(|id| card_url(&id))
    }
}

async fn collect(
    source: &Source<'_>,
    catalog: &Catalog,
    limit: usize,
    known: &HashSet<String>,
    rows: &mut Vec<Listing>,
) -> Result<(), FetchError> {
    let mut page = catalog.first_page;
    let mut seen = HashSet::new();
    for _ in 0..MAX_PAGES {
        let body = source.get(&search_url(catalog, page)).await?;
        let result = Page::read(&body)?;
        for url in result.cards() {
            if !seen.insert(url.as_str().to_owned()) {
                continue;
            }
            if !known.contains(url.as_str()) {
                match source.card(&url).await {
                    Ok(row) => rows.push(row),
                    Err(FetchError::Missing) => {}
                    Err(error) => return Err(error),
                }
            }
            if seen.len() == limit {
                return Ok(());
            }
        }
        if result.nextpage <= page || result.data.is_empty() {
            return Ok(());
        }
        page = result.nextpage;
    }
    Ok(())
}

pub(super) async fn search(
    source: &Source<'_>,
    catalog: Catalog,
    limit: usize,
    known: &HashSet<String>,
) -> Result<SearchResult, String> {
    let mut rows = Vec::with_capacity(limit);
    let problem = collect(source, &catalog, limit, known, &mut rows)
        .await
        .err();
    collect_rows(rows, problem)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_search_uses_the_catalogue_filters_and_canonicalizes_card_ids() {
        let Target::Catalog(mut query) = target(
            &Url::parse("https://geekjob.ru/vacancies/2?qs=C%2B%2B&rm=1&sort=2&utm_source=x")
                .unwrap(),
        )
        .unwrap() else {
            panic!("expected a catalog");
        };
        assert_eq!(query.first_page, 2);
        assert_eq!(
            search_url(&query, query.first_page).as_str(),
            "https://geekjob.ru/json/find/vacancy?page=2&qs=C%2B%2B&rm=1&sort=2"
        );
        prefer_recent(&mut query);
        assert_eq!(
            search_url(&query, query.first_page).as_str(),
            "https://geekjob.ru/json/find/vacancy?page=2&qs=C%2B%2B&rm=1&sort=1"
        );
        let data = br#"{"nextpage":2,"data":[{"id":"6B1B9AB03E6366BAF208FF3F"},{"id":"https://example.org"}]}"#;
        let page = Page::read(data).ok().unwrap();
        assert_eq!(page.nextpage, 2);
        let cards = page.cards().collect::<Vec<_>>();
        assert_eq!(cards.len(), 1);
        assert_eq!(
            cards[0].as_str(),
            "https://geekjob.ru/vacancy/6b1b9ab03e6366baf208ff3f"
        );
        assert!(Page::read(br#"{"error":"maintenance"}"#).is_err());
    }
}
