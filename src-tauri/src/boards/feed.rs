use super::{FORMAT, Listing, field, plain};
use reqwest::Url;
use roxmltree::Node;
use serde_json::Value;

fn link(base: &Url, value: &str) -> String {
    if value.trim().is_empty() {
        return String::new();
    }
    base.join(value.trim())
        .ok()
        .filter(|u| {
            matches!(u.scheme(), "https" | "http")
                && u.host().is_some()
                && u.username().is_empty()
                && u.password().is_none()
        })
        .map(String::from)
        .unwrap_or_default()
}

fn element_text<'a>(node: Node<'a, 'a>, tag: &str) -> Option<&'a str> {
    node.children().find(|n| n.tag_name().name() == tag)?.text()
}

fn xml_listing(node: Node<'_, '_>, base: &Url) -> Listing {
    let href = node
        .children()
        .filter(|n| n.tag_name().name() == "link")
        .find(|n| n.attribute("rel").is_none_or(|rel| rel == "alternate"))
        .and_then(|n| n.attribute("href").or_else(|| n.text()))
        .unwrap_or_default();
    let description = ["encoded", "content", "description", "summary"]
        .into_iter()
        .flat_map(|tag| {
            node.children().filter(move |n| {
                n.tag_name().name() == tag
                    && n.tag_name().namespace() != Some("http://search.yahoo.com/mrss/")
                    && n.tag_name().namespace() != Some("http://search.yahoo.com/mrss")
            })
        })
        .map(|n| {
            n.descendants()
                .filter(Node::is_text)
                .filter_map(|c| c.text())
                .collect::<Vec<_>>()
                .join(" ")
        })
        .find(|text| !text.trim().is_empty())
        .unwrap_or_default();
    Listing {
        title: element_text(node, "title")
            .unwrap_or_default()
            .trim()
            .into(),
        company: element_text(node, "companyName").unwrap_or_default().into(),
        skills: vec![],
        description: plain(&description),
        url: link(base, href),
        application_url: None,
        published_at: ["published", "pubDate", "date"]
            .into_iter()
            .find_map(|tag| element_text(node, tag).and_then(super::feed_date)),
        metadata: None,
    }
}

fn is_job(row: &Value) -> bool {
    let is_job_type = |s: &str| {
        matches!(
            s,
            "JobPosting" | "https://schema.org/JobPosting" | "http://schema.org/JobPosting"
        )
    };
    row["@type"].as_str().is_some_and(is_job_type)
        || row["@type"]
            .as_array()
            .is_some_and(|ts| ts.iter().filter_map(Value::as_str).any(is_job_type))
}

fn json_jobs(
    row: &Value,
    base: &Url,
    result: &mut Vec<Listing>,
    filter: &str,
    limit: usize,
    count: &mut usize,
) {
    if result.len() >= limit && *count > 1 {
        return;
    }
    if is_job(row) {
        *count += 1;
        let title = field(row, "title").trim();
        if result.len() < limit && !title.is_empty() && title.to_lowercase().contains(filter) {
            let skills = match &row["skills"] {
                Value::String(s) => s.split(',').map(str::trim).map(String::from).collect(),
                Value::Array(items) => items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(String::from)
                    .collect(),
                _ => vec![],
            };
            result.push(Listing {
                title: title.into(),
                company: field(&row["hiringOrganization"], "name").into(),
                skills,
                description: plain(field(row, "description")),
                url: link(base, field(row, "url")),
                application_url: None,
                published_at: super::publication_day(&row["datePosted"]),
                metadata: None,
            });
        }
        return;
    }
    match row {
        Value::Array(items) => {
            for item in items {
                json_jobs(item, base, result, filter, limit, count);
            }
        }
        Value::Object(map) => {
            for item in map.values() {
                json_jobs(item, base, result, filter, limit, count);
            }
        }
        _ => {}
    }
}

pub(super) fn read(
    base: &Url,
    bytes: &[u8],
    filter: &str,
    limit: usize,
) -> Result<Vec<Listing>, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| FORMAT)?;
    let options = roxmltree::ParsingOptions {
        nodes_limit: 200_000,
        ..Default::default()
    };
    if let Ok(xml) = roxmltree::Document::parse_with_options(text, options)
        && matches!(xml.root_element().tag_name().name(), "rss" | "RDF" | "feed")
    {
        return Ok(xml
            .descendants()
            .filter(|n| matches!(n.tag_name().name(), "entry" | "item"))
            .map(|n| xml_listing(n, base))
            .filter(|row| !row.title.is_empty() && row.title.to_lowercase().contains(filter))
            .take(limit)
            .collect());
    }
    job_postings(base, text, filter, limit).ok_or_else(|| {
        "На странице нет ленты RSS/Atom или разметки JobPosting. Вставьте текст объявления. / No RSS/Atom feed or JobPosting markup found. Paste the vacancy text.".into()
    })
}

pub(crate) fn job_postings(
    base: &Url,
    html: &str,
    filter: &str,
    limit: usize,
) -> Option<Vec<Listing>> {
    let doc = dom_query::Document::from(html);
    let scripts = doc.select("script[type='application/ld+json']");
    let mut result = Vec::new();
    let mut count = 0;
    for script in scripts.iter() {
        if let Ok(value) = serde_json::from_str::<Value>(&script.text()) {
            json_jobs(&value, base, &mut result, filter, limit, &mut count);
        }
        if result.len() == limit && count > 1 {
            break;
        }
    }
    if count == 0 {
        return None;
    }
    // A shared page URL cannot identify individual postings on a collection page.
    if count == 1
        && let Some(job) = result.first_mut()
        && job.url.is_empty()
    {
        job.url = base.as_str().to_owned();
    }
    Some(result)
}
