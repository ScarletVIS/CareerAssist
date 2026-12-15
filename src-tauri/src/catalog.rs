//! Desktop projection of jobAssist API v2. All requests are bound to the selected site.
use careerassist::model::Analysis;
use reqwest::{Client, RequestBuilder, Response, StatusCode, Url, redirect};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{net::IpAddr, time::Duration};

const INVALID_SITE: &str = "Введите HTTPS-адрес сайта. Для локального сайта разрешён HTTP. / Enter an HTTPS site address, or HTTP on loopback.";
const INVALID_DATA: &str =
    "Ответ jobAssist имеет неожиданный формат. / Unexpected jobAssist response.";
const CONNECTION: &str = "Не удалось связаться с jobAssist. / Could not reach jobAssist.";
const AUTH: &str = "Войдите в jobAssist повторно. / Sign in to jobAssist again.";
const MAX_BYTES: usize = 4 * 1024 * 1024;
const MAX_ID: i64 = (1_i64 << 53) - 1;

pub(crate) fn normalized_site(site: &str) -> Result<String, String> {
    let input = site.trim();
    if input.len() > 2048 || input.chars().any(|ch| ch.is_control() || ch == '\\') {
        return Err(INVALID_SITE.into());
    }
    let url = Url::parse(input).map_err(|_| INVALID_SITE)?;
    let host = url.host_str().ok_or(INVALID_SITE)?;
    let loopback = host == "localhost"
        || host
            .trim_matches(['[', ']'])
            .parse::<IpAddr>()
            .is_ok_and(|ip| ip.is_loopback());
    if !(url.scheme() == "https" || url.scheme() == "http" && loopback)
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || !matches!(url.path(), "/" | "/api/v2" | "/api/v2/")
    {
        return Err(INVALID_SITE.into());
    }
    Ok(url.origin().ascii_serialization())
}

fn client() -> Result<Client, String> {
    Client::builder()
        .redirect(redirect::Policy::none())
        .no_proxy()
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(25))
        .build()
        .map_err(|_| CONNECTION.into())
}

fn token_header(request: RequestBuilder, token: &str) -> Result<RequestBuilder, String> {
    if !valid_token(token) {
        return Err(AUTH.into());
    }
    Ok(request.bearer_auth(token))
}

fn valid_token(token: &str) -> bool {
    !token.is_empty() && token.len() <= 4096 && token.bytes().all(|ch| ch.is_ascii_graphic())
}

fn endpoint(site: &str, route: &str) -> Result<String, String> {
    Ok(format!("{}/api/v2/{route}", normalized_site(site)?))
}

pub(crate) fn vacancy_post(site: &str, token: &str) -> Result<RequestBuilder, String> {
    let url = endpoint(site, "vacancies")?;
    token_header(
        client()?.post(url).header("Accept", "application/json"),
        token,
    )
}

