use super::*;
use serde_json::{Value, json};

fn vacancy(id: u64) -> Value {
    json!({
        "vacancyId": id,
        "name": "Engineer",
        "company": {"name": "Example"},
        "closedForApplicants": false,
        "snippet": {"req": "Learn <highlighttext>Rust</highlighttext>", "resp": "Build an editor"}
    })
}

fn html(state: &Value) -> Vec<u8> {
    let encoded = state
        .to_string()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&#34;");
    format!(r#"<html><body><template style="display:none" id="HH-Lux-InitialState">{encoded}</template></body></html>"#)
        .into_bytes()
}

fn search(rows: &[Value]) -> Vec<u8> {
    html(&json!({"vacancySearchResult": {"vacancies": rows}}))
}

fn detail(row: Value) -> Vec<u8> {
    html(&json!({"vacancyView":{"vacancyFull":{"vacancy":row}}}))
}

#[test]
fn validates_hh_urls_and_preserves_public_filters_and_region() {
    let input = "https://spb.hh.ru/search/vacancy?text=C%2B%2B&area=1&area=2&search_period=3&currency_code=RUR&page=4&order_by=salary_desc&search_session_id=example&from=SIMILAR_QUERY";
    let manual = endpoint(input, 5).unwrap();
    assert_eq!(
        manual.url.as_str(),
        "https://spb.hh.ru/search/vacancy?text=C%2B%2B&area=1&area=2&search_period=3&currency_code=RUR&page=4&order_by=salary_desc&enable_snippets=true"
    );
    let pasted_page = endpoint(
        "https://hh.ru/search/vacancy?text=Rust&page=1&items_on_page=100",
        20,
    )
    .unwrap();
    assert_eq!(
        pasted_page.url.query(),
        Some("text=Rust&page=1&items_on_page=100&enable_snippets=true")
    );
    assert_eq!(
        endpoint("https://www.hh.ru/search/vacancy?text=Rust", 20)
            .unwrap()
            .url
            .host_str(),
        Some("hh.ru")
    );
    assert_eq!(
        endpoint("Rust & SQL", 100).unwrap().url.as_str(),
        "https://hh.ru/search/vacancy?text=Rust+%26+SQL&items_on_page=100&enable_snippets=true"
    );
    let query = endpoint("https://spb.hh.ru/vacancy/56?from=search", 8).unwrap();
    assert_eq!(query.url.as_str(), "https://hh.ru/vacancy/56");
    assert_eq!(query.vacancy, Some(56));
    for invalid in [
        "",
        "https://hh.ru.example/vacancy/56",
        "https://third.example@hh.ru/vacancy/56",
        "http://hh.ru/vacancy/56",
        "https://hh.ru:9443/vacancy/56",
        "https://hh.ru/vacancy/56/details",
        "https://hh.ru/vacancy/+56",
        "https://hh.ru/search/vacancy?access_token=private",
        "//hh.ru/vacancy/5",
    ] {
        assert!(endpoint(invalid, 2).is_err(), "{invalid}");
    }
}

#[test]
fn schedules_check_the_latest_results_without_credentials() {
    let input = "https://spb.hh.ru/search/vacancy?text=C%2B%2B&area=2&page=4&order_by=salary_desc&items_on_page=100";
    let saved = scheduled_query(input, 25).unwrap();
    assert_eq!(
        saved.url.as_str(),
        "https://spb.hh.ru/search/vacancy?text=C%2B%2B&area=2&enable_snippets=true&items_on_page=25&order_by=publication_time"
    );
    assert!(validate_scheduled_search("Rust", 5).is_ok());
    assert!(validate_scheduled_search("https://hh.ru/vacancy/56", 5).is_err());
    assert!(validate_scheduled_search("Rust", 0).is_err());

    let req = request(&saved).unwrap().build().unwrap();
    assert_eq!(req.headers()["Accept"], "text/html");
    for name in ["Authorization", "HH-User-Agent", "Cookie"] {
        assert!(!req.headers().contains_key(name));
    }
    assert!(response_error(StatusCode::FORBIDDEN).contains(ACCESS));
    assert!(response_error(StatusCode::FOUND).contains(ACCESS));
}

#[test]
fn extracts_snippets_and_skips_closed_archived_and_duplicate_results() {
    let mut closed = vacancy(2);
    closed["closedForApplicants"] = json!(true);
    let mut archived = vacancy(3);
    archived["status"] = json!({"archived": true});
    let rows = listings(
        &endpoint("Rust", 2).unwrap(),
        &search(&[
            closed,
            archived,
            vacancy(4),
            vacancy(4),
            vacancy(5),
            vacancy(6),
        ]),
        2,
    )
    .unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].url, "https://hh.ru/vacancy/4");
    assert_eq!(rows[1].url, "https://hh.ru/vacancy/5");
    assert_eq!(rows[0].description, "Learn Rust\n\nBuild an editor");
    assert!(rows[0].skills.is_empty());
}

