//! Resolve only employer links published for this vacancy. The hh.ru response form
//! and employer profile pages are separate destinations.
use dom_query::Document;
use reqwest::{Client, Url, redirect, retry};
use serde::Deserialize;
use std::time::Duration;
use tauri::AppHandle;

pub(super) const HH_ONLY: &str = "Внешняя форма не указана. Отклик доступен на hh.ru. / No external application link. Apply on hh.ru.";
pub(super) enum Problem {
    HhOnly,
    Skip(String),
    Retry(String),
}

pub(crate) fn employer_url(value: &str) -> Option<Url> {
    let mut url = Url::parse(value.trim()).ok()?;
    let domain = url.domain()?.trim_end_matches('.').to_ascii_lowercase();
    if url.scheme() != "https"
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
        || value.len() > 4096
        || value.chars().any(char::is_control)
        || !domain.contains('.')
        || [
            "hh.ru",
            "hh.kz",
            "hh1.az",
            "hh.uz",
            "hh.ua",
            "hh.kg",
            "headhunter.kg",
            "headhunter.ge",
            "rabota.by",
            "zarplata.ru",
            "hhcdn.ru",
        ]
        .iter()
        .any(|host| domain == *host || domain.ends_with(&format!(".{host}")))
    {
        return None;
    }
    url.set_fragment(None);
    Some(url)
}

fn job_path(url: &Url) -> bool {
    let parts: Vec<_> = url
        .path_segments()
        .into_iter()
        .flatten()
        .filter(|p| !p.is_empty())
        .collect();
    parts.windows(2).any(|pair| {
        matches!(
            pair[0],
            "job"
                | "jobs"
                | "vacancy"
                | "vacancies"
                | "position"
                | "positions"
                | "opening"
                | "openings"
        )
    }) || matches!(
        url.domain(),
        Some("jobs.lever.co" | "jobs.eu.lever.co" | "jobs.ashbyhq.com")
    ) && parts.len() >= 2
}

fn apply_label(text: &str) -> bool {
    let normalized = text
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    matches!(
        normalized.trim_end_matches([':', '.', '!', ' ']),
        "apply"
            | "apply now"
            | "apply here"
            | "apply for this job"
            | "apply on company website"
            | "job posting"
            | "job description"
            | "job link"
            | "вакансия"
            | "подробнее о вакансии"
            | "откликнуться"
            | "подать заявку"
            | "отправить резюме"
            | "откликнуться на сайте"
            | "откликнуться на сайте работодателя"
            | "вакансия на сайте"
            | "вакансия на сайте компании"
            | "ссылка на вакансию"
    )
}

fn select_link(direct: Option<&str>, description: &str, title: &str) -> Result<String, Problem> {
    if let Some(direct) = direct.filter(|s| !s.trim().is_empty())
        && let Some(url) = employer_url(direct)
    {
        return Ok(url.into());
    }
    let doc = Document::fragment(description);
    let mut links = std::collections::BTreeSet::new();
    for a in doc.select("a[href]").iter() {
        let Some(link) = a.attr("href").as_deref().and_then(employer_url) else {
            continue;
        };
        let label = a.text();
        if apply_label(&label)
            || (job_path(&link)
                && !title.is_empty()
                && label.trim().to_lowercase() == title.trim().to_lowercase())
        {
            links.insert(String::from(link));
        }
    }
    // A plain-text apply instruction can also point to a specific job page.
    for line in doc.formatted_text().lines() {
        if let Some((label, path)) = line.split_once("https://")
            && (label.trim().is_empty()
                || apply_label(label.trim_end_matches([' ', ':', '—', '-'])))
            && !path.chars().any(char::is_whitespace)
            && let Some(link) =
                employer_url(&format!("https://{}", path.trim().trim_end_matches('.')))
                    .filter(job_path)
        {
            links.insert(String::from(link));
        }
    }
    match links.len() {
        0 => Err(Problem::HhOnly),
        1 => Ok(links.pop_first().unwrap()),
        _ => Err(Problem::Skip("В вакансии несколько разных ссылок для отклика. / Posting contains multiple application links.".into())),
    }
}

pub(crate) fn from_posting(direct: Option<&str>, description: &str, title: &str) -> Option<String> {
    select_link(direct, description, title).ok()
}

#[derive(Deserialize)]
struct Detail {
    id: String,
    #[serde(default)]
    name: String,
    archived: bool,
    #[serde(default)]
    closed_for_applicants: bool,
    response_url: Option<String>,
    description: Option<String>,
}

pub(super) fn hh_id(value: &str) -> Option<&str> {
    let id = value.strip_prefix("https://hh.ru/vacancy/")?;
    (!id.is_empty() && id.len() <= 20 && id.bytes().all(|b| b.is_ascii_digit())).then_some(id)
}

