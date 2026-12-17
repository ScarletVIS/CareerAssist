//! Reads vacancy data embedded in the public hh.ru search and posting pages.
use crate::boards::{Listing, plain, response_bytes};
use crate::browser_engine::Provider;
use crate::site_alerts::{self, Action};
use crate::store::intake::Metadata;
use dom_query::Document;
use reqwest::{Client, RequestBuilder, StatusCode, Url, redirect, retry};
use serde::Deserialize;
use std::{collections::HashSet, time::Duration};
use tauri::AppHandle;

const SEARCH: &str = "https://hh.ru/search/vacancy";
const INPUT: &str = "Введите запрос или HTTPS-ссылку hh.ru на вакансию или поиск. / Enter search terms or an HTTPS hh.ru vacancy or search URL.";
const FILTER: &str = "В ссылке hh.ru есть неподдерживаемый фильтр. Введите запрос или измените ссылку. / Unsupported hh.ru search filter. Enter search terms or edit the URL.";
const FORMAT: &str =
    "Не удалось прочитать публичную страницу hh.ru. / Could not read the public hh.ru page.";
const NETWORK: &str = "Не удалось связаться с hh.ru. / Could not connect to hh.ru.";
const ACCESS: &str = "hh.ru ограничил доступ к публичной странице. Откройте её на hh.ru или повторите позже. / hh.ru restricted access to the public page. Open it on hh.ru or try again later.";
pub(crate) const CAPTCHA: &str = "hh.ru запросил CAPTCHA. Загрузка остановлена. Пройдите проверку на hh.ru вручную. / hh.ru requested a CAPTCHA. Loading stopped. Complete the check manually on hh.ru.";

struct Query {
    url: Url,
    vacancy: Option<u64>,
}

fn vacancy_url(id: u64) -> String {
    format!("https://hh.ru/vacancy/{id}")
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
    let mut url = Url::parse(SEARCH).expect("fixed HTTPS search URL");
    if input.contains("://") || input.starts_with("//") {
        let link = Url::parse(input).map_err(|_| INPUT)?;
        let host = link
            .domain()
            .filter(|host| *host == "hh.ru" || host.ends_with(".hh.ru"))
            .ok_or(INPUT)?;
        if link.scheme() != "https"
            || link.port().is_some()
            || !link.username().is_empty()
            || link.password().is_some()
            || input.contains('\\')
        {
            return Err(INPUT.into());
        }
        let path = link.path().trim_end_matches('/');
        if let Some(id) = path
            .strip_prefix("/vacancy/")
            .filter(|id| id.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|id| id.parse::<u64>().ok())
            .filter(|id| *id > 0)
        {
            return Ok(Query {
                url: Url::parse(&vacancy_url(id)).expect("fixed HTTPS vacancy URL"),
                vacancy: Some(id),
            });
        }
        if path != "/search/vacancy" {
            return Err(INPUT.into());
        }
        let host = if host == "www.hh.ru" { "hh.ru" } else { host };
        url.set_host(Some(host)).map_err(|_| INPUT)?;
        for (key, value) in link.query_pairs() {
            let name = match key.as_ref() {
                "text"
                | "area"
                | "metro"
                | "search_field"
                | "experience"
                | "employment"
                | "schedule"
                | "professional_role"
                | "industry"
                | "employer_id"
                | "currency_code"
                | "salary"
                | "only_with_salary"
                | "search_period"
                | "date_from"
                | "date_to"
                | "order_by"
                | "page"
                | "label"
                | "work_format"
                | "employment_form"
                | "working_hours"
                | "work_schedule_by_days"
                | "excluded_text"
                | "no_magic"
                | "district"
                | "education"
                | "part_time"
                | "salary_mode"
                | "salary_frequency"
                | "exclude_archived"
                | "exclude_closed"
                | "driver_license_types"
                | "accept_temporary"
                | "items_on_page" => key.as_ref(),
                "currency" => "currency_code",
                "period" => "search_period",
                "per_page" | "from" | "hhtmFrom" | "hhtmFromLabel" | "enable_snippets"
                | "ored_clusters" | "clusters" | "L_save_area" | "customDomain"
                | "search_session_id" => continue,
                k if k.starts_with("utm_") => continue,
                _ => return Err(FILTER.into()),
            };
            if !value.is_empty() {
                url.query_pairs_mut().append_pair(name, &value);
            }
        }
    } else {
        url.query_pairs_mut().append_pair("text", input);
    }
    // Changing page size also changes the starting position of a copied page.
    if !url.query_pairs().any(|(name, value)| {
        name == "items_on_page"
            || (name == "page" && value.parse::<u32>().is_ok_and(|page| page > 0))
    }) {
        url.query_pairs_mut()
            .append_pair("items_on_page", &limit.max(20).to_string());
    }
    url.query_pairs_mut().append_pair("enable_snippets", "true");
    Ok(Query { url, vacancy: None })
}

