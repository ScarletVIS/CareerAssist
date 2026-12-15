use dom_query::Selection;
use std::collections::BTreeSet;

const NO_CONTACT: &str = "В посте нет однозначного Telegram-контакта для отправки резюме. / The post has no unambiguous Telegram résumé recipient.";
const CLOSED: &str =
    "В посте указано, что приём откликов закрыт. / The post says applications are closed.";

// Require a direct invitation. References to an author, news channel or an
// address for unrelated questions cannot by themselves select a recipient.
fn invitation(label: &str) -> bool {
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

pub(super) fn extract(description: &str, source: &str) -> Result<String, &'static str> {
    let lower = description.to_lowercase();
    if [
        "вакансия закрыта",
        "вакансия в архиве",
        "отклики не принима",
        "резюме не принима",
        "не присылайте резюме",
        "резюме не присылать",
        "не отправляйте резюме",
        "do not send your cv",
        "приём откликов закрыт",
        "прием откликов закрыт",
        "applications closed",
        "applications are closed",
        "no longer accepting applications",
    ]
    .iter()
    .any(|s| lower.contains(s))
    {
        return Err(CLOSED);
    }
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
            "Apply: @jane_jobs or @someone_else",
            "Apply: @a__one\nApply: @b__two",
            "Вакансия закрыта\nДля отклика: @Jane_jobs",
            "Apply: https://t.me.evil.invalid/hr_jobs",
        ] {
            assert!(extract(message, SOURCE).is_err(), "{message}");
        }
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