pub(crate) async fn response_bytes(mut response: Response) -> Result<Vec<u8>, String> {
    let large = "Слишком большой ответ jobAssist. / The jobAssist response is too large.";
    if response
        .content_length()
        .is_some_and(|n| n > MAX_BYTES as u64)
    {
        return Err(large.into());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| CONNECTION)? {
        if chunk.len() > MAX_BYTES - bytes.len() {
            return Err(large.into());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

async fn send(request: RequestBuilder) -> Result<Vec<u8>, String> {
    let response = request
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|_| CONNECTION)?;
    let status = response.status();
    if !status.is_success() {
        return Err(match status {
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => AUTH.to_owned(),
            StatusCode::NOT_FOUND => "Ресурс jobAssist не найден. / The jobAssist resource was not found.".into(),
            StatusCode::TOO_MANY_REQUESTS => "Слишком много запросов. Попробуйте позже. / Too many requests. Try again later.".into(),
            StatusCode::UNPROCESSABLE_ENTITY => "Проверьте адрес почты, код входа и параметры запроса. / Check the email, sign-in code and request details.".into(),
            _ => format!("Ошибка jobAssist / jobAssist error (HTTP {}).",status.as_u16()),
        });
    }
    response_bytes(response).await
}

pub(crate) async fn request_code(site: &str, email: &str) -> Result<(), String> {
    let url = endpoint(site, "auth/code/request")?;
    let email = checked_email(email)?;
    let bytes = send(
        client()?
            .post(url)
            .json(&json!({"channel":"email", "destination":email})),
    )
    .await?;
    let reply: Value = serde_json::from_slice(&bytes).map_err(|_| INVALID_DATA)?;
    let resource = reply.get("data").unwrap_or(&reply);
    if resource["status"].as_bool() == Some(true) {
        Ok(())
    } else {
        Err(INVALID_DATA.into())
    }
}

fn checked_email(email: &str) -> Result<&str, String> {
    let email = email.trim();
    if email.len() > 254
        || email.chars().any(char::is_whitespace)
        || !email.contains('@')
        || email.chars().any(char::is_control)
    {
        return Err("Введите адрес электронной почты. / Enter an email address.".into());
    }
    Ok(email)
}

pub(crate) async fn verify_code(site: &str, email: &str, code: &str) -> Result<String, String> {
    let url = endpoint(site, "auth/code/verify")?;
    let email = checked_email(email)?;
    let code = code.trim();
    if code.is_empty() || code.len() > 16 || code.chars().any(char::is_control) {
        return Err("Введите код из письма. / Enter the code from your email.".into());
    }
    let bytes = send(
        client()?
            .post(url)
            .json(&json!({"channel":"email","destination":email,"code":code})),
    )
    .await?;
    access_token(&bytes)
}

pub(crate) async fn logout(site: &str, token: &str) -> Result<(), String> {
    let request = token_header(client()?.post(endpoint(site, "auth/logout")?), token)?;
    match send(request).await {
        Ok(_) => Ok(()),
        Err(reason) if reason == AUTH => Ok(()),
        Err(reason) => Err(reason),
    }
}

fn access_token(bytes: &[u8]) -> Result<String, String> {
    let reply: Value = serde_json::from_slice(bytes).map_err(|_| INVALID_DATA)?;
    match reply["result"].as_str() {
        Some("authenticated") => reply["accessToken"]
            .as_str()
            .filter(|token| valid_token(token))
            .map(String::from)
            .ok_or_else(|| INVALID_DATA.into()),
        Some("registration_required") => Err("Завершите регистрацию на сайте jobAssist и запросите новый код. / Complete registration on jobAssist and request a new code.".into()),
        Some("deletion_scheduled") => Err("Проверьте статус аккаунта на сайте jobAssist. / Review your account status on jobAssist.".into()),
        _ => Err(INVALID_DATA.into()),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CatalogPage {
    pub items: Vec<CatalogEntry>,
    pub page: u32,
    pub last_page: u32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CatalogEntry {
    pub published_at: Option<String>,
    pub local_id: Option<i64>,
    pub linked: bool,
    pub id: i64,
    pub title: String,
    pub company: String,
    pub description: String,
    pub url: Option<String>,
    pub skills: Vec<String>,
}

#[derive(Deserialize)]
struct VacancyResource {
    #[serde(rename = "publishedAt")]
    published_at: Option<String>,
    id: i64,
    title: String,
    company: Option<String>,
    description: String,
    url: Option<String>,
    analysis: Option<Analysis>,
}

impl VacancyResource {
    fn into_entry(self) -> Result<CatalogEntry, String> {
        if !(1..=MAX_ID).contains(&self.id) || self.title.trim().is_empty() {
            return Err(INVALID_DATA.into());
        }
        let mut skills = Vec::new();
        if let Some(analysis) = self.analysis.filter(|a| a.status == "done") {
            for req in analysis.skills {
                if req.required
                    && req.any_of.is_none()
                    && let Some(name) = req.name.filter(|s| !s.trim().is_empty())
                {
                    skills.push(name);
                }
            }
        }
        Ok(CatalogEntry {
            published_at: self
                .published_at
                .as_deref()
                .and_then(crate::store::publications::date),
            local_id: None,
            linked: false,
            id: self.id,
            title: self.title,
            company: self.company.unwrap_or_default(),
            description: self.description,
            url: self.url,
            skills,
        })
    }
}

fn public_entry(row: Value) -> Result<Option<CatalogEntry>, String> {
    // Scope=all can contain private cards. Authorize the projection before reading their content.
    match (row["isPrivate"].as_bool(), row["isHidden"].as_bool()) {
        (Some(false), Some(false)) => {
            let resource: VacancyResource =
                serde_json::from_value(row).map_err(|_| INVALID_DATA)?;
            resource.into_entry().map(Some)
        }
        (Some(true), _) | (_, Some(true)) => Ok(None),
        _ => Err(INVALID_DATA.into()),
    }
}

#[derive(Deserialize)]
struct ServerPage {
    data: Vec<Value>,
    pagination: Pagination,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Pagination {
    current_page: u32,
    last_page: u32,
}

fn read_page(bytes: &[u8], requested: u32) -> Result<CatalogPage, String> {
    let page: ServerPage = serde_json::from_slice(bytes).map_err(|_| INVALID_DATA)?;
    if page.pagination.current_page != requested || page.pagination.last_page == 0 {
        return Err(INVALID_DATA.into());
    }
    let items = page
        .data
        .into_iter()
        .filter_map(|row| public_entry(row).transpose())
        .collect::<Result<_, _>>()?;
    Ok(CatalogPage {
        items,
        page: requested,
        last_page: page.pagination.last_page,
    })
}

pub(crate) async fn list(site: &str, token: &str, page: u32) -> Result<CatalogPage, String> {
    if page == 0 {
        return Err(INVALID_DATA.into());
    }
    let url = endpoint(site, "vacancies")?;
    let request = token_header(
        client()?.get(format!("{url}?page={page}&perPage=20")),
        token,
    )?;
    read_page(&send(request).await?, page)
}

pub(crate) async fn detail(site: &str, token: &str, id: i64) -> Result<CatalogEntry, String> {
    if !(1..=MAX_ID).contains(&id) {
        return Err(INVALID_DATA.into());
    }
    let url = endpoint(site, &format!("vacancies/{id}"))?;
    let bytes = send(token_header(client()?.get(url), token)?).await?;
    let entry = read_detail(&bytes)?;
    if entry.id != id {
        return Err(INVALID_DATA.into());
    }
    Ok(entry)
}

fn detail_resource(bytes: &[u8]) -> Result<Value, String> {
    let mut root: Value = serde_json::from_slice(bytes).map_err(|_| INVALID_DATA)?;
    Ok(root.get_mut("data").map(Value::take).unwrap_or(root))
}

// A newly published record may be hidden from its author if they have a private
// copy. Only accept this as a receipt for their own POST, never for listing/import.
pub(crate) fn publication_receipt(bytes: &[u8]) -> Result<CatalogEntry, String> {
    let row = detail_resource(bytes)?;
    if row["isPrivate"] != false
        || !(row["isHidden"] == false || (row["isHidden"] == true && row["isMine"] == true))
    {
        return Err(INVALID_DATA.into());
    }
    serde_json::from_value::<VacancyResource>(row)
        .map_err(|_| INVALID_DATA)?
        .into_entry()
}

fn read_detail(bytes: &[u8]) -> Result<CatalogEntry, String> {
    public_entry(detail_resource(bytes)?)?
        .ok_or_else(|| "Общая вакансия недоступна. / This shared vacancy is unavailable.".into())
}

#[cfg(test)]
mod tests;
