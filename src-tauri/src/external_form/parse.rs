use super::{Applicant, REQUIRED, UNSUPPORTED, same_origin};
use dom_query::{Document, Selection};
use reqwest::Url;
use std::collections::HashSet;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum FileType {
    Text,
    Docx,
}

type Value<'a> = (&'a str, &'a str, Option<FileType>);

pub(super) enum Page {
    Link(Url),
    Form(Spec),
}

pub(super) struct Spec {
    pub action: Url,
    pub multipart: bool,
    pub letter_limit: Option<usize>,
    pub letter_minimum: usize,
    fields: Vec<Field>,
}

enum Source {
    Constant(String),
    Name,
    Email,
    Resume,
    ResumeFile(FileType),
    Letter,
}

struct Field {
    name: String,
    source: Source,
    required: bool,
    minlength: Option<usize>,
    maxlength: Option<usize>,
}

impl Spec {
    pub(super) fn values<'a>(&'a self, applicant: &'a Applicant) -> Result<Vec<Value<'a>>, String> {
        self.checked_values(applicant, false)
    }

    pub(super) fn checked_values<'a>(
        &'a self,
        applicant: &'a Applicant,
        preparing: bool,
    ) -> Result<Vec<Value<'a>>, String> {
        self.fields
            .iter()
            .filter(|field| !preparing || !matches!(field.source, Source::Letter))
            .map(|field| {
                let value = match &field.source {
                    Source::Constant(value) => value,
                    Source::Name => &applicant.name,
                    Source::Email => &applicant.email,
                    Source::Resume | Source::ResumeFile(_) => &applicant.resume,
                    Source::Letter => &applicant.letter,
                };
                let length = value.encode_utf16().count();
                if (field.required && value.trim().is_empty())
                    || (!value.is_empty() && field.minlength.is_some_and(|min| length < min))
                    || field.maxlength.is_some_and(|max| length > max)
                {
                    return Err(REQUIRED.into());
                }
                Ok((
                    field.name.as_str(),
                    value.as_str(),
                    if let Source::ResumeFile(kind) = field.source {
                        Some(kind)
                    } else {
                        None
                    },
                ))
            })
            .collect()
    }
}

