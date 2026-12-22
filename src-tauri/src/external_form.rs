//! Submit a single, ordinary HTML application form on the vacancy's HTTPS origin.
mod parse;

use crate::boards::network;
use reqwest::{Client, Response, Url, cookie::Jar, header, multipart};
use std::sync::Arc;

const UNAVAILABLE: &str =
    "Не удалось открыть форму работодателя. / Could not open the employer's form.";
const UNSUPPORTED: &str =
    "Нет однозначной поддерживаемой формы отклика. / No unambiguous supported application form.";
const REQUIRED: &str = "Форма требует дополнительных данных или действий. / The form requires additional information or actions.";
const UNCERTAIN: &str = "Сайт не подтвердил получение отклика. Проверьте у работодателя. / Receipt unconfirmed. Check with the employer.";

pub(crate) struct Applicant {
    pub name: String,
    pub email: String,
    pub resume: String,
    pub letter: String,
}

#[derive(Debug)]
pub(crate) enum InspectError {
    Skip(String),
    Retry(String),
}
impl InspectError {
    fn network(message: String) -> Self {
        if message == network::CONNECT || message == UNAVAILABLE {
            Self::Retry(message)
        } else {
            Self::Skip(message)
        }
    }
    fn status(status: reqwest::StatusCode) -> Self {
        let message = format!("HTTP {}. {UNAVAILABLE}", status.as_u16());
        if status.is_server_error() || matches!(status.as_u16(), 408 | 429) {
            Self::Retry(message)
        } else {
            Self::Skip(message)
        }
    }
}

pub(crate) enum Outcome {
    Sent,
    Skipped(String),
    Uncertain(String),
}

pub(crate) struct Form {
    posting: Url,
    page: Url,
    jar: Arc<Jar>,
    spec: parse::Spec,
}

fn same_origin(from: &Url, reference: &str) -> Result<Url, String> {
    let mut url = from.join(reference).map_err(|_| UNSUPPORTED)?;
    url.set_fragment(None);
    network::public_url(url.as_str())?;
    if url.origin() != from.origin() {
        return Err(UNSUPPORTED.into());
    }
    Ok(url)
}

async fn client(url: &Url, jar: &Arc<Jar>) -> Result<Client, String> {
    network::public_client(url)
        .await?
        .cookie_provider(Arc::clone(jar))
        .retry(reqwest::retry::never())
        .build()
        .map_err(|_| UNAVAILABLE.into())
}

async fn html(response: Response) -> Result<String, String> {
    let content_type = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .trim();
    if !content_type.eq_ignore_ascii_case("text/html") {
        return Err(UNSUPPORTED.into());
    }
    String::from_utf8(network::response_bytes(response).await?).map_err(|_| UNSUPPORTED.into())
}

async fn get_page(mut url: Url, jar: &Arc<Jar>) -> Result<(Url, String), InspectError> {
    for _ in 0..4 {
        let response = client(&url, jar)
            .await
            .map_err(InspectError::network)?
            .get(url.clone())
            .send()
            .await
            .map_err(|_| InspectError::Retry(UNAVAILABLE.into()))?;
        if response.status().is_redirection() {
            let next = response
                .headers()
                .get(header::LOCATION)
                .and_then(|v| v.to_str().ok())
                .ok_or_else(|| InspectError::Skip(UNSUPPORTED.into()))?;
            url = same_origin(&url, next).map_err(InspectError::Skip)?;
        } else if response.status().is_success() {
            return Ok((url, html(response).await.map_err(InspectError::network)?));
        } else {
            return Err(InspectError::status(response.status()));
        }
    }
    Err(InspectError::Skip(UNAVAILABLE.into()))
}

pub(crate) async fn inspect(url: &str) -> Result<Form, InspectError> {
    let mut url = network::public_url(url).map_err(InspectError::Skip)?;
    url.set_fragment(None);
    let jar = Arc::new(Jar::default());
    let (mut page, body) = get_page(url, &jar).await?;
    let posting = page.clone();
    let spec = match parse::page(&page, &body).map_err(InspectError::Skip)? {
        parse::Page::Form(spec) => spec,
        parse::Page::Link(link) => {
            let (final_page, body) = get_page(link, &jar).await?;
            page = final_page;
            let parse::Page::Form(spec) = parse::page(&page, &body).map_err(InspectError::Skip)?
            else {
                return Err(InspectError::Skip(UNSUPPORTED.into()));
            };
            spec
        }
    };
    Ok(Form {
        posting,
        page,
        jar,
        spec,
    })
}

impl Form {
    pub(crate) fn posting_url(&self) -> &str {
        self.posting.as_str()
    }

    pub(crate) fn page_url(&self) -> &str {
        self.page.as_str()
    }

    pub(crate) fn letter_bounds(&self) -> Option<(usize, usize)> {
        self.spec
            .letter_limit
            .map(|max| (self.spec.letter_minimum, max))
    }

