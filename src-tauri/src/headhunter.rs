//! HH search yields requirement/responsibility snippets. A vacancy URL requests the
//! detail resource, which supplies the full description and structured key skills.
use crate::boards::{Listing, plain, response_bytes};
use crate::store::intake::Metadata;
use reqwest::{Client, RequestBuilder, StatusCode, Url, redirect, retry};
use serde::Deserialize;
use std::time::Duration;
use tauri::AppHandle;

const API: &str = "https://api.hh.ru/vacancies";
const INPUT: &str = "Введите запрос или HTTPS-ссылку hh.ru на вакансию или поиск. / Enter search terms or an HTTPS hh.ru vacancy or search URL.";
const CONTACT: &str = "Укажите контактную почту разработчика приложения hh.ru. / Enter the hh.ru application developer’s contact email.";
const FORMAT: &str = "Не удалось прочитать ответ hh.ru. / Unexpected hh.ru response.";
const NETWORK: &str = "Не удалось связаться с api.hh.ru. / Could not connect to api.hh.ru.";

struct Query {
    endpoint: Url,
    vacancy: Option<String>,
}

fn numeric_id(value: &str) -> bool {
    !value.is_empty() && value.len() <= 20 && value.bytes().all(|b| b.is_ascii_digit())
}

fn endpoint(input: &str, limit: u32) -> Result<Query, String> {
    let input = input.trim();
    if !(1..=100).contains(&limit)
        || input.is_empty()
        || input.len() > 4096
        || input.chars().any(char::is_control)
    {
        return Err(INPUT.into());
    }
    let mut endpoint = Url::parse(API).expect("fixed HTTPS API URL");
    if input.contains("://") || input.starts_with("//") {
        let link = Url::parse(input).map_err(|_| INPUT)?;
        if link.scheme() != "https"
            || !link
                .domain()
                .is_some_and(|h| h == "hh.ru" || h.ends_with(".hh.ru"))
            || link.port().is_some()
            || !link.username().is_empty()
            || link.password().is_some()
            || input.contains('\\')
        {
            return Err(INPUT.into());
        }
        let path = link.path().trim_end_matches('/');
        if let Some(id) = path.strip_prefix("/vacancy/").filter(|id| numeric_id(id)) {
            endpoint.set_path(&format!("/vacancies/{id}"));
            return Ok(Query {
                endpoint,
                vacancy: Some(id.into()),
            });
        }
        if path != "/search/vacancy" {
            return Err(INPUT.into());
        }
        for (key, value) in link.query_pairs() {
            let name = match key.as_ref() {
                "text" | "area" | "metro" | "search_field" | "experience" | "employment" | "schedule"
                | "professional_role" | "industry" | "employer_id" | "currency" | "salary" | "only_with_salary"
                | "period" | "date_from" | "date_to" | "order_by" | "page" | "label" | "work_format"
                | "employment_form" | "working_hours" | "work_schedule_by_days" | "excluded_text" | "no_magic" => key.as_ref(),
                "search_period" if value == "0" => continue,
                "search_period" => "period",
                "items_on_page" | "per_page" | "from" | "hhtmFrom" | "hhtmFromLabel" | "enable_snippets"
                | "ored_clusters" | "clusters" | "L_save_area" | "customDomain" => continue,
                k if k.starts_with("utm_") => continue,
                _ => return Err("В ссылке hh.ru есть неподдерживаемый фильтр. Введите запрос или измените ссылку. / Unsupported hh.ru search filter. Enter search terms or edit the URL.".into()),
            };
            if !value.is_empty() {
                endpoint.query_pairs_mut().append_pair(name, &value);
            }
        }
    } else {
        endpoint.query_pairs_mut().append_pair("text", input);
    }
    endpoint
        .query_pairs_mut()
        .append_pair("per_page", &limit.to_string());
    Ok(Query {
        endpoint,
        vacancy: None,
    })
}

fn scheduled_query(input: &str, limit: u32) -> Result<Query, String> {
    let mut query = endpoint(input, limit)?;
    if query.vacancy.is_some() {
        return Err("Для расписания введите запрос или ссылку на выдачу hh.ru. / Enter search terms or an hh.ru search URL for a schedule.".into());
    }
    let filters: Vec<_> = query
        .endpoint
        .query_pairs()
        .into_owned()
        .filter(|(name, _)| !matches!(name.as_str(), "page" | "order_by"))
        .collect();
    query
        .endpoint
        .query_pairs_mut()
        .clear()
        .extend_pairs(filters)
        .append_pair("order_by", "publication_time");
    Ok(query)
}

