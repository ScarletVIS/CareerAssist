//! Select a single application destination from the original provider text.
//! No AI output, downloaded Telegram details or unrelated company contacts.
use crate::{
    catalog_identity,
    external_apply::destination,
    store::{external_apply::valid_email, intake::Draft, vacancy_searches::Provider},
    telegram::{self, details},
    telegram_apply::recipient,
};
use reqwest::Url;

const NO_TARGET: &str = "Нет явного адреса для резюме или ссылки на вакансию. / No explicit résumé address or job link.";
const AMBIGUOUS: &str = "Неоднозначный адрес отклика. Проверьте объявление. / Ambiguous destination. Check the posting.";
const BAD_SOURCE: &str =
    "Ссылка не соответствует источнику вакансии. / Job URL does not match the source.";

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Target {
    Email(String),
    Form(String),
    Manual(String),
}

fn invitation(text: &str) -> bool {
    if text.len() > 240 {
        return false;
    }
    let label = text
        .trim_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase();
    if matches!(
        label.as_str(),
        "резюме на почту" | "резюме на email" | "резюме на e-mail" | "cv на почту" | "cv на email"
    ) {
        return true;
    }
    let label = label.strip_prefix("to apply, ").unwrap_or(&label);
    let label = [
        " на почту",
        " на email",
        " на e-mail",
        " на адрес",
        " по почте",
        " по адресу",
    ]
    .into_iter()
    .find_map(|suffix| label.strip_suffix(suffix))
    .unwrap_or(label);
    (!label.contains("телеграм") && !label.contains("telegram") && recipient::invitation(label))
        || matches!(
            label,
            "для отклика пришлите резюме"
                | "пришлите резюме"
                | "отправляйте cv"
                | "резюме направляйте"
                | "резюме для отклика"
                | "отклик на вакансию"
                | "откликнуться на сайте"
                | "откликнуться на сайте работодателя"
                | "ссылка для отклика"
                | "форма для отклика"
                | "apply now"
                | "apply at"
                | "apply online"
                | "apply for this job"
                | "to apply"
                | "to apply email"
                | "email your resume to"
                | "email your cv to"
                | "email your résumé to"
                | "submit your resume to"
                | "send applications to"
        )
}

fn email(text: &str) -> Result<Option<String>, String> {
    let mut next = false;
    let mut selected = None;
    for line in text.lines().map(str::trim).filter(|s| !s.is_empty()) {
        if let Some((before, _)) = line.split_once('@') {
            let local = before
                .rsplit(|c: char| c.is_whitespace() || c == ':')
                .next()
                .unwrap_or_default();
            let start = before.len() - local.len();
            let (label, address) = line.split_at(start);
            let address = address.trim_end_matches(['.', '!']);
            if (invitation(label) || (label.is_empty() && next)) && !address.starts_with('@') {
                if !valid_email(address)
                    || address.len() > 254
                    || local.len() > 64
                    || address.starts_with('.')
                    || address.contains("..")
                    || address.contains(".@")
                    || address.contains('%')
                    || text.matches('@').count() != 1
                {
                    return Err(AMBIGUOUS.into());
                }
                selected = Some(address.to_owned());
            }
        }
        next = invitation(line);
    }
    Ok(selected)
}

// A channel credit or an address for questions must not veto a valid form.
fn invites_telegram_application(text: &str) -> bool {
    let invites = |label: &str| recipient::invitation(label) || invitation(label);
    let mut next = false;
    for line in text.lines().map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(offset) = ["@", "https://t.me/", "t.me/"]
            .into_iter()
            .filter_map(|prefix| line.find(prefix))
            .min()
        {
            let (label, address) = line.split_at(offset);
            let handle = address
                .split_whitespace()
                .next()
                .unwrap_or_default()
                .trim_end_matches(['.', ',', '!', ';', ')']);
            if (invites(label) || (next && label.is_empty()))
                && telegram::channel_name(handle).is_ok()
            {
                return true;
            }
        }
        next = invites(line);
    }
    false
}

