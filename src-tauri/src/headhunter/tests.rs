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
fn scheduled_search_always_checks_the_newest_page_and_requires_valid_contact() {
    let input =
        "https://spb.hh.ru/search/vacancy?text=C%2B%2B&area=1&area=2&page=4&order_by=salary_desc";
    let saved = scheduled_query(input, 5).unwrap();
    assert_eq!(
        saved.endpoint.query(),
        Some("text=C%2B%2B&area=1&area=2&per_page=5&order_by=publication_time")
    );
    assert_eq!(
        endpoint(input, 5).unwrap().endpoint.query(),
        Some("text=C%2B%2B&area=1&area=2&page=4&order_by=salary_desc&per_page=5")
    );
    assert!(validate_scheduled_search(input, "dev@example.test", "", 5).is_ok());
    assert!(validate_scheduled_search(input, "", "", 5).is_err());
    assert!(validate_scheduled_search(input, "dev@example.test", "bad token", 5).is_err());
    assert!(
        validate_scheduled_search("https://hh.ru/vacancy/56", "dev@example.test", "sample", 5)
            .is_err()
    );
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

#[test]
fn imports_structured_conditions_and_keeps_payment_frequency_separate() {
    let mut row = vacancy("6");
    row["area"] = json!({"id":"54","name":"Красноярск"});
    row["work_format"] = json!([{"id":"HYBRID","name":"Гибрид"}]);
    row["employment_form"] = json!({"id":"FULL","name":"Полная"});
    row["salary"] = json!({"from":90_000,"to":null,"currency":"RUR","gross":true});
    row["salary_range"] = json!({
        "from":100_000,"to":150_000,"currency":"RUR","gross":false,
        "mode":{"id":"MONTH"},"frequency":{"id":"TWICE_PER_MONTH"}
    });
    let raw = serde_json::to_vec(&json!({"items":[row]})).unwrap();
    let report = listings(&endpoint("Rust", 1).unwrap(), &raw, 1).unwrap();
    let metadata = report[0].metadata.as_ref().unwrap();
    assert_eq!(metadata.location, "Красноярск");
    assert_eq!(metadata.work_format, "hybrid");
    assert_eq!(metadata.employment_type.as_deref(), Some("fullTime"));
    assert_eq!(metadata.salary_min, Some(100_000));
    assert_eq!(metadata.salary, Some(150_000));
    assert_eq!(metadata.currency, "RUB");
    assert_eq!(metadata.period, "month");
    assert!(metadata.salary_net);
}

#[test]
fn imports_supported_employment_types_without_other_metadata() {
    for (modern, legacy, internship, expected) in [
        (Some("PART"), Some("full"), Some(false), Some("partTime")),
        (Some("FULL"), Some("full"), Some(true), Some("internship")),
        (Some("FULL"), Some("probation"), None, Some("internship")),
        (None, Some("part"), None, Some("partTime")),
        (None, Some("full"), None, Some("fullTime")),
        (None, Some("probation"), None, Some("internship")),
        (Some("PROJECT"), Some("part"), None, None),
        (None, Some("volunteer"), None, None),
        (None, None, None, None),
    ] {
        let mut row = vacancy("6");
        row["employment_form"] = json!(modern.map(|id| json!({"id": id})));
        row["employment"] = json!(legacy.map(|id| json!({"id": id})));
        row["internship"] = json!(internship);
        let result = serde_json::from_value::<Vacancy>(row)
            .unwrap()
            .listing()
            .unwrap()
            .unwrap();
        assert_eq!(result.metadata.is_some(), expected.is_some());
        assert_eq!(
            result
                .metadata
                .as_ref()
                .and_then(|metadata| metadata.employment_type.as_deref()),
            expected
        );
    }
}

#[test]
fn imports_legacy_remote_schedule_and_leaves_unknown_conditions_empty() {
    let mut row = vacancy("6");
    row["schedule"] = json!({"id":"remote"});
    row["salary"] = json!({"from":null,"to":6000,"currency":"EUR","gross":true});
    let metadata = serde_json::from_value::<Vacancy>(row.clone())
        .unwrap()
        .metadata()
        .unwrap();
    assert_eq!(metadata.work_format, "remote");
    assert_eq!(metadata.salary, Some(6000));
    assert!(metadata.period.is_empty());

    row["work_format"] = json!([{"id":"REMOTE"},{"id":"ON_SITE"}]);
    row["salary_range"] = json!({"from":5000, "to":6000, "currency":"EUR","mode":{"id":"HOUR"}});
    assert!(
        serde_json::from_value::<Vacancy>(row)
            .unwrap()
            .metadata()
            .is_none()
    );
}