fn validate_credentials(contact: &str, token: &str) -> Result<(), String> {
    let contact = contact.trim();
    let (local, domain) = contact.split_once('@').ok_or(CONTACT)?;
    if local.is_empty()
        || domain.is_empty()
        || domain.contains('@')
        || contact.len() > 254
        || !contact
            .bytes()
            .all(|b| b.is_ascii_graphic() && !matches!(b, b'(' | b')' | b'\\'))
    {
        return Err(CONTACT.into());
    }
    let token = token.trim();
    if token.len() > 4096 || !token.bytes().all(|ch| ch.is_ascii_graphic()) {
        return Err(
            "Проверьте токен приложения hh.ru. / Check the hh.ru application token.".into(),
        );
    }
    Ok(())
}

pub(crate) fn validate_scheduled_search(
    input: &str,
    contact: &str,
    token: &str,
    limit: u32,
) -> Result<(), String> {
    scheduled_query(input, limit)?;
    validate_credentials(contact, token)
}

fn request(query: &Query, contact: &str, token: &str) -> Result<RequestBuilder, String> {
    validate_credentials(contact, token)?;
    let contact = contact.trim();
    let client = Client::builder()
        .no_proxy()
        .redirect(redirect::Policy::none())
        .retry(retry::never())
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|_| NETWORK)?;
    let request = client
        .get(query.endpoint.clone())
        .header(
            "HH-User-Agent",
            format!("CareerAssist/{} ({contact})", env!("CARGO_PKG_VERSION")),
        )
        .header("Accept", "application/json");
    let token = token.trim();
    Ok(if token.is_empty() {
        request
    } else {
        request.bearer_auth(token)
    })
}

fn response_error(status: StatusCode) -> String {
    let detail = match status {
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => {
            "Доступ отклонён. Проверьте токен приложения и контакт разработчика. При запросе CAPTCHA откройте hh.ru. / Access denied. Check the application token and developer contact. Open hh.ru if CAPTCHA is required."
        }
        StatusCode::TOO_MANY_REQUESTS => {
            "Достигнут лимит запросов. Попробуйте позже. / Rate limit reached. Try again later."
        }
        StatusCode::NOT_FOUND => {
            "Вакансия не найдена или недоступна. / Vacancy unavailable or not found."
        }
        _ => "Не удалось получить вакансии. / Could not load vacancies.",
    };
    format!("hh.ru HTTP {}. {detail}", status.as_u16())
}

#[derive(Deserialize)]
struct Name {
    name: String,
}

#[derive(Deserialize)]
struct Id {
    id: String,
}

#[derive(Deserialize)]
struct Salary {
    from: Option<i64>,
    to: Option<i64>,
    currency: Option<String>,
    gross: Option<bool>,
    mode: Option<Id>,
}

impl Salary {
    fn apply(&self, metadata: &mut Metadata) {
        let (Some(gross), Some(currency)) = (self.gross, self.currency.as_deref()) else {
            return;
        };
        let (Ok(from), Ok(to)) = (
            self.from.map(u32::try_from).transpose(),
            self.to.map(u32::try_from).transpose(),
        ) else {
            return;
        };
        if (from.is_none() && to.is_none()) || from.zip(to).is_some_and(|(from, to)| from > to) {
            return;
        }
        if currency.len() != 3 || !currency.bytes().all(|b| b.is_ascii_uppercase()) {
            return;
        }
        let period = match self.mode.as_ref().map(|mode| mode.id.as_str()) {
            Some("MONTH") => "month",
            Some("HOUR") => "hour",
            None => "",
            Some(_) => return,
        };
        metadata.salary_min = from;
        metadata.salary = to;
        metadata.currency = if currency == "RUR" { "RUB" } else { currency }.into();
        metadata.period = period.into();
        metadata.salary_net = !gross;
    }
}

#[derive(Deserialize, Default)]
struct Snippet {
    requirement: Option<String>,
    responsibility: Option<String>,
}

#[derive(Deserialize)]
struct Vacancy {
    id: String,
    name: String,
    employer: Option<Name>,
    area: Option<Name>,
    employment: Option<Id>,
    employment_form: Option<Id>,
    internship: Option<bool>,
    work_format: Option<Vec<Id>>,
    schedule: Option<Id>,
    salary_range: Option<Salary>,
    salary: Option<Salary>,
    closed_for_applicants: bool,
    archived: Option<bool>,
    description: Option<String>,
    snippet: Option<Snippet>,
    #[serde(default)]
    key_skills: Vec<Name>,
}