#[test]
fn reads_scheduled_results_with_empty_work_format_groups() {
    let mut missing_format = vacancy(4);
    missing_format["area"] = json!({"name": "Красноярск"});
    missing_format["workFormats"] = json!([{}]);
    let mut known_format = vacancy(5);
    known_format["workFormats"] = json!([{}, {"workFormatsElement": ["HYBRID"]}]);

    let query = scheduled_query("PHP", 100).unwrap();
    let rows = listings(&query, &search(&[missing_format, known_format]), 100).unwrap();

    assert_eq!(rows.len(), 2);
    let metadata = rows[0].metadata.as_ref().unwrap();
    assert_eq!(metadata.location, "Красноярск");
    assert!(metadata.work_format.is_empty());
    assert_eq!(rows[1].metadata.as_ref().unwrap().work_format, "hybrid");
}

#[test]
fn extracts_full_description_and_skills_from_the_requested_posting() {
    let mut row = vacancy(4);
    row["description"] = json!("<p>Full role &amp; scope. C++ &lt; 20.</p>");
    row["keySkills"] = json!(["C++", "Rust"]);
    row["workFormats"] = json!(["REMOTE"]);
    let body = detail(row);
    let listing = listings(&endpoint("https://hh.ru/vacancy/4", 1).unwrap(), &body, 1)
        .unwrap()
        .pop()
        .unwrap();
    assert_eq!(listing.description, "Full role & scope. C++ < 20.");
    assert_eq!(listing.company, "Example");
    assert_eq!(listing.skills, ["C++", "Rust"]);
    assert_eq!(listing.metadata.unwrap().work_format, "remote");
    assert!(listings(&endpoint("https://hh.ru/vacancy/5", 1).unwrap(), &body, 1).is_err());
}

#[test]
fn keeps_structured_conditions_and_payment_frequency_separate() {
    let mut row = vacancy(6);
    row["area"] = json!({"id":54, "name":"Красноярск"});
    row["workFormats"] = json!([{"workFormatsElement":["HYBRID"]}]);
    row["employmentForm"] = json!("PART");
    row["compensation"] = json!({
        "from": 90_000, "perModeFrom": 100_000, "perModeTo": 150_000,
        "currencyCode": "RUR", "gross": false, "mode": "MONTH", "frequency": "TWICE_PER_MONTH"
    });
    let mut jobs = listings(&endpoint("Rust", 1).unwrap(), &search(&[row]), 1).unwrap();
    let metadata = jobs.pop().unwrap().metadata.unwrap();
    assert_eq!(metadata.location, "Красноярск");
    assert_eq!(metadata.work_format, "hybrid");
    assert_eq!(metadata.employment_type.as_deref(), Some("partTime"));
    assert_eq!(metadata.salary_min, Some(100_000));
    assert_eq!(metadata.salary, Some(150_000));
    assert_eq!(metadata.currency, "RUB");
    assert_eq!(metadata.period, "month");
    assert!(metadata.salary_net);
}

