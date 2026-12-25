use dom_query::Selection;
use std::collections::BTreeSet;

const NO_CONTACT: &str = "В посте нет однозначного Telegram-контакта для отправки резюме. / The post has no unambiguous Telegram résumé recipient.";
const CLOSED: &str =
    "В посте указано, что приём откликов закрыт. / The post says applications are closed.";
const NO_RESUME: &str =
    "В посте указано, что резюме не требуется. / The post says a résumé is not needed.";

// Require a direct invitation. References to an author, news channel or an
// address for unrelated questions cannot by themselves select a recipient.
pub(crate) fn invitation(label: &str) -> bool {
    let normalized = label
        .trim_matches(|c: char| !c.is_alphanumeric())
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    let label = normalized
        .strip_suffix(" в telegram")
        .or_else(|| normalized.strip_suffix(" в телеграм"))
        .or_else(|| normalized.strip_suffix(" в лс"))
        .or_else(|| normalized.strip_suffix(" on telegram"))
        .unwrap_or(&normalized);
    matches!(
        label,
        "отклик"
            | "отклики"
            | "для отклика"
            | "для откликов"
            | "куда откликаться"
            | "откликнуться"
            | "откликаться"
            | "контакт для отклика"
            | "контакты для отклика"
            | "для отклика пишите"
            | "для отклика писать"
            | "для отклика напишите"
            | "для отклика присылайте резюме"
            | "для отклика отправьте резюме"
            | "резюме отправлять"
            | "резюме присылать"
            | "резюме направлять"
            | "резюме присылайте"
            | "резюме отправляйте"
            | "отправить резюме"
            | "отправьте резюме"
            | "прислать резюме"
            | "присылайте резюме"
            | "присылайте cv"
            | "отправляйте резюме"
            | "apply"
            | "apply here"
            | "apply to"
            | "to apply contact"
            | "to apply message"
            | "send cv to"
            | "send your cv to"
            | "send resume to"
            | "send your resume to"
            | "send your résumé to"
            | "application contact"
    )
}

fn handle(value: &str) -> Option<String> {
    let value = value.trim().trim_end_matches(['.', ',', '!']);
    let raw = value
        .strip_prefix('@')
        .or_else(|| value.strip_prefix("https://t.me/"))
        .or_else(|| value.strip_prefix("t.me/"))?
        .trim_end_matches('/');
    if raw.contains('/') || raw.contains('@') {
        return None;
    }
    crate::telegram::channel_name(raw).ok()
}

// The Telegram preview often renders the destination behind an action label.
// Keep it with the label when converting the posting to its durable text.
pub(crate) fn annotate_links(body: &Selection<'_>) {
    for anchor in body.select("a[href]").iter() {
        let text = anchor.text();
        let label = text.trim();
        let href = anchor.attr_or("href", "");
        let target = href
            .strip_prefix("https://t.me/")
            .and_then(|_| handle(&href));
        if let Some(displayed) = handle(label) {
            if target.as_ref() != Some(&displayed) {
                anchor.set_text(&format!("{label} (адрес ссылки отличается / link differs)"));
            }
        } else if let Some(target) = target {
            if invitation(label) {
                anchor.set_text(&format!("{label}: @{target}"));
            } else if matches!(
                label.to_lowercase().as_str(),
                "сюда" | "здесь" | "написать" | "here"
            ) {
                anchor.set_text(&format!("@{target}"));
            }
        }
    }
}

fn declines_resume(lower: &str) -> bool {
    // Normalize punctuation and line breaks without matching "no" at the end
    // of another word, or treating a generic invitation as a request for a CV.
    let words = lower
        .split(|c: char| !c.is_alphanumeric() && !matches!(c, '\'' | '’'))
        .filter(|word| !word.is_empty())
        .map(|word| match word {
            "резюме" | "resume" | "résumé" | "resumé" | "cvs" | "resumes" | "résumés" => {
                "cv"
            }
            "don't" | "don’t" => "do not",
            _ => word,
        })
        .collect::<Vec<_>>()
        .join(" ");
    let text = format!(" {words} ");
    [
        " без cv ",
        " без вложений ",
        " cv не присылайте ",
        " cv не отправляйте ",
        " cv не прикладывайте ",
        " no attachments ",
        " do not submit a cv ",
        " do not submit your cv ",
        " do not submit cv ",
        " без отправки cv ",
        " cv не нужно ",
        " cv не надо ",
        " cv не требуется ",
        " cv не присылать ",
        " cv не отправлять ",
        " cv не прикладывать ",
        " cv присылать не нужно ",
        " cv отправлять не нужно ",
        " не присылайте cv ",
        " не отправляйте cv ",
        " не прикладывайте cv ",
        " не присылать cv ",
        " не отправлять cv ",
        " не нужно присылать cv ",
        " не нужно отправлять cv ",
        " не нужно прикладывать cv ",
        " no cv ",
        " without cv ",
        " without a cv ",
        " cv not required ",
        " cv is not required ",
        " cv not needed ",
        " cv is not needed ",
        " do not send cv ",
        " do not send a cv ",
        " do not send your cv ",
        " do not attach cv ",
        " do not attach a cv ",
        " do not attach your cv ",
    ]
    .iter()
    .any(|phrase| text.contains(phrase))
}