impl Vacancy {
    fn employment_type(&self) -> Option<&'static str> {
        let legacy = self.employment.as_ref().map(|value| value.id.as_str());
        if self.internship.unwrap_or(legacy == Some("probation")) {
            return Some("internship");
        }
        match (
            self.employment_form.as_ref().map(|value| value.id.as_str()),
            legacy,
        ) {
            (Some("FULL"), _) | (None, Some("full")) => Some("fullTime"),
            (Some("PART"), _) | (None, Some("part")) => Some("partTime"),
            _ => None,
        }
    }

    fn metadata(&self) -> Option<Metadata> {
        let format = match self.work_format.as_deref() {
            Some([format]) => match format.id.as_str() {
                "ON_SITE" => "office",
                "REMOTE" => "remote",
                "HYBRID" => "hybrid",
                _ => "",
            },
            None | Some([]) if self.schedule.as_ref().is_some_and(|s| s.id == "remote") => "remote",
            _ => "",
        };
        let mut metadata = Metadata {
            location: self
                .area
                .as_ref()
                .map_or("", |area| area.name.trim())
                .into(),
            work_format: format.into(),
            employment_type: self.employment_type().map(str::to_owned),
            ..Default::default()
        };
        if let Some(salary) = self.salary_range.as_ref().or(self.salary.as_ref()) {
            salary.apply(&mut metadata);
        }
        (!metadata.location.is_empty()
            || !metadata.work_format.is_empty()
            || metadata.employment_type.is_some()
            || metadata.salary_min.is_some()
            || metadata.salary.is_some())
        .then_some(metadata)
    }

    fn listing(self) -> Result<Option<Listing>, String> {
        if self.closed_for_applicants || self.archived == Some(true) {
            return Ok(None);
        }
        if !numeric_id(&self.id) || self.name.trim().is_empty() {
            return Err(FORMAT.into());
        }
        let metadata = self.metadata();
        let description = match self.description {
            Some(full) => plain(&full),
            None => {
                let snippet = self.snippet.unwrap_or_default();
                [snippet.requirement, snippet.responsibility]
                    .into_iter()
                    .flatten()
                    .map(|part| plain(&part))
                    .filter(|part| !part.is_empty())
                    .collect::<Vec<_>>()
                    .join("\n\n")
            }
        };
        Ok(Some(Listing {
            title: self.name,
            company: self.employer.map(|e| e.name).unwrap_or_default(),
            description,
            url: format!("https://hh.ru/vacancy/{}", self.id),
            skills: self.key_skills.into_iter().map(|s| s.name).collect(),
            metadata,
        }))
    }
}

fn listings(query: &Query, bytes: &[u8], limit: usize) -> Result<Vec<Listing>, String> {
    if let Some(id) = &query.vacancy {
        let row: Vacancy = serde_json::from_slice(bytes).map_err(|_| FORMAT)?;
        if row.id != *id {
            return Err(FORMAT.into());
        }
        return Ok(row.listing()?.into_iter().collect());
    }
    #[derive(Deserialize)]
    struct Page {
        items: Vec<Vacancy>,
    }
    let page: Page = serde_json::from_slice(bytes).map_err(|_| FORMAT)?;
    page.items
        .into_iter()
        .filter_map(|row| row.listing().transpose())
        .take(limit)
        .collect()
}

async fn fetch(
    app: &AppHandle,
    query: Query,
    contact: &str,
    token: &str,
    limit: u32,
) -> Result<Vec<Listing>, String> {
    let request = request(&query, contact, token)?;
    let permit = crate::source_requests::HH.acquire().await?;
    let response = request.send().await.map_err(|_| NETWORK)?;
    permit.check(&response, app)?;
    if !response.status().is_success() {
        return Err(response_error(response.status()));
    }
    listings(&query, &response_bytes(response).await?, limit as usize)
}

pub(crate) async fn scheduled_vacancies(
    app: &AppHandle,
    input: &str,
    contact: &str,
    token: &str,
    limit: u32,
) -> Result<Vec<Listing>, String> {
    fetch(app, scheduled_query(input, limit)?, contact, token, limit).await
}

#[tauri::command]
pub(crate) async fn headhunter_vacancies(
    app: AppHandle,
    input: String,
    token: String,
    contact: String,
    limit: u32,
) -> Result<Vec<Listing>, String> {
    fetch(&app, endpoint(&input, limit)?, &contact, &token, limit).await
}

#[cfg(test)]
mod tests;
