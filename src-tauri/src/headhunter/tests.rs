use super::*;
use serde_json::{Value, json};

fn vacancy(id: &str) -> Value {
    json!({
        "id":id,"name":"Rust Developer","employer":{"name":"Example"},
        "closed_for_applicants":false,
        "snippet":{"requirement":"Learn <highlighttext>Rust</highlighttext>","responsibility":"Build an editor"}
    })
}

#[test]
fn public_link_search_filters_and_text_are_bound_to_api() {
    let query = endpoint(
        "https://spb.hh.ru/search/vacancy?text=C%2B%2B&area=1&area=2&hhtmFrom=x",
        5,
    )
    .unwrap();
    assert_eq!(
        query.endpoint.as_str(),
        "https://api.hh.ru/vacancies?text=C%2B%2B&area=1&area=2&per_page=5"
    );
    let query = endpoint("Rust & SQL", 1).unwrap();
    assert_eq!(
        query.endpoint.as_str(),
        "https://api.hh.ru/vacancies?text=Rust+%26+SQL&per_page=1"
    );
    let query = endpoint("https://hh.ru/vacancy/56?from=search", 8).unwrap();
    assert_eq!(query.endpoint.as_str(), "https://api.hh.ru/vacancies/56");
    assert_eq!(query.vacancy.as_deref(), Some("56"));
    for invalid in [
        "https://hh.ru.example/vacancy/56",
        "https://third.example@hh.ru/vacancy/56",
        "http://hh.ru/vacancy/56",
        "https://hh.ru:9443/vacancy/56",
        "https://hh.ru/vacancy/56/details",
        "https://hh.ru/search/vacancy?access_token=private",
        "//hh.ru/vacancy/5",
    ] {
        assert!(endpoint(invalid, 2).is_err(), "{invalid}");
    }
}

#[test]
fn request_identifies_app_and_keeps_optional_token_in_authorization_header() {
    let query = endpoint("Rust", 1).unwrap();
    let req = request(&query, "dev@example.com", "sample")
        .unwrap()
        .build()
        .unwrap();
    assert_eq!(
        req.headers()["HH-User-Agent"],
        format!(
            "CareerAssist/{} (dev@example.com)",
            env!("CARGO_PKG_VERSION")
        )
    );
    assert_eq!(req.headers()["Authorization"], "Bearer sample");
    assert!(!req.url().as_str().contains("sample"));
    let anon = request(&query, "dev@example.com", "")
        .unwrap()
        .build()
        .unwrap();
    assert!(!anon.headers().contains_key("Authorization"));
    assert!(request(&query, "", "").is_err());
    assert!(request(&query, "injected@example.com\nHeader:x", "").is_err());
    assert!(request(&query, "dev@example.com", "bad\ntoken").is_err());
    assert!(response_error(StatusCode::FORBIDDEN).contains("403"));
    assert!(response_error(StatusCode::TOO_MANY_REQUESTS).contains("429"));
}

#[test]
fn search_returns_public_snippets_and_detail_returns_full_text_and_skills() {
    let mut private = vacancy("2");
    private["closed_for_applicants"] = json!(true);
    let mut archived = vacancy("3");
    archived["archived"] = json!(true);
    let raw = json!({"items":[private,archived,vacancy("4"),vacancy("5")]});
    let rows = listings(
        &endpoint("Rust", 1).unwrap(),
        &serde_json::to_vec(&raw).unwrap(),
        1,
    )
    .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].url, "https://hh.ru/vacancy/4");
    assert_eq!(rows[0].description, "Learn Rust\n\nBuild an editor");
    assert!(rows[0].skills.is_empty());
    let mut detail = vacancy("4");
    detail["description"] = json!("<p>Full role &amp; scope</p>");
    detail["key_skills"] = json!([{"name":"C++"}]);
    let bytes = serde_json::to_vec(&detail).unwrap();
    let row = listings(&endpoint("https://hh.ru/vacancy/4", 1).unwrap(), &bytes, 1)
        .unwrap()
        .pop()
        .unwrap();
    assert_eq!(row.description, "Full role & scope");
    assert_eq!(row.company, "Example");
    assert_eq!(row.skills, ["C++"]);
    assert!(listings(&endpoint("https://hh.ru/vacancy/5", 1).unwrap(), &bytes, 1).is_err());
}