    pub(crate) fn reviewed_applicant(
        &self,
        mut original: Applicant,
        form_key: &str,
        edited_letter: Option<&str>,
    ) -> Result<Applicant, String> {
        // The saved key binds the original payload to the inspected form.
        if self.review_key(&original)? != form_key {
            return Err(
                "Форма изменилась. Отклик не отправлен. / The form changed. Application not sent."
                    .into(),
            );
        }
        if let Some(letter) = edited_letter {
            let (minimum, maximum) = self.letter_bounds().ok_or(REQUIRED)?;
            crate::apply_review::validate_message(letter, minimum, maximum)
                .map_err(|error| error.to_string())?;
            original.letter = letter.to_owned();
            self.spec.values(&original)?;
        }
        Ok(original)
    }

    // Bind approval to the same form, including hidden job identifiers. Session
    // tokens come from the fresh page and are never retained in the preview.
    pub(crate) fn review_key(&self, applicant: &Applicant) -> Result<String, String> {
        let fields = self
            .spec
            .values(applicant)?
            .into_iter()
            .map(|(name, value, file)| {
                let value = match name.to_ascii_lowercase().as_str() {
                    "csrf"
                    | "_csrf"
                    | "csrf_token"
                    | "csrftoken"
                    | "csrfmiddlewaretoken"
                    | "authenticity_token"
                    | "__requestverificationtoken" => "",
                    _ => value,
                };
                let kind = match file {
                    None => "field",
                    Some(parse::FileType::Text) => "text",
                    Some(parse::FileType::Docx) => "docx",
                };
                (name, value, kind)
            })
            .collect::<Vec<_>>();
        crate::apply_review::fingerprint(&(
            self.posting.as_str(),
            self.page.as_str(),
            self.spec.action.as_str(),
            self.spec.multipart,
            self.spec.letter_limit,
            self.spec.letter_minimum,
            fields,
        ))
        .map_err(|_| UNSUPPORTED.to_owned())
    }

    pub(crate) fn letter_target(
        &self,
        applicant: &Applicant,
    ) -> Result<Option<crate::apply_letter::Target>, String> {
        if applicant.resume.trim().is_empty() {
            return Err(REQUIRED.into());
        }
        self.spec.checked_values(applicant, true)?;
        Ok(self
            .spec
            .letter_limit
            .map(|maximum| crate::apply_letter::Target::Website {
                minimum: self.spec.letter_minimum,
                maximum,
            }))
    }

    pub(crate) async fn submit(self, applicant: &Applicant) -> Outcome {
        let client = match client(&self.spec.action, &self.jar).await {
            Ok(client) => client,
            Err(message) => return Outcome::Skipped(message),
        };
        self.post(client, applicant).await
    }

    async fn post(self, client: Client, applicant: &Applicant) -> Outcome {
        let fields = match self.spec.values(applicant) {
            Ok(values) => values,
            Err(message) => return Outcome::Skipped(message),
        };
        let req = client
            .post(self.spec.action.clone())
            .header(header::REFERER, self.page.as_str())
            .header(header::ORIGIN, self.page.origin().ascii_serialization());
        let req = if self.spec.multipart {
            let mut form = multipart::Form::new();
            for (name, value, file) in fields {
                form = if let Some(kind) = file {
                    let part = match kind {
                        parse::FileType::Docx => {
                            let bytes = match crate::external_apply::resume_docx(value) {
                                Ok(bytes) => bytes, Err(message) => return Outcome::Skipped(message),
                            };
                            multipart::Part::bytes(bytes).file_name("resume.docx")
                                .mime_str("application/vnd.openxmlformats-officedocument.wordprocessingml.document")
                        }
                        parse::FileType::Text => multipart::Part::text(value.to_owned())
                        .file_name("resume.txt")
                        .mime_str("text/plain"),
                    }.expect("static MIME type");
                    form.part(name.to_owned(), part)
                } else {
                    form.text(name.to_owned(), value.to_owned())
                };
            }
            req.multipart(form)
        } else {
            req.form(&fields.iter().map(|(k, v, _)| (*k, *v)).collect::<Vec<_>>())
        };
        // The employer may have accepted a POST even if the connection or response failed.
        let Ok(response) = req.send().await else {
            return Outcome::Uncertain(UNCERTAIN.into());
        };
        let status = response.status();
        let receipt = if status.is_success() {
            html(response).await.ok()
        } else if matches!(status.as_u16(), 302 | 303) {
            let location = response
                .headers()
                .get(header::LOCATION)
                .and_then(|v| v.to_str().ok());
            match location.and_then(|next| same_origin(&self.spec.action, next).ok()) {
                Some(url) => get_page(url, &self.jar).await.ok().map(|(_, body)| body),
                None => None,
            }
        } else {
            return Outcome::Uncertain(format!("HTTP {}. {UNCERTAIN}", status.as_u16()));
        };
        if receipt.is_some_and(|body| parse::confirmed(&body)) {
            Outcome::Sent
        } else {
            Outcome::Uncertain(UNCERTAIN.into())
        }
    }
}

#[cfg(test)]
mod tests;