fn detail_url(bytes: &[u8], id: &str) -> Result<(String, Option<String>), Problem> {
    let detail: Detail = serde_json::from_slice(bytes).map_err(|_| {
        Problem::Retry(
            "Не удалось прочитать карточку hh.ru. / Could not read the hh.ru posting.".into(),
        )
    })?;
    if detail.id != id || detail.archived || detail.closed_for_applicants {
        return Err(Problem::Skip(
            "Вакансия недоступна для отклика. / This vacancy is unavailable.".into(),
        ));
    }
    let url = select_link(
        detail.response_url.as_deref(),
        detail.description.as_deref().unwrap_or_default(),
        &detail.name,
    )?;
    let description = detail
        .description
        .as_deref()
        .map(crate::boards::plain)
        .filter(|text| !text.trim().is_empty());
    Ok((url, description))
}

pub(super) async fn lookup(
    app: &AppHandle,
    hh_url: &str,
) -> Result<(String, Option<String>), Problem> {
    let id = hh_id(hh_url).ok_or_else(|| {
        Problem::Skip("Некорректная ссылка hh.ru. / Invalid hh.ru posting.".into())
    })?;
    let network = || {
        Problem::Retry("Не удалось получить вакансию через API hh.ru. / Could not reach the hh.ru vacancy API.".into())
    };
    let client = Client::builder()
        .no_proxy()
        .redirect(redirect::Policy::none())
        .retry(retry::never())
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|_| network())?;
    let agent = concat!(
        "CareerAssist/",
        env!("CARGO_PKG_VERSION"),
        " (https://github.com/ScarletVIS/CareerAssist)"
    );
    let mut request = client
        .get(format!("https://api.hh.ru/vacancies/{id}"))
        .header("HH-User-Agent", agent)
        .header("User-Agent", agent);
    if let Ok(token) = std::env::var("CAREERASSIST_HH_READ_TOKEN")
        && !token.trim().is_empty()
    {
        request = request.bearer_auth(token.trim());
    }
    let permit = crate::source_requests::HH
        .acquire()
        .await
        .map_err(Problem::Retry)?;
    let response = request.send().await.map_err(|_| network())?;
    permit.check(&response, app).map_err(Problem::Retry)?;
    match response.status().as_u16() {
        200 => detail_url(&crate::boards::response_bytes(response).await.map_err(Problem::Retry)?,id),
        404|410 => Err(Problem::Skip("Вакансия снята или недоступна на hh.ru. / Vacancy unavailable on hh.ru.".into())),
        401|403 => Err(Problem::Retry("API hh.ru ограничил чтение карточки. Проверьте доступ к API и CAREERASSIST_HH_READ_TOKEN. / hh.ru denied vacancy access. Check API access and CAREERASSIST_HH_READ_TOKEN.".into())),
        _ => Err(network()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selects_one_job_destination_and_prefers_the_official_response_url() {
        let html = r#"<a href="https://sample.org/about">About</a><a href="https://sample.org/jobs/5">Role</a>"#;
        assert_eq!(
            from_posting(None, html, "Role").as_deref(),
            Some("https://sample.org/jobs/5")
        );
        assert_eq!(
            from_posting(Some("https://ats.example/apply?id=4"), html, "Role").as_deref(),
            Some("https://ats.example/apply?id=4")
        );
        assert!(
            from_posting(
                None,
                &format!(r#"{html}<a href="https://sample.org/jobs/6">Apply</a>"#),
                "Role"
            )
            .is_none()
        );
        assert!(from_posting(None,r#"<a href="https://spb.hh.ru./vacancy/1">Apply</a><a href="https://sample.org/">About</a>"#,"Role").is_none());
        assert!(hh_id("https://hh.ru/vacancy/1?next=x").is_none());
    }
    #[test]
    fn keeps_requirements_from_the_verified_posting() {
        let data = br#"{"id":"1","archived":false,"response_url":"https://jobs.example/apply","description":"<p>Experience with Rust</p>"}"#;
        let Ok((_, Some(full))) = detail_url(data, "1") else {
            panic!()
        };
        assert_eq!(full, "Experience with Rust");
    }

    #[test]
    fn rejects_archived_wrong_or_hh_only_detail() {
        for data in [
            r#"{"id":"2","archived":false,"response_url":"https://jobs.example/apply"}"#,
            r#"{"id":"1","archived":true,"response_url":"https://jobs.example/apply"}"#,
            r#"{"id":"1","archived":false,"apply_alternate_url":"https://hh.ru/applicant/vacancy_response?vacancyId=1"}"#,
        ] {
            assert!(matches!(
                detail_url(data.as_bytes(), "1"),
                Err(Problem::Skip(_) | Problem::HhOnly)
            ));
        }
    }
}
