use super::*;
use dom_query::Selection;
use serde_json::Value;
use std::collections::HashMap;

fn posting_url(base: &Url, href: &str) -> Option<String> {
    let target = base.join(href).ok()?;
    job_id(&target).map(canonical_posting)
}

fn html_card(base: &Url, node: Selection<'_>) -> Option<Listing> {
    let anchor =
        node.select("a.base-card__full-link, a.job-card-container__link, a[href*='/jobs/view/']");
    let urn = node.attr("data-entity-urn");
    let urn_id = urn
        .as_deref()
        .and_then(|value| value.strip_prefix("urn:li:jobPosting:"));
    let data_id = node.attr("data-job-id");
    if let (Some(urn), Some(data)) = (urn_id, data_id.as_deref())
        && urn != data
    {
        return None;
    }
    let id = urn_id.or(data_id.as_deref());
    let url = match anchor.attr("href") {
        Some(href) => posting_url(base, &href)?,
        None => {
            let url = canonical_posting(id?);
            is_canonical_posting(&url).then_some(url)?
        }
    };
    if id.is_some_and(|id| canonical_posting(id) != url) {
        return None;
    }
    let text = |selectors: &[&str]| {
        selectors
            .iter()
            .map(|selector| node.select(selector).formatted_text())
            .find(|text| !text.trim().is_empty())
            .unwrap_or_default()
            .trim()
            .to_owned()
    };
    let title = text(&[
        ".base-search-card__title",
        ".job-card-list__title",
        "a .sr-only",
        "h3",
    ]);
    let company = text(&[
        ".base-search-card__subtitle",
        ".job-card-container__primary-description",
        "a[href*='/company/']",
    ]);
    let location = text(&[
        ".job-search-card__location",
        ".job-card-container__metadata-item",
    ]);
    Some(Listing {
        title,
        company,
        url,
        description: plain(&node.select(".show-more-less-html__markup").html()),
        skills: vec![],
        application_url: None,
        published_at: node
            .select("time[datetime]")
            .attr("datetime")
            .and_then(|date| crate::store::publications::date(&date)),
        metadata: metadata(&location, None),
    })
}

// LinkedIn's guest ItemList contains short location labels in description.
// It is an ordered index of jobs, never a source of full posting text.
fn item_list(base: &Url, doc: &Document) -> Vec<Listing> {
    for script in doc.select("script[type='application/ld+json']").iter() {
        let Ok(root) = serde_json::from_str::<Value>(&script.text()) else {
            continue;
        };
        let lists = root
            .as_array()
            .or_else(|| root["@graph"].as_array())
            .map(Vec::as_slice)
            .unwrap_or_else(|| std::slice::from_ref(&root));
        for list in lists.iter().filter(|list| list["@type"] == "ItemList") {
            let Some(items) = list["itemListElement"].as_array() else {
                continue;
            };
            let rows: Vec<_> = items
                .iter()
                .take(200)
                .filter_map(|item| {
                    let url = posting_url(base, item["url"].as_str()?)?;
                    let field = |name: &str| item[name].as_str().unwrap_or_default().trim();
                    let title = field("name");
                    if title.is_empty() {
                        return None;
                    }
                    Some(Listing {
                        title: title.into(),
                        url,
                        company: field("disambiguatingDescription").into(),
                        metadata: metadata(field("description"), None),
                        description: String::new(),
                        skills: vec![],
                        application_url: None,
                        published_at: None,
                    })
                })
                .collect();
            if !rows.is_empty() {
                return rows;
            }
        }
    }
    vec![]
}