fn manual_only(url: &Url) -> bool {
    let host = url.domain().unwrap_or_default();
    url.fragment().is_some()
        || destination::employer_url(url.as_str()).is_none()
        || [
            "geekjob.ru",
            "getmatch.ru",
            "talanto.work",
            "habr.com",
            "linkedin.com",
            "lnkd.in",
            "himalayas.app",
            "superjob.ru",
            "lever.co",
            "greenhouse.io",
            "ashbyhq.com",
            "google.com",
            "forms.yandex.ru",
            "typeform.com",
            "tally.so",
        ]
        .iter()
        .any(|site| {
            host == *site
                || host
                    .strip_suffix(site)
                    .is_some_and(|prefix| prefix.ends_with('.'))
        })
}

// Return whether there was an explicit, visible invitation to apply. An
// unlabeled URL is useful for manual review, never a mandate to submit a CV.
fn link(text: &str, direct: Option<&str>) -> Result<Option<(Url, bool)>, String> {
    let mut selected = match direct {
        Some(raw) => Some((
            details::application_link(raw, "Apply").ok_or(AMBIGUOUS)?,
            true,
        )),
        None => None,
    };
    let mut next = false;
    let mut count = 0;
    let mut hidden = false;
    for line in text.lines().map(str::trim).filter(|s| !s.is_empty()) {
        for (offset, _) in line.match_indices("https://") {
            count += 1;
            if count > 32 {
                return Err(AMBIGUOUS.into());
            }
            let label = &line[..offset];
            if label.ends_with(|c: char| {
                c.is_alphanumeric() || matches!(c, '/' | '=' | '?' | '&' | '%')
            }) {
                continue;
            }
            let raw = line[offset..]
                .split(|c: char| {
                    c.is_whitespace() || matches!(c, '<' | '>' | '"' | '«' | '»' | '⟩' | '\'')
                })
                .next()
                .unwrap_or_default()
                .trim_end_matches(['.', ',', '!', ';', ':', ')', ']', '}']);
            let explicit = invitation(label) || (next && label.is_empty());
            let Some(url) = details::application_link(raw, if explicit { "Apply" } else { label })
            else {
                if explicit {
                    return Err(AMBIGUOUS.into());
                }
                continue;
            };
            hidden |= label.ends_with('⟨');
            match &mut selected {
                Some((prior, apply))
                    if catalog_identity::url_key(prior.as_str())
                        == catalog_identity::url_key(url.as_str()) =>
                {
                    *apply |= explicit;
                }
                Some(_) => return Err(AMBIGUOUS.into()),
                None => selected = Some((url, explicit)),
            }
        }
        next = invitation(line);
    }
    Ok(selected.map(|(url, explicit)| (url, explicit && !hidden)))
}

fn hidden_by_style(mut style: &str) -> bool {
    let mut css = String::new();
    while let Some((before, comment)) = style.split_once("/*") {
        css.push_str(before);
        let Some((_, rest)) = comment.split_once("*/") else {
            return true;
        };
        style = rest;
    }
    css.push_str(style);
    css.split(';')
        .filter_map(|item| item.split_once(':'))
        .any(|(property, value)| {
            let property = property.trim();
            let value = value.split('!').next().unwrap_or_default().trim();
            (property.eq_ignore_ascii_case("display") && value.eq_ignore_ascii_case("none"))
                || (property.eq_ignore_ascii_case("visibility")
                    && value.eq_ignore_ascii_case("hidden"))
        })
}

pub(crate) fn board_description(html: &str) -> (String, Option<String>) {
    let doc = dom_query::Document::fragment(html);
    doc.select("script, style, template, noscript, iframe, [hidden], [aria-hidden=true i]")
        .remove();
    for node in doc.select("[style]").iter() {
        if hidden_by_style(&node.attr_or("style", "")) {
            node.remove();
        }
    }
    details::annotate_anchors(&doc.select("a[href]"));
    let text = doc.formatted_text().trim().to_owned();
    let direct = link(&text, None)
        .ok()
        .flatten()
        .filter(|(_, explicit)| *explicit || text.contains(" ⟨https://"))
        .map(|(url, _)| url.into());
    (text, direct)
}