#[test]
fn keeps_ambiguous_formats_and_unsupported_pay_periods_empty() {
    let mut row = vacancy(6);
    row["employmentForm"] = json!("FULL");
    row["internship"] = json!(true);
    row["workFormats"] = json!(["ON_SITE", "HYBRID"]);
    row["compensation"] =
        json!({"from":5000, "to":6000, "currencyCode":"EUR", "gross":true, "mode":"SHIFT"});
    let metadata = serde_json::from_value::<Vacancy>(row)
        .unwrap()
        .metadata()
        .unwrap();
    assert_eq!(metadata.employment_type.as_deref(), Some("internship"));
    assert!(metadata.work_format.is_empty());
    assert!(metadata.salary_min.is_none());
}

#[test]
fn distinguishes_empty_results_from_interrupted_or_unrecognized_pages() {
    let query = endpoint("Rust", 1).unwrap();
    assert!(listings(&query, &search(&[]), 1).unwrap().is_empty());
    assert_eq!(listings(&query, b"<html></html>", 1).unwrap_err(), FORMAT);
    assert_eq!(
        listings(&query, b"<form action='/captcha'></form>", 1).unwrap_err(),
        CAPTCHA
    );
}

#[test]
fn captcha_takes_priority_over_a_rate_limit_message_only_for_an_explicit_form() {
    let cooldown = "hh.ru HTTP 429";
    assert_eq!(
        blocked_message(b"<form action='/captcha'></form>", cooldown.into()),
        CAPTCHA
    );
    assert_eq!(
        blocked_message(b"Too many requests", cooldown.into()),
        cooldown
    );
    assert_eq!(blocked_message(b"", cooldown.into()), cooldown);
}

#[test]
fn captcha_precedes_embedded_search_or_posting_data_but_plain_text_is_harmless() {
    let mut row = vacancy(23);
    row["description"] = json!("Build CAPTCHA widgets");
    for (input, mut page) in [
        ("Rust", search(&[row.clone()])),
        ("https://hh.ru/vacancy/23", detail(row)),
    ] {
        let query = endpoint(input, 1).unwrap();
        assert_eq!(listings(&query, &page, 1).unwrap().len(), 1);
        page.extend_from_slice(b"<input name='captchaText'>");
        assert_eq!(listings(&query, &page, 1).unwrap_err(), CAPTCHA);
    }
}

#[test]
fn scheduled_hh_draft_preserves_the_employer_link_before_flattening_markup() {
    let mut direct = vacancy(1);
    direct["responseUrl"] = json!("https://jobs.example.org/apply/47");
    let mut anchored = vacancy(2);
    anchored["snippet"]["resp"] =
        json!(r#"<p><a href="https://jobs.example.org/jobs/8">Откликнуться</a></p>"#);
    let mut plain = vacancy(3);
    plain["description"] = json!("<p>https://jobs.example.org/jobs/9</p>");
    let found = listings(
        &scheduled_query("Rust", 3).unwrap(),
        &search(&[direct, anchored, plain]),
        3,
    )
    .unwrap();
    let links: Vec<_> = found
        .iter()
        .map(|row| row.application_url.as_deref().unwrap())
        .collect();
    assert_eq!(
        links,
        [
            "https://jobs.example.org/apply/47",
            "https://jobs.example.org/jobs/8",
            "https://jobs.example.org/jobs/9"
        ]
    );
    assert_eq!(found[1].url, "https://hh.ru/vacancy/2");
    assert_eq!(found[1].description, "Learn Rust\n\nОткликнуться");
}

#[test]
fn published_day_uses_the_posting_date_and_ignores_missing_or_malformed_metadata() {
    let mut first = vacancy(1);
    first["publicationTime"] = json!("2026-12-01T00:30:00+0700");
    let mut second = vacancy(2);
    second["publicationDate"] = json!({"@date":"2026-12-02"});
    let mut third = vacancy(3);
    third["publicationTime"] = json!("yesterday");
    third["updatedAt"] = json!("2026-12-03");
    let rows = listings(
        &endpoint("Rust", 3).unwrap(),
        &search(&[first, second, third]),
        3,
    )
    .unwrap();
    assert_eq!(rows[0].published_at.as_deref(), Some("2026-12-01"));
    assert_eq!(rows[1].published_at.as_deref(), Some("2026-12-02"));
    assert!(rows[2].published_at.is_none());
}