pub(crate) fn accepts_resume(description: &str) -> Result<(), &'static str> {
    let lower = description.to_lowercase();
    if [
        "вакансия закрыта",
        "вакансия уже закрыта",
        "вакансия в архиве",
        "отклики закрыты",
        "отклики не принима",
        "резюме не принима",
        "приём откликов закрыт",
        "прием откликов закрыт",
        "applications closed",
        "position is closed",
        "position has been filled",
        "job is closed",
        "applications are closed",
        "no longer accepting applications",
    ]
    .iter()
    .any(|s| lower.contains(s))
    {
        return Err(CLOSED);
    }
    if declines_resume(&lower) {
        return Err(NO_RESUME);
    }
    Ok(())
}

pub(super) fn extract(description: &str, source: &str) -> Result<String, &'static str> {
    accepts_resume(description)?;
    let channel = source
        .strip_prefix("https://t.me/")
        .and_then(|s| s.split_once('/'))
        .map(|pair| pair.0);
    let mut recipients = BTreeSet::new();
    let mut follows_label = false;
    for line in description.lines().map(str::trim).filter(|s| !s.is_empty()) {
        let start = ["https://t.me/", "t.me/", "@"]
            .iter()
            .filter_map(|pattern| line.find(pattern))
            .min();
        if let Some(start) = start {
            let (label, address) = line.split_at(start);
            if invitation(label) || (label.is_empty() && follows_label) {
                // Trailing prose, multiple contacts or an indirect link make the destination ambiguous.
                let username = handle(address).ok_or(NO_CONTACT)?;
                if channel.is_some_and(|c| c.eq_ignore_ascii_case(&username)) {
                    return Err(NO_CONTACT);
                }
                recipients.insert(username);
                follows_label = true;
                continue;
            }
        }
        follows_label = invitation(line);
    }
    if recipients.len() == 1 {
        Ok(recipients.pop_first().unwrap())
    } else {
        Err(NO_CONTACT)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const SOURCE: &str = "https://t.me/work_posts/5";
    #[test]
    fn accepts_only_an_explicit_unique_application_contact() {
        for message in [
            "Backend\nДля отклика: @Jane_jobs",
            "QA\n✉️ Присылайте резюме в Telegram → https://t.me/Jane_jobs",
            "Contact @ad_owner for ads\nSend your CV to @Jane_jobs",
            "Отклики:\n@Jane_jobs",
            "Резюме: @Jane_jobs\nОтклик: @jane_jobs",
        ] {
            assert_eq!(
                extract(message, SOURCE),
                Ok("jane_jobs".to_string()),
                "{message}"
            );
        }
        for message in [
            "Автор: @ad_owner",
            "Резюме: @jane_jobs",
            "Для отклика:\n@first_user\n@other_user",
            "Не присылайте резюме в Telegram\nОтклики: @jane_jobs",
            "Не отправлять резюме: @recruiter",
            "Резюме: me@sample.org",
            "Apply: https://t.me/handle_jobs/53",
            "Apply: @work_posts",
            "Откликнуться ⟨https://example.org/jobs/1⟩\n@other_jobs",
            "Apply: @jane_jobs or @someone_else",
            "Apply: @a__one\nApply: @b__two",
            "Вакансия закрыта\nДля отклика: @Jane_jobs",
            "Apply: https://t.me.evil.invalid/hr_jobs",
        ] {
            assert!(extract(message, SOURCE).is_err(), "{message}");
        }
    }
    #[test]
    fn explicit_no_resume_overrides_an_otherwise_valid_invitation() {
        for message in [
            "Резюме не нужно, достаточно ссылки на профиль.",
            "Резюме — не требуется.",
            "Резюме не присылайте",
            "CV не отправляйте",
            "Резюме не прикладывайте",
            "Please don’t submit your CV",
            "Без вложений",
            "Без резюме!",
            "Не отправлять CV.",
            "Резюме присылать не нужно",
            "Не прикладывайте резюме",
            "NO CV\nrequired.",
            "No resume, please",
            "CV is not needed.",
            "Don't send your résumé.",
            "Please do not attach a resume",
        ] {
            assert_eq!(
                extract(&format!("{message}\nApply: @jane_jobs"), SOURCE),
                Err(NO_RESUME),
                "{message}"
            );
        }
        assert_eq!(
            extract("Piano CV editor\nApply: @jane_jobs", SOURCE),
            Ok("jane_jobs".into())
        );
    }

    #[test]
    fn extracts_linked_action_and_rejects_mismatched_visible_username() {
        let doc = dom_query::Document::fragment(
            r#"<div><a href="https://t.me/Jane_jobs">Откликнуться</a></div>"#,
        );
        let body = doc.select("div");
        annotate_links(&body);
        assert_eq!(
            extract(&body.formatted_text(), SOURCE),
            Ok("jane_jobs".into())
        );
        let doc = dom_query::Document::fragment(
            r#"<div>Отклик: <a href="https://example.org">@Jane_jobs</a></div>"#,
        );
        let body = doc.select("div");
        annotate_links(&body);
        assert!(extract(&body.formatted_text(), SOURCE).is_err());
    }
}