pub(super) fn search_page(
    url: &Url,
    bytes: &[u8],
    first: bool,
) -> Result<SearchPage, &'static str> {
    let html = std::str::from_utf8(bytes).map_err(|_| FORMAT)?;
    let doc = Document::from(html);
    if site_alerts::has_captcha(&doc) {
        return Err(CAPTCHA);
    }
    if access_wall(&doc) {
        return Err(ACCESS);
    }
    let total = doc
        .select(".results-context-header__job-count")
        .formatted_text();
    let total = total.trim();
    if total == "0" || doc.select(".no-results, .jobs-search__no-results").length() > 0 {
        return Ok(SearchPage {
            cards: vec![],
            count: 0,
            has_more: false,
        });
    }
    let container = doc.select(".jobs-search__results-list");
    let selector = ".job-search-card, .base-search-card[data-entity-urn^='urn:li:jobPosting:'], .job-card-container[data-job-id]";
    let nodes = if container.length() > 0 {
        container.select(selector)
    } else {
        doc.select(selector)
    };
    let mut count = nodes.length();
    let mut cards = Vec::<Listing>::new();
    let mut positions = HashMap::<String, usize>::new();
    let mut merge = |cards: &mut Vec<Listing>, card: Listing, allow_new: bool| {
        if let Some(&pos) = positions.get(&card.url) {
            apply_details(&mut cards[pos], card);
        } else if allow_new {
            positions.insert(card.url.clone(), cards.len());
            cards.push(card);
        }
    };
    for card in nodes.iter().filter_map(|node| html_card(url, node)) {
        merge(&mut cards, card, true);
    }

    // An unrelated list (e.g. recommendations) must not add results or advance the offset.
    let index = item_list(url, &doc);
    let mut order = HashMap::new();
    for (i, row) in index.iter().enumerate() {
        order.entry(row.url.clone()).or_insert(i);
    }
    let covers_results =
        !index.is_empty() && cards.iter().all(|card| order.contains_key(&card.url));
    if covers_results {
        count = count.max(index.len());
    }
    for card in index {
        merge(&mut cards, card, covers_results);
    }
    // The selected detail pane can include unrelated JobPosting nodes.
    let standalone = count == 0;
    for posting in structured_postings(url, &doc) {
        merge(&mut cards, posting, standalone);
    }
    if covers_results {
        cards.sort_by_key(|card| order[&card.url]);
    }
    count = count.max(cards.len());
    cards.retain(|card| !card.title.is_empty());
    if cards.is_empty() && (first || !html.trim().is_empty()) {
        return Err(FORMAT);
    }
    let reported_more = total
        .trim_end_matches('+')
        .replace([',', '.', ' ', '\u{a0}'], "")
        .parse::<usize>()
        .is_ok_and(|n| n > count || n == count && total.ends_with('+'));
    let show_more = doc.select(
        ".infinite-scroller__show-more-button, [data-tracking-control-name='infinite-scroller_show-more']"
    );
    let has_more = count > 0 && (!first || reported_more || show_more.length() > 0);
    Ok(SearchPage {
        cards,
        count,
        has_more,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const INDEX: &str = r#"<script type="application/ld+json">{"@graph":[
        {"@type":"ItemList","itemListElement":[
            {"@type":"ListItem","url":"https://de.linkedin.com/jobs/view/engineer-123?trk=x","name":"Engineer","disambiguatingDescription":"Example","description":"Berlin"},
            {"@type":"ListItem","url":"/jobs/view/456","name":"Developer","description":"Paris"},
            {"@type":"ListItem","url":"https://example.org/jobs/view/789","name":"Untrusted"}
        ]},
        {"@type":"JobPosting","url":"/jobs/view/456","title":"Developer","description":"<p>Build tools.</p>","datePosted":"2026-12-03"},
        {"@type":"JobPosting","url":"/jobs/view/999","title":"Unrelated"}
    ]}</script>"#;

    fn parse(html: &str) -> SearchPage {
        search_page(&search_url("Rust", 10).unwrap(), html.as_bytes(), true).unwrap()
    }

    #[test]
    fn supports_modern_search_links_and_preserves_filters() {
        let url = import_url("https://www.linkedin.com/jobs/search-results/?currentJobId=123&keywords=C%2B%2B&origin=JOB_SEARCH_PAGE_SEARCH_BUTTON&geoId=456&f_E=2%2C3&originToLandingJobPostings=123%2C456&f_I=4&refresh=true&start=25",10).unwrap();
        assert_eq!(
            url.as_str(),
            "https://www.linkedin.com/jobs/search/?keywords=C%2B%2B&geoId=456&f_E=2%2C3&f_I=4"
        );
        assert!(
            search_url(
                "https://linkedin.com/jobs/search-results/?currentJobId=123",
                1
            )
            .is_err()
        );
        assert!(
            search_url(
                "https://linkedin.com.example.org/jobs/search-results/?keywords=Rust",
                1
            )
            .is_err()
        );
    }

    #[test]
    fn reads_the_guest_index_without_card_markup_and_matches_only_its_jobs() {
        let page = parse(INDEX);
        assert_eq!(page.count, 2);
        assert_eq!(page.cards.len(), 2);
        let first = &page.cards[0];
        assert_eq!(first.url, canonical_posting("123"));
        assert_eq!(first.company, "Example");
        assert_eq!(first.metadata.as_ref().unwrap().location, "Berlin");
        assert!(first.description.is_empty());
        assert_eq!(page.cards[1].description, "Build tools.");
        assert_eq!(page.cards[1].published_at.as_deref(), Some("2026-12-03"));
    }

    #[test]
    fn restores_missing_rows_in_order_but_does_not_append_a_different_list() {
        let repeated = parse(&INDEX.replace("https://example.org/jobs/view/789", "/jobs/view/123"));
        assert_eq!(repeated.count, 3);
        assert_eq!(repeated.cards.len(), 2);
        assert_eq!(repeated.cards[0].url, canonical_posting("123"));
        let html = r#"<div class="job-search-card" data-job-id="456"><h3>HTML title</h3></div>"#;
        let page = parse(&format!("{html}{INDEX}"));
        assert_eq!(page.count, 2);
        assert_eq!(page.cards[0].url, canonical_posting("123"));
        assert_eq!(page.cards[1].title, "HTML title");
        let unrelated = html.replace("456", "777");
        let page = parse(&format!("{unrelated}{INDEX}"));
        assert_eq!(page.count, 1);
        assert_eq!(page.cards.len(), 1);
        assert_eq!(page.cards[0].url, canonical_posting("777"));
    }

    #[test]
    fn accepts_only_consistent_card_ids_and_excludes_recommendations() {
        let page = parse(
            r#"
            <div class="contextual-sign-in-modal">Sign in</div>
            <ul class="jobs-search__results-list">
              <li class="base-search-card" data-entity-urn="urn:li:jobPosting:12">
                <h3>Engineer</h3><a href="/company/example">Example</a>
              </li>
              <li class="job-card-container" data-job-id="34">
                <a href="/jobs/view/dev-34"><span class="sr-only">Developer</span></a>
              </li>
              <li class="job-search-card" data-entity-urn="urn:li:jobPosting:56">
                <a href="/jobs/view/78">Another</a><h3>Wrong ID</h3>
              </li>
              <li class="job-search-card" data-entity-urn="urn:li:jobPosting:81" data-job-id="82">
                <a href="/jobs/view/81">Invalid</a><h3>Mismatch</h3>
              </li>
              <li class="job-search-card" data-entity-urn="urn:li:jobPosting:89">
                <a href="https://example.org/jobs/view/89">Another</a><h3>External</h3>
              </li>
            </ul>
            <div class="job-search-card"><a href="/jobs/view/90"></a><h3>Recommended</h3></div>"#,
        );
        assert_eq!(page.count, 5);
        assert_eq!(page.cards.len(), 2);
        assert_eq!(page.cards[0].company, "Example");
        assert_eq!(page.cards[1].title, "Developer");
    }

    #[tokio::test]
    async fn pagination_counts_duplicate_slots_and_preserves_cards_on_a_login_page() {
        let html = format!(
            r#"<span class="results-context-header__job-count">1,000+</span>
            <div class="job-search-card" data-entity-urn="urn:li:jobPosting:123">
              <h3>Rust Developer</h3><span class="job-search-card__location">Berlin, Germany</span>
            </div><div class="job-search-card" data-entity-urn="urn:li:jobPosting:123"><h3>Duplicate</h3></div>
            <div class="job-search-card" data-entity-urn="urn:li:jobPosting:456"><h3>Developer</h3></div>{INDEX}"#
        );
        let result = collect(search_url("Rust", 10).unwrap(), 10, &HashSet::new(), &HashSet::new(), async |url| {
            if url.path() == MORE {
                assert_eq!(url.query(), Some("keywords=Rust&start=3"));
                Ok(br#"<meta name="pageKey" content="authwall"><div class="no-results"></div>"#.to_vec())
            } else {
                Ok(html.as_bytes().to_vec())
            }
        }).await.unwrap();
        assert_eq!(result.rows.len(), 2);
        assert_eq!(result.rows[0].title, "Rust Developer");
        assert_eq!(result.rows[0].company, "Example");
        assert_eq!(
            result.rows[0].metadata.as_ref().unwrap().location,
            "Berlin, Germany"
        );
        assert!(!result.complete);
        assert_eq!(result.message.as_deref(), Some(ACCESS));
    }

    #[tokio::test]
    async fn search_to_queue_and_import_survives_reopening_without_duplicates() {
        use crate::store::{self, intake, linkedin_searches as queue};
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("test.sqlite");
        let mut db = store::open(&path).unwrap();
        queue::save(&db, None, "Rust", 30, 10, true, 1).unwrap();
        let id = queue::due(&db, 1801).unwrap()[0];
        let claim = queue::claim(&db, id, 1801, false).unwrap().unwrap();
        let mut rows = parse(INDEX).cards;
        queue::finish(&mut db, &claim, 1802, &rows, true, None).unwrap();
        let mut detail = queue::next_detail(&db, 1803).unwrap().unwrap();
        let url = Url::parse(&detail.draft.url).unwrap();
        assert_eq!(url.as_str(), canonical_posting("123"));
        let data =
            posting::read_posting(&url, br#"<section id="job-details">Write Rust.</section>"#)
                .unwrap()
                .unwrap();
        apply_details(&mut detail.draft, data);
        rows[0] = detail.draft.clone();
        assert!(queue::finish_detail(&mut db, &detail, 1804).unwrap());
        drop(db);
        let mut db = store::open(&path).unwrap();
        let saved = queue::inbox(&db, id).unwrap();
        assert_eq!(saved, rows);
        let imported = intake::save(&mut db, &saved[0]).unwrap();
        drop(db);
        let mut db = store::open(&path).unwrap();
        let source = intake::source(&db, imported.id).unwrap().unwrap();
        assert_eq!(source.description, "Write Rust.");
        assert_eq!(source.url, canonical_posting("123"));
        assert_eq!(intake::save(&mut db, &saved[0]).unwrap().id, imported.id);
        assert_eq!(queue::inbox(&db, id).unwrap(), rows[1..]);
    }
}