pub(crate) fn resolve(provider: &str, draft: &Draft) -> Result<Target, String> {
    let source = Url::parse(&draft.url).map_err(|_| BAD_SOURCE)?;
    let valid = match provider {
        "telegram" => telegram::canonical_public_post(&draft.url).is_some(),
        "geekjob" => Provider::Geekjob.accepts_url(&source),
        "getmatch" => Provider::Getmatch.accepts_url(&source),
        "talanto" => Provider::Talanto.accepts_url(&source),
        _ => false,
    };
    if !valid {
        return Err(BAD_SOURCE.into());
    }
    let (text, direct) = if provider == "telegram" {
        (details::post_text(&draft.description), None)
    } else {
        (draft.description.as_str(), draft.application_url.as_deref())
    };
    recipient::accepts_resume(&draft.title)?;
    recipient::accepts_resume(text)?;
    if text.contains("адрес ссылки отличается / link differs") {
        return Err(AMBIGUOUS.into());
    }
    match (email(text)?, link(text, direct)?) {
        (Some(_), Some(_)) => Err(AMBIGUOUS.into()),
        (Some(address), None) => Ok(Target::Email(address)),
        (None, Some((_, true))) if invites_telegram_application(text) => Err(AMBIGUOUS.into()),
        (None, Some((url, explicit))) if explicit && !manual_only(&url) => {
            Ok(Target::Form(url.into()))
        }
        (None, Some((url, _))) => Ok(Target::Manual(url.into())),
        (None, None) => Err(NO_TARGET.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn telegram(text: &str) -> Draft {
        Draft {
            title: "Engineer".into(),
            description: text.into(),
            url: "https://t.me/example_jobs/42".into(),
            company: String::new(),
            skills: vec![],
            application_url: None,
            published_at: None,
            metadata: None,
        }
    }

    #[test]
    fn takes_a_single_requested_visible_mailbox_from_each_provider() {
        for (provider, url) in [
            ("telegram", "https://t.me/example_jobs/42"),
            ("getmatch", "https://getmatch.ru/vacancies/42"),
            (
                "geekjob",
                "https://geekjob.ru/vacancy/6b1b9ab03e6366baf208ff3f",
            ),
            (
                "talanto",
                "https://talanto.work/jobs/ed45de2c-a54f-4343-93e2-004f3b10d1dc",
            ),
        ] {
            let mut draft = telegram("Инженер\nОтправьте резюме на почту:\nhr+ops@example.org");
            draft.url = url.into();
            assert_eq!(
                resolve(provider, &draft),
                Ok(Target::Email("hr+ops@example.org".into()))
            );
            draft.description = "To apply, email your resume to: dev@example.org".into();
            assert_eq!(
                resolve(provider, &draft),
                Ok(Target::Email("dev@example.org".into()))
            );
            assert!(resolve("unknown", &draft).is_err());
        }
    }

    #[test]
    fn refuses_unknown_ambiguous_or_closed_applications() {
        for text in [
            "Questions: hi@example.org",
            "Для вопросов: hr@example.org",
            "Apply: one@example.org\nApply: other@example.org",
            "Apply: one@example.org, other@example.org",
            "Apply: one@example.org\nApply: https://company.example/jobs/42",
            "Apply: one@example.org\nBcc: other@example.org",
            "Apply: bad%0aBcc@example.org",
            "Вакансия закрыта\nОтклик: hr@example.org",
            "No attachments.\nApply: hr@example.org",
            "Apply: https://company.example/jobs/42\nhttps://company.example/jobs/13",
            "Apply: https://company.example/jobs/42?token=secret",
            "Apply: https://company.example@evil.example/jobs/42",
            "Apply: https://127.0.0.1/jobs/42",
            "Apply: https://intranet.local/jobs/42",
            "Apply: https://company.example/logout",
            "Apply: https://company.example/",
        ] {
            assert!(resolve("telegram", &telegram(text)).is_err(), "{text}");
        }
        let mut draft = telegram("Engineer");
        draft.description =
            details::with_details(&draft.description, &telegram("Apply: cv@example.org"));
        draft.application_url = Some("https://other.example/jobs/1".into());
        assert!(resolve("telegram", &draft).is_err());
        assert!(resolve("geekjob", &telegram("Apply: cv@example.org")).is_err());
    }

    #[test]
    fn separates_explicit_forms_from_hidden_links_and_platforms() {
        let url = "https://company.example/jobs/42";
        assert_eq!(
            resolve(
                "telegram",
                &telegram(&format!("Откликнуться: {url}?utm_source=tg"))
            ),
            Ok(Target::Form(url.into()))
        );
        for (text, address) in [
            (format!("Apply ⟨{url}⟩"), url),
            (format!("Подробнее: {url}"), url),
            (url.to_string(), url),
            (
                "Apply: https://moscow.hh.ru/vacancy/42".into(),
                "https://moscow.hh.ru/vacancy/42",
            ),
            (
                "Apply: https://career.habr.com/vacancies/42".into(),
                "https://career.habr.com/vacancies/42",
            ),
        ] {
            assert_eq!(
                resolve("telegram", &telegram(&text)),
                Ok(Target::Manual(address.into()))
            );
        }
    }

    #[test]
    fn refuses_an_explicit_telegram_contact_alongside_a_form() {
        let url = "https://company.example/jobs/42";
        for contact in [
            "Apply: @jane_jobs",
            "Откликнуться в Telegram:\n@jane_jobs",
            "Send your CV to t.me/jane_jobs",
            "Apply on Telegram: https://t.me/jane_jobs",
        ] {
            for text in [
                format!("{contact}\nApply: {url}"),
                format!("Apply: {url}\n{contact}"),
            ] {
                assert_eq!(
                    resolve("telegram", &telegram(&text)),
                    Err(AMBIGUOUS.into()),
                    "{text}"
                );
            }
        }
        let text = format!("Questions: @jane_jobs\nApply: {url}");
        assert_eq!(
            resolve("telegram", &telegram(&text)),
            Ok(Target::Form(url.into()))
        );
    }

    #[test]
    fn ignores_invisible_board_contacts_before_extracting_a_recipient_or_link() {
        for style in [
            "display:none",
            "color:blue; DISPLAY :  NoNe  !important;",
            "visibility:hidden",
            "visibility:\tHIDDEN!important; padding:1em",
            "display:/**/none",
        ] {
            let html = format!(
                r#"<p>Engineer</p>
                <div style="{style}"><p>Apply: secret@example.org</p></div>
                <p style="{style}">Apply: https://company.example/jobs/7</p>"#
            );
            let (description, application_url) = board_description(&html);
            assert_eq!(description, "Engineer", "{style}");
            assert_eq!(application_url, None, "{style}");
            let html = format!(
                r#"{html}<p style="display:block;visibility:visible">Apply: jobs@example.org</p>"#
            );
            let (description, application_url) = board_description(&html);
            let draft = Draft {
                url: "https://getmatch.ru/vacancies/7".into(),
                description,
                application_url,
                ..telegram("")
            };
            assert_eq!(
                resolve("getmatch", &draft),
                Ok(Target::Email("jobs@example.org".into())),
                "{style}"
            );
        }
    }

    #[test]
    fn html_preserves_destination_without_trusting_a_hidden_or_misleading_link() {
        let (description, application_url) = board_description(
            r#"<p>Engineer</p><a href="https://company.example/jobs/7/apply">Apply</a>
               <div hidden>Apply: secret@example.org</div>"#,
        );
        assert!(!description.contains("secret"));
        let address = "https://company.example/jobs/7/apply";
        assert_eq!(application_url.as_deref(), Some(address));
        let draft = Draft {
            url: "https://getmatch.ru/vacancies/7".into(),
            description,
            application_url,
            ..telegram("")
        };
        assert_eq!(
            resolve("getmatch", &draft),
            Ok(Target::Manual(address.into()))
        );
        let (description, _) =
            board_description(r#"Apply: <a href="mailto:someone@example.org">hr@example.org</a>"#);
        assert!(resolve("telegram", &telegram(&description)).is_err());
    }
}