fn scheduled_query(input: &str, limit: u32) -> Result<Query, String> {
    let mut query = endpoint(input, limit)?;
    if query.vacancy.is_some() {
        return Err("Для расписания введите запрос или ссылку на выдачу hh.ru. / Enter search terms or an hh.ru search URL for a schedule.".into());
    }
    let filters: Vec<_> = query
        .url
        .query_pairs()
        .into_owned()
        .filter(|(name, _)| !matches!(name.as_str(), "page" | "order_by" | "items_on_page"))
        .collect();
    query
        .url
        .query_pairs_mut()
        .clear()
        .extend_pairs(filters)
        .append_pair("items_on_page", &limit.max(20).to_string())
        .append_pair("order_by", "publication_time");
    Ok(query)
}

pub(crate) fn validate_scheduled_search(input: &str, limit: u32) -> Result<(), String> {
    scheduled_query(input, limit).map(|_| ())
}

fn request(query: &Query) -> Result<RequestBuilder, String> {
    let client = Client::builder()
        .no_proxy()
        .redirect(redirect::Policy::none())
        .retry(retry::never())
        .user_agent(concat!("CareerAssist/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|_| NETWORK)?;
    Ok(client.get(query.url.clone()).header("Accept", "text/html"))
}

fn response_error(status: StatusCode) -> String {
    let detail = if status.is_redirection()
        || matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN)
    {
        ACCESS
    } else if status == StatusCode::NOT_FOUND {
        "Вакансия не найдена или недоступна. / Vacancy unavailable or not found."
    } else {
        "Не удалось получить вакансии. / Could not load vacancies."
    };
    format!("hh.ru HTTP {}. {detail}", status.as_u16())
}

#[derive(Deserialize)]
struct Name {
    name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Compensation {
    from: Option<u32>,
    to: Option<u32>,
    per_mode_from: Option<u32>,
    per_mode_to: Option<u32>,
    currency_code: Option<String>,
    gross: Option<bool>,
    mode: Option<String>,
}

impl Compensation {
    fn apply(&self, metadata: &mut Metadata) {
        let (Some(gross), Some(currency)) = (self.gross, self.currency_code.as_deref()) else {
            return;
        };
        let (from, to, period) = match self.mode.as_deref() {
            Some("MONTH") => (
                self.per_mode_from.or(self.from),
                self.per_mode_to.or(self.to),
                "month",
            ),
            Some("HOUR") => (self.per_mode_from, self.per_mode_to, "hour"),
            None => (self.from, self.to, ""),
            Some(_) => return,
        };
        if (from.is_none() && to.is_none()) || from.zip(to).is_some_and(|(from, to)| from > to) {
            return;
        }
        if currency.len() != 3 || !currency.bytes().all(|b| b.is_ascii_uppercase()) {
            return;
        }
        metadata.salary_min = from;
        metadata.salary = to;
        metadata.currency = if currency == "RUR" { "RUB" } else { currency }.into();
        metadata.period = period.into();
        metadata.salary_net = !gross;
    }
}

#[derive(Deserialize, Default)]
struct Snippet {
    req: Option<String>,
    resp: Option<String>,
}

#[derive(Deserialize)]
struct Employment {
    #[serde(rename = "@type")]
    kind: String,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum WorkFormat {
    Single(String),
    Group {
        #[serde(default, rename = "workFormatsElement")]
        formats: Vec<String>,
    },
}

#[derive(Deserialize)]
struct Status {
    #[serde(default)]
    archived: bool,
    #[serde(default)]
    disabled: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Vacancy {
    vacancy_id: u64,
    #[serde(default)]
    publication_time: serde_json::Value,
    #[serde(default)]
    publication_date: serde_json::Value,
    #[serde(default, alias = "published_at")]
    published_at: serde_json::Value,
    name: String,
    company: Option<Name>,
    area: Option<Name>,
    employment: Option<Employment>,
    employment_form: Option<String>,
    internship: Option<bool>,
    #[serde(default)]
    work_formats: Vec<WorkFormat>,
    #[serde(rename = "@workSchedule")]
    schedule: Option<String>,
    compensation: Option<Compensation>,
    #[serde(default)]
    closed_for_applicants: bool,
    status: Option<Status>,
    #[serde(alias = "response_url", alias = "respondUrl")]
    response_url: Option<String>,
    description: Option<String>,
    snippet: Option<Snippet>,
    #[serde(default)]
    key_skills: Vec<String>,
}

impl Vacancy {
    fn metadata(&self) -> Option<Metadata> {
        let legacy = self.employment.as_ref().map(|value| value.kind.as_str());
        let employment_type = if self.internship.unwrap_or(legacy == Some("PROBATION")) {
            Some("internship")
        } else {
            match self.employment_form.as_deref().or(legacy) {
                Some("FULL") => Some("fullTime"),
                Some("PART") => Some("partTime"),
                _ => None,
            }
        };
        let mut formats = self.work_formats.iter().flat_map(|format| match format {
            WorkFormat::Single(value) => std::slice::from_ref(value),
            WorkFormat::Group { formats } => formats.as_slice(),
        });
        let work_format = match (formats.next().map(String::as_str), formats.next()) {
            (Some("ON_SITE"), None) => "office",
            (Some("REMOTE"), None) => "remote",
            (Some("HYBRID"), None) => "hybrid",
            (None, _) if self.schedule.as_deref() == Some("remote") => "remote",
            _ => "",
        };
        let mut metadata = Metadata {
            location: self
                .area
                .as_ref()
                .map_or("", |area| area.name.trim())
                .into(),
            work_format: work_format.into(),
            employment_type: employment_type.map(str::to_owned),
            ..Default::default()
        };
        if let Some(compensation) = &self.compensation {
            compensation.apply(&mut metadata);
        }
        (!metadata.location.is_empty()
            || !metadata.work_format.is_empty()
            || metadata.employment_type.is_some()
            || metadata.salary_min.is_some()
            || metadata.salary.is_some())
        .then_some(metadata)
    }

    fn listing(self) -> Option<Listing> {
        if self.closed_for_applicants
            || self
                .status
                .as_ref()
                .is_some_and(|status| status.archived || status.disabled)
            || self.vacancy_id == 0
            || self.name.trim().is_empty()
        {
            return None;
        }
        let metadata = self.metadata();
        let published_at = [
            &self.publication_time,
            &self.publication_date,
            &self.published_at,
        ]
        .into_iter()
        .find_map(|value| {
            crate::boards::publication_day(value)
                .or_else(|| crate::boards::publication_day(&value["@date"]))
                .or_else(|| crate::boards::publication_day(&value["@timestamp"]))
        });
        let raw_description = self
            .description
            .as_deref()
            .map(std::borrow::Cow::Borrowed)
            .unwrap_or_else(|| {
                let snippet = self.snippet.as_ref();
                std::borrow::Cow::Owned(format!(
                    "{}\n{}",
                    snippet.and_then(|s| s.req.as_deref()).unwrap_or_default(),
                    snippet.and_then(|s| s.resp.as_deref()).unwrap_or_default()
                ))
            });
        let application_url = crate::external_apply::destination::from_posting(
            self.response_url.as_deref(),
            &raw_description,
            &self.name,
        );
        let description = match self.description {
            Some(full) => plain(&full),
            None => {
                let snippet = self.snippet.unwrap_or_default();
                [snippet.req, snippet.resp]
                    .into_iter()
                    .flatten()
                    .map(|part| plain(&part))
                    .filter(|part| !part.is_empty())
                    .collect::<Vec<_>>()
                    .join("\n\n")
            }
        };
        Some(Listing {
            title: self.name,
            company: self.company.map(|company| company.name).unwrap_or_default(),
            description,
            url: vacancy_url(self.vacancy_id),
            skills: self.key_skills,
            application_url,
            published_at,
            metadata,
        })
    }
}

fn listings(query: &Query, bytes: &[u8], limit: usize) -> Result<Vec<Listing>, String> {
    let html = std::str::from_utf8(bytes).map_err(|_| FORMAT)?;
    let doc = Document::from(html);
    if site_alerts::has_captcha(&doc) {
        return Err(CAPTCHA.into());
    }
    // HTML template content is in a separate fragment. Decode its HTML entities once
    // before parsing the embedded JSON, keeping descriptions encoded for plain().
    let template = doc.select("template#HH-Lux-InitialState").html();
    let (_, body) = template.split_once('>').ok_or(FORMAT)?;
    let json = Document::fragment(body.strip_suffix("</template>").ok_or(FORMAT)?).text();
    if let Some(id) = query.vacancy {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Detail {
            vacancy_view: View,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct View {
            vacancy_full: Full,
        }
        #[derive(Deserialize)]
        struct Full {
            vacancy: Vacancy,
        }
        let detail: Detail = serde_json::from_str(&json).map_err(|_| FORMAT)?;
        let row = detail.vacancy_view.vacancy_full.vacancy;
        if row.vacancy_id != id || row.description.is_none() {
            return Err(FORMAT.into());
        }
        return Ok(row.listing().into_iter().collect());
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Search {
        vacancy_search_result: Results,
    }
    #[derive(Deserialize)]
    struct Results {
        vacancies: Vec<Vacancy>,
    }
    let search: Search = serde_json::from_str(&json).map_err(|_| FORMAT)?;
    let mut seen = HashSet::new();
    Ok(search
        .vacancy_search_result
        .vacancies
        .into_iter()
        .filter_map(Vacancy::listing)
        .filter(|row| seen.insert(row.url.clone()))
        .take(limit)
        .collect())
}

fn blocked_message(bytes: &[u8], fallback: String) -> String {
    if let Ok(html) = std::str::from_utf8(bytes)
        && site_alerts::has_captcha(&Document::from(html))
    {
        return CAPTCHA.into();
    }
    fallback
}

async fn fetch(app: &AppHandle, query: Query, limit: u32) -> Result<Vec<Listing>, String> {
    let request = request(&query)?;
    let permit = crate::source_requests::HH.acquire().await?;
    let response = request.send().await.map_err(|_| NETWORK)?;
    // Persist Retry-After even when the body also requires manual verification.
    let check = permit.check(&response, app);
    let status = response.status();
    if matches!(
        status,
        StatusCode::FORBIDDEN | StatusCode::TOO_MANY_REQUESTS
    ) {
        let fallback = check.err().unwrap_or_else(|| response_error(status));
        let bytes = response_bytes(response).await.unwrap_or_default();
        return Err(blocked_message(&bytes, fallback));
    }
    check?;
    if !status.is_success() {
        if status.is_redirection()
            && let Some(target) = response
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|value| value.to_str().ok())
                .and_then(|location| query.url.join(location).ok())
            && target
                .domain()
                .is_some_and(|host| host == "hh.ru" || host.ends_with(".hh.ru"))
            && target.path().split('/').any(|part| part == "captcha")
        {
            return Err(CAPTCHA.into());
        }
        return Err(response_error(status));
    }
    listings(&query, &response_bytes(response).await?, limit as usize)
}

pub(crate) async fn scheduled_vacancies(
    app: &AppHandle,
    input: &str,
    limit: u32,
) -> Result<Vec<Listing>, String> {
    fetch(app, scheduled_query(input, limit)?, limit).await
}

#[tauri::command]
pub(crate) async fn headhunter_vacancies(
    app: AppHandle,
    input: String,
    limit: u32,
) -> Result<Vec<Listing>, String> {
    let result = fetch(&app, endpoint(&input, limit)?, limit).await;
    if result.as_ref().is_err_and(|message| message == CAPTCHA) {
        site_alerts::captcha(&app, Provider::Hh, Action::Import);
    }
    result
}

#[cfg(test)]
mod tests;