fn words(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn key(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn apply_text(text: &str) -> bool {
    matches!(
        words(text).trim_end_matches(['!', '.']),
        "apply"
            | "apply now"
            | "apply for this job"
            | "apply for this position"
            | "submit application"
            | "submit your application"
            | "откликнуться"
            | "откликнуться на вакансию"
            | "отправить отклик"
            | "отправить резюме"
    )
}

const SUBMIT: &str = "button:not([type]),button[type=submit i],input[type=submit i]";
const HIDDEN: &str = "template,noscript,[hidden],[inert],[aria-hidden=true i],dialog:not([open]),[style*='display:none' i],[style*='display: none' i],[style*='visibility:hidden' i],[style*='visibility: hidden' i]";

fn hidden(node: &Selection<'_>) -> bool {
    node.is(HIDDEN) || node.ancestors(None).is(HIDDEN)
}

fn submit_text(button: &Selection<'_>) -> String {
    if button.is("input") {
        button.attr_or("value", "").to_string()
    } else {
        button.text().to_string()
    }
}

fn application_form(form: &Selection<'_>) -> bool {
    ["id", "name", "aria-label"].iter().any(|name| {
        matches!(
            key(&form.attr_or(name, "")).as_str(),
            "jobapplication"
                | "applicationform"
                | "jobapplicationform"
                | "applyform"
                | "apply"
                | "формаотклика"
        )
    }) || form
        .select(SUBMIT)
        .iter()
        .any(|b| apply_text(&submit_text(&b)))
}

pub(super) fn page(url: &Url, html: &str) -> Result<Page, String> {
    let doc = Document::from(html);
    if doc.select("form[action*='captcha' i],iframe[src*='captcha' i],script[src*='captcha' i],script[src*='turnstile' i],[data-sitekey],input[name*='captcha' i]").exists() {
        return Err(REQUIRED.into());
    }
    let bases = doc.select("base[href]");
    let base = if bases.exists() {
        same_origin(url, &bases.first().attr_or("href", ""))?
    } else {
        url.clone()
    };
    let forms = doc.select("form");
    let mut candidates = forms.iter().filter(|f| !hidden(f) && application_form(f));
    if let Some(form) = candidates.next() {
        if candidates.next().is_some()
            || doc
                .select("input[form],select[form],textarea[form],button[form]")
                .exists()
        {
            return Err(UNSUPPORTED.into());
        }
        return parse_form(url, &base, &form).map(Page::Form);
    }
    let mut links = HashSet::new();
    for anchor in doc
        .select("a[href]")
        .iter()
        .filter(|a| !hidden(a) && !a.has_attr("onclick") && apply_text(&a.text()))
    {
        let link = same_origin(&base, &anchor.attr_or("href", ""))?;
        if link != *url {
            links.insert(link);
        }
    }
    if links.len() != 1 {
        return Err(UNSUPPORTED.into());
    }
    Ok(Page::Link(links.into_iter().next().expect("one link")))
}

fn source(control: &Selection<'_>, form: &Selection<'_>, name: &str, typ: &str) -> Option<Source> {
    let id = control.attr_or("id", "");
    let mut labels = vec![key(name), key(&control.attr_or("aria-label", ""))];
    if !id.is_empty() {
        labels.extend(
            form.select("label[for]")
                .iter()
                .filter(|l| l.attr("for").as_deref() == Some(&*id))
                .map(|l| key(&l.text())),
        );
    }
    if control.parent().is("label") {
        labels.push(key(&control.parent().text()));
    }
    let has = |accepted: &[&str]| labels.iter().any(|v| accepted.contains(&v.as_str()));
    if matches!(typ, "textarea" | "file")
        && has(&[
            "cv",
            "resume",
            "cvtext",
            "resumetext",
            "resumefile",
            "резюме",
            "текстрезюме",
            "вашерезюме",
            "прикрепитьрезюме",
        ])
    {
        return Some(if typ == "file" {
            Source::ResumeFile(FileType::Text)
        } else {
            Source::Resume
        });
    }
    if typ == "textarea" && has(&["coverletter", "applicationletter", "сопроводительноеписьмо"])
    {
        return Some(Source::Letter);
    }
    if matches!(typ, "email" | "text")
        && (has(&[
            "email",
            "emailaddress",
            "applicantemail",
            "почта",
            "электроннаяпочта",
            "вашemail",
        ]) || control.attr("autocomplete").as_deref() == Some("email"))
    {
        return Some(Source::Email);
    }
    if typ == "text"
        && (has(&[
            "name",
            "fullname",
            "applicantname",
            "фио",
            "вашеимя",
            "имяифамилия",
        ]) || control.attr("autocomplete").as_deref() == Some("name"))
    {
        return Some(Source::Name);
    }
    None
}

fn parse_form(url: &Url, base: &Url, form: &Selection<'_>) -> Result<Spec, String> {
    let method = form.attr_or("method", "");
    let enctype = form
        .attr_or("enctype", "application/x-www-form-urlencoded")
        .to_ascii_lowercase();
    let controls = form.select("input,textarea,select,button");
    if !method.eq_ignore_ascii_case("post") || form.has_attr("onsubmit")
        || !matches!(enctype.as_str(), "application/x-www-form-urlencoded" | "multipart/form-data")
        || form.select("input[type=password i],iframe,object,[formaction],[formenctype],[formmethod],[onclick],input[type=image i],fieldset[disabled]").exists()
        || controls.length() > 160 || form.select(SUBMIT).length() != 1
        || hidden(&form.select(SUBMIT)) || form.select(SUBMIT).has_attr("disabled") {
        return Err(UNSUPPORTED.into());
    }
    let reference = form.attr_or("action", "");
    let action = if reference.trim().is_empty() {
        url.clone()
    } else {
        same_origin(base, &reference)?
    };
    let multipart = enctype == "multipart/form-data";
    let mut names = HashSet::new();
    let mut fields = Vec::new();
    let mut resumes = 0;
    let mut emails = 0;
    let mut letter_limit = None;
    let mut letter_minimum = 1;
    for control in controls.iter() {
        if control.has_attr("disabled") {
            continue;
        }
        let required = control.has_attr("required")
            || control.attr("aria-required").as_deref() == Some("true");
        let name = control.attr_or("name", "").to_string();
        let typ = if control.is("textarea") {
            "textarea".into()
        } else if control.is("input") {
            control.attr_or("type", "text").to_ascii_lowercase()
        } else if control.is(SUBMIT) {
            "submit".into()
        } else {
            String::new()
        };
        if typ != "hidden" && hidden(&control) {
            if required {
                return Err(REQUIRED.into());
            }
            continue;
        }
        if name.is_empty() {
            if required {
                return Err(REQUIRED.into());
            }
            continue;
        }
        if name.len() > 512 || name.chars().any(char::is_control) {
            return Err(UNSUPPORTED.into());
        }
        let source = if matches!(typ.as_str(), "hidden" | "submit") {
            Some(Source::Constant(control.attr_or("value", "").to_string()))
        } else {
            source(&control, form, &name, &typ)
        };
        let Some(mut source) = source else {
            if required {
                return Err(REQUIRED.into());
            }
            continue;
        };
        if control.has_attr("pattern")
            || control.has_attr("readonly")
            || !names.insert(name.clone())
        {
            return Err(UNSUPPORTED.into());
        }
        if let Source::ResumeFile(kind) = &mut source {
            let accept = control.attr_or("accept", "").to_ascii_lowercase();
            let types: Vec<_> = accept.split(',').map(str::trim).collect();
            if !multipart {
                return Err(REQUIRED.into());
            }
            if types.iter().any(|t| {
                matches!(
                    *t,
                    ".docx"
                        | "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
                )
            }) {
                *kind = FileType::Docx;
            } else if !(accept.trim().is_empty()
                || types
                    .iter()
                    .any(|t| matches!(*t, ".txt" | "text/plain" | "text/*" | "*/*")))
            {
                return Err(REQUIRED.into());
            }
        }
        resumes += usize::from(matches!(source, Source::Resume | Source::ResumeFile(_)));
        emails += usize::from(matches!(source, Source::Email));
        let minlength = control
            .attr("minlength")
            .and_then(|n| n.trim().parse().ok());
        let maxlength = control
            .attr("maxlength")
            .and_then(|n| n.trim().parse().ok());
        if matches!(source, Source::Resume) && maxlength == Some(0) {
            return Err(UNSUPPORTED.into());
        }
        if matches!(source, Source::Letter) {
            if letter_limit.is_some() {
                return Err(UNSUPPORTED.into());
            }
            let limit = maxlength.unwrap_or(4000).min(4000);
            letter_minimum = minlength.unwrap_or(1).max(1);
            // The shortest valid response has three words and two spaces.
            let usable = limit >= 5 && letter_minimum <= limit;
            if required && !usable {
                return Err(REQUIRED.into());
            }
            // Keep zero until all controls have been checked for duplicates.
            letter_limit = Some(if usable { limit } else { 0 });
        }
        fields.push(Field {
            name,
            source,
            required,
            minlength,
            maxlength,
        });
    }
    if resumes != 1 || emails != 1 {
        return Err(UNSUPPORTED.into());
    }
    Ok(Spec {
        action,
        multipart,
        letter_minimum,
        letter_limit: letter_limit.filter(|&max| max > 0),
        fields,
    })
}

pub(super) fn confirmed(html: &str) -> bool {
    let doc = Document::from(html);
    doc.select(HIDDEN).remove();
    doc.select("script,style").remove();
    if doc
        .select("form")
        .iter()
        .any(|f| application_form(&f) || f.select("textarea,input[type=file i]").exists())
    {
        return false;
    }
    doc.select("title,h1,h2,h3,p,[role=status],main,body")
        .iter()
        .any(|node| {
            let text = words(&node.text());
            let first = text.split(['.', '!', '\n']).next().unwrap_or("").trim();
            matches!(
                first,
                "application received"
                    | "application submitted"
                    | "your application has been received"
                    | "your application has been submitted"
                    | "thank you for applying"
                    | "we have received your application"
                    | "мы получили ваш отклик"
                    | "ваш отклик отправлен"
                    | "ваш отклик принят"
                    | "ваше резюме получено"
                    | "спасибо за отклик"
            )
        })
}
