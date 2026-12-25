//! Only the original Telegram post may select a page. Never crawl links in
//! downloaded descriptions or use them to select an application recipient.
use crate::{
    boards::{Listing, network},
    catalog_identity, posting_page,
    search_limits::Queues,
    store::intake,
    with_db,
};
use reqwest::Url;
use tauri::{AppHandle, Manager};

const SEPARATOR: &str = "\n\n—— Подробности вакансии / Job details ——\n";
const MAX_DETAILS: usize = 24_000;

pub(crate) fn post_text(description: &str) -> &str {
    description
        .split_once(SEPARATOR)
        .map_or(description, |(post, _)| post)
}

pub(crate) fn has_details(description: &str) -> bool {
    description.contains(SEPARATOR)
}

pub(crate) fn with_details(post: &str, listing: &Listing) -> String {
    let body = format!(
        "{}\n{}\n{}\n\n{}",
        listing.url, listing.title, listing.company, listing.description
    );
    format!(
        "{post}{SEPARATOR}{}",
        body.chars().take(MAX_DETAILS).collect::<String>().trim()
    )
}

fn detail_label(label: &str) -> bool {
    let label = label
        .trim_end_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase();
    [
        "подробнее",
        "подробности",
        "описание вакансии",
        "полное описание",
        "откликнуться",
        "ссылка на вакансию",
        "вакансия",
        "job details",
        "view job",
        "job description",
        "read more",
        "apply",
        "apply here",
        "more details",
    ]
    .iter()
    .any(|suffix| label.ends_with(suffix))
}

fn candidate(raw: &str, label: &str) -> Option<Url> {
    filtered_link(raw, label, false)
}

// An application path can be shown to the candidate without becoming a
// destination for automatic Telegram description downloads.
pub(crate) fn application_link(raw: &str, label: &str) -> Option<Url> {
    filtered_link(raw, label, true)
}

fn filtered_link(raw: &str, label: &str, application: bool) -> Option<Url> {
    if raw.contains(['\\', '@']) || raw.chars().any(char::is_control) {
        return None;
    }
    let mut url = network::public_url(raw).ok()?;
    let host = url.domain()?;
    if !host.contains('.')
        || host.ends_with('.')
        || [
            "t.me",
            "telegram.me",
            "telegram.org",
            "localhost",
            "local",
            "internal",
            "onion",
            "bit.ly",
            "tinyurl.com",
            "t.co",
            "vk.cc",
            "goo.gl",
            "clck.ru",
            "forms.gle",
        ]
        .iter()
        .any(|domain| {
            host == *domain || host.strip_suffix(domain).is_some_and(|p| p.ends_with('.'))
        })
    {
        return None;
    }
    let key = catalog_identity::url_key(raw)?;
    if matches!(host, "talanto.work" | "www.talanto.work") {
        return Url::parse(&catalog_identity::talanto_key(&key)?).ok();
    }
    let path = url.path().trim_matches('/').to_ascii_lowercase();
    let segments: Vec<_> = path.split('/').collect();
    let last = *segments.last()?;
    if (!application && segments.contains(&"apply"))
        || matches!(
            last,
            "about" | "company" | "companies" | "search" | "all" | "list"
        )
        || segments.iter().any(|s| {
            matches!(
                *s,
                "auth"
                    | "login"
                    | "logout"
                    | "unsubscribe"
                    | "register"
                    | "redirect"
                    | "download"
                    | "delete"
                    | "reset"
                    | "confirm"
                    | "verify"
                    | "oauth"
            )
        })
    {
        return None;
    }
    let job_path = (application && segments.contains(&"apply"))
        || segments.iter().any(|s| {
            matches!(
                *s,
                "jobs"
                    | "job"
                    | "career"
                    | "careers"
                    | "positions"
                    | "openings"
                    | "vacancy"
                    | "vacancies"
                    | "vacantes"
            )
        });
    // Keep only job selectors. Avoid forwarding tracking tags or arbitrary
    // query parameters to a third party, even for a well-known job board.
    let mut ids = Vec::new();
    for (name, value) in url.query_pairs() {
        match name.to_ascii_lowercase().as_str() {
            "id" if !job_path && !detail_label(label) => return None,
            "id" | "job" | "jobid" | "job_id" | "vacancyid" | "vacancy_id" | "gh_jid"
                if !value.is_empty()
                    && value
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_')) =>
            {
                ids.push((name.into_owned(), value.into_owned()))
            }
            "ref" | "source" | "from" | "gh_src" | "trk" | "gclid" | "fbclid" | "yclid"
            | "hhtmfrom" => (),
            k if k.starts_with("utm_") => (),
            _ => return None,
        }
    }
    if ids.is_empty()
        && (matches!(
            last,
            "" | "jobs" | "job" | "careers" | "career" | "vacancies" | "openings"
        ) || !(job_path || detail_label(label) || catalog_identity::stable_id(&key)))
    {
        return None;
    }
    url.set_query(None);
    if !ids.is_empty() {
        url.query_pairs_mut().extend_pairs(ids);
    }
    // Fragments on an employer page can distinguish separate positions.
    Some(url)
}

// Keep URLs hidden underneath labels such as “Подробнее”. A deceptive URL
// label must not cause either its text or its actual destination to be fetched.
pub(super) fn annotate_links(body: &dom_query::Selection<'_>) {
    annotate_anchors(&body.select("a[href]"));
}

pub(crate) fn annotate_anchors(anchors: &dom_query::Selection<'_>) {
    for anchor in anchors.iter() {
        let href = anchor.attr_or("href", "");
        let text = anchor.text();
        let label = text.trim();
        if label.contains('@') && !label.starts_with('@') {
            if !href
                .strip_prefix("mailto:")
                .is_some_and(|email| email.eq_ignore_ascii_case(label))
            {
                anchor.set_text("(адрес ссылки отличается / link differs)");
            }
        } else if label.contains("://") {
            if label != href.as_ref()
                && label.contains("https://")
                && Url::parse(label).ok() != Url::parse(&href).ok()
            {
                anchor.set_text("(адрес ссылки отличается / link differs)");
            }
        } else if !label.starts_with('@')
            && let Some(url) = application_link(&href, label)
        {
            anchor.set_text(&format!("{label} ⟨{url}⟩"));
        }
    }
}

// Preserve the original channel filter and application eligibility. Hidden
// destinations contribute neither keywords nor addresses for auto-applications.
pub(crate) fn visible_text(description: &str) -> std::borrow::Cow<'_, str> {
    let mut rest = post_text(description);
    if !rest.contains(" ⟨https://") {
        return rest.into();
    }
    let mut visible = String::new();
    while let Some((before, after)) = rest.split_once(" ⟨https://") {
        let Some((url, tail)) = after.split_once('⟩') else {
            break;
        };
        if url.contains(char::is_whitespace) {
            break;
        }
        visible.push_str(before);
        rest = tail;
    }
    visible.push_str(rest);
    visible.into()
}

fn target(description: &str) -> Option<Url> {
    let mut selected: Option<Url> = None;
    let mut count = 0;
    for line in post_text(description).lines() {
        for (offset, _) in line.match_indices("https://") {
            count += 1;
            if count > 32 {
                return None;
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
                .next()?
                .trim_end_matches(['.', ',', '!', ';', ':', ')', ']', '}']);
            let Some(url) = candidate(raw, label) else {
                continue;
            };
            if let Some(previous) = &selected
                && catalog_identity::url_key(previous.as_str())
                    != catalog_identity::url_key(url.as_str())
            {
                // A roundup can contain multiple unrelated openings.
                return None;
            }
            selected = Some(url);
        }
    }
    selected
}

pub(crate) fn posting_key(description: &str) -> Option<String> {
    let key = catalog_identity::url_key(target(description)?.as_str())?;
    catalog_identity::stable_id(&key).then_some(key)
}

pub(crate) fn matches_post(post: &str, listing: &Listing) -> bool {
    let title = listing.title.trim().to_lowercase();
    if title.is_empty() || listing.description.trim().is_empty() {
        return false;
    }
    let company = listing.company.trim().to_lowercase();
    let post = visible_text(post).to_lowercase();
    let mut visible = String::new();
    for line in post.lines() {
        let line = line
            .split_once("://")
            .map_or(line, |(prefix, _)| {
                prefix
                    .rsplit_once(char::is_whitespace)
                    .map_or("", |(before, _)| before)
            })
            .trim();
        if let Some((name, value)) = line.split_once(':')
            && matches!(
                name.trim(),
                "компания" | "company" | "employer" | "работодатель"
            )
        {
            let value = value.trim();
            if !value.is_empty()
                && !company.is_empty()
                && !value.contains(&company)
                && !company.contains(value)
            {
                return false;
            }
            continue;
        }
        visible.push(' ');
        visible.push_str(line);
    }
    // Compare words rather than substrings ("Go" in "Mongo" is not a match).
    let words = |c: char| !c.is_alphanumeric() && !matches!(c, '#' | '+');
    let tokens: Vec<_> = visible.split(words).filter(|w| !w.is_empty()).collect();
    let role: Vec<_> = title.split(words).filter(|w| !w.is_empty()).collect();
    if !role.is_empty() && tokens.windows(role.len()).any(|window| window == role) {
        return true;
    }
    role.iter().any(|word| {
        word.chars().count() >= 2
            && !matches!(
                *word,
                "senior"
                    | "middle"
                    | "junior"
                    | "lead"
                    | "developer"
                    | "engineer"
                    | "разработчик"
                    | "инженер"
                    | "remote"
                    | "software"
                    | "the"
                    | "and"
                    | "for"
            )
            && tokens.contains(word)
    })
}

async fn linked(app: &AppHandle, post: &str, manual: bool) -> Option<Listing> {
    if has_details(post) {
        return None;
    }
    let url = target(post)?;
    let queues = app.state::<Queues>();
    let _permit = queues.external_fetch(manual).await;
    let listing = posting_page::fetch(&url, app, posting_page::Origin::Telegram)
        .await
        .ok()?;
    matches_post(post, &listing).then_some(listing)
}

pub(super) fn merge(draft: &mut Listing, listing: Listing) {
    draft.description = with_details(&draft.description, &listing);
    draft.company = listing.company;
    draft.title = listing.title;
    draft.metadata = listing.metadata;
    draft.skills = listing.skills;
}

pub(crate) async fn enrich(app: &AppHandle, draft: &mut Listing, manual: bool) {
    if let Some(listing) = linked(app, &draft.description, manual).await {
        merge(draft, listing);
    }
}

#[tauri::command]
pub(crate) async fn telegram_vacancy_details(
    app: AppHandle,
    id: i64,
) -> Result<Option<String>, String> {
    let Some(source) = with_db(app.state(), |conn| intake::source(conn, id))? else {
        return Ok(None);
    };
    if crate::telegram::canonical_public_post(&source.url).is_none() {
        return Ok(None);
    }
    Ok(linked(&app, &source.description, true)
        .await
        .map(|listing| with_details(&source.description, &listing)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::telegram::{Target, parse_messages};

    const CARD: &str = "https://talanto.work/jobs/ed45de2c-a54f-4343-93e2-004f3b10d1dc";

    fn parse_post(body: &str) -> Listing {
        let page = format!(
            r#"<article class="tgme_widget_message" data-post="example_jobs/42">
            <div class="tgme_widget_message_text">{body}</div></article>"#
        );
        parse_messages(&page, &Target::parse("t.me/example_jobs/42").unwrap())
            .unwrap()
            .remove(0)
    }

    #[test]
    fn hidden_link_survives_preview_but_misleading_labels_do_not_select_a_page() {
        let post = parse_post(&format!(
            r#"PHP Engineer<br>Компания: <a href="https://example.org/">Example</a>
            <br><a href="{CARD}?utm_source=telegram#apply">Откликнуться</a>
            <br>Все вакансии: <a href="https://t.me/other_jobs">@other_jobs</a>"#
        ));
        assert_eq!(posting_key(&post.description).as_deref(), Some(CARD));
        assert!(post.description.contains("@other_jobs"));
        assert!(!visible_text(&post.description).contains("talanto"));
        assert!(!post.description.contains("utm_source"));
        assert_ne!(
            posting_key("https://example.org/jobs/123#one"),
            posting_key("https://example.org/jobs/123#two")
        );
        for href in ["javascript:void(0)", "https://elsewhere.example/jobs/8"] {
            let post = parse_post(&format!(r#"PHP<br><a href="{href}">{CARD}</a>"#));
            assert!(target(&post.description).is_none());
        }
    }

    #[test]
    fn rejects_unsafe_destinations_general_pages_and_roundups() {
        for url in [
            "http://example.org/jobs/1",
            "file:///jobs/42",
            "https://user@example.org/jobs/2",
            "https://example.org:8443/jobs/2",
            "https://localhost/jobs/123",
            "https://127.0.0.1/jobs/1",
            "https://[::1]/jobs/4",
            "https://intranet.local/jobs/88",
            "https://t.me/jobs404",
            "https://company.example/",
            "https://company.example/careers",
            "https://example.org/jobs/1?token=secret",
            "https://talanto.work/jobs/latest",
            "https://company.example/logout",
            "https://bit.ly/jobs/20",
        ] {
            let text = format!("Подробнее: {url}");
            assert!(target(&text).is_none(), "{url}");
            assert_eq!(posting_key(&text), None);
        }
        assert!(target(&format!("{CARD} и https://hh.ru/vacancy/42")).is_none());
        assert_eq!(
            posting_key(&format!(
                "Компания: https://example.org/company?id=7\n{CARD}"
            ))
            .as_deref(),
            Some(CARD)
        );
        assert_eq!(
            target("https://example.org/jobs/13?ref=tg&utm_source=ad")
                .unwrap()
                .as_str(),
            "https://example.org/jobs/13"
        );
        assert_eq!(
            posting_key(&format!("({CARD}/?from=tg).\n{CARD}")).as_deref(),
            Some(CARD)
        );
    }

    #[test]
    fn employer_page_must_match_the_role_and_never_supplies_the_application_destination() {
        let mut post = parse_post(
            r#"PHP Engineer<br><a href="https://careers.example/open/alpha">Подробнее</a>"#,
        );
        let url = target(&post.description).unwrap();
        let mut job = posting_page::parse(
            &url,
            br#"<h1>PHP Engineer</h1>
            <div class="job-description">Maintain SQL services. Apply: @someone_else
            https://hh.ru/vacancy/44</div>"#,
            posting_page::Origin::Telegram,
        )
        .unwrap();
        assert!(!matches_post(
            "Rust Developer\nПодробнее https://example.org/jobs/php",
            &job
        ));
        job.company = "Example".into();
        assert!(!matches_post("PHP Engineer\nКомпания: Other", &job));
        assert!(matches_post(&post.description, &job));
        let original = post.clone();
        job.application_url = Some("https://other.example".into());
        merge(&mut post, job);
        assert!(post.description.contains("Maintain SQL services."));
        assert_eq!(post_text(&post.description), original.description);
        assert_eq!(posting_key(&post.description), None);
        assert_eq!(post.url, original.url);
        assert_eq!(post.application_url, None);
        assert!(has_details(&post.description));
    }

    #[test]
    fn refetch_recovers_a_previously_hidden_link_without_losing_the_card() {
        let mut db = crate::store::open(std::path::Path::new(":memory:")).unwrap();
        let old = parse_post("PHP Engineer<br>Подробнее");
        let id = intake::save(&mut db, &old).unwrap().id;
        let new = parse_post(&format!(
            r#"PHP Engineer<br><a href="{CARD}">Подробнее</a>"#
        ));
        let saved = intake::save(&mut db, &new).unwrap();
        assert!(saved.existing && saved.description_updated);
        assert_eq!(saved.id, id);
        let job = Listing {
            url: CARD.into(),
            description: "PHP and SQL".into(),
            ..old
        };
        assert_eq!(intake::find_duplicate(&db, &job).unwrap(), Some(id));
    }

    #[test]
    fn existing_telegram_card_accepts_linked_text_only_on_confirmation() {
        use crate::store::{self, vacancy_analysis};
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("jobs.sqlite");
        let mut conn = store::open(&path).unwrap();
        let post = parse_post(&format!("PHP Engineer<br>Подробнее: {CARD}"));
        let id = intake::save(&mut conn, &post).unwrap().id;
        let job = Listing {
            title: "PHP Engineer".into(),
            description: "PHP and SQL".into(),
            url: CARD.into(),
            ..post.clone()
        };
        let details = with_details(&post.description, &job);
        vacancy_analysis::save(&mut conn, id, "First", None).unwrap();
        assert_eq!(
            intake::source(&conn, id).unwrap().unwrap().description,
            post.description
        );
        let selected = |value: &str| {
            Some(serde_json::from_value(serde_json::json!({"telegramDescription":value})).unwrap())
        };
        assert!(
            vacancy_analysis::save(
                &mut conn,
                id,
                "Stale",
                selected(&with_details("changed", &job))
            )
            .is_err()
        );
        assert_eq!(
            vacancy_analysis::get(&conn, id).unwrap().as_deref(),
            Some("First")
        );
        vacancy_analysis::save(&mut conn, id, "Second", selected(&details)).unwrap();
        drop(conn);
        let conn = store::open(&path).unwrap();
        assert_eq!(
            intake::source(&conn, id).unwrap().unwrap().description,
            details
        );
        assert_eq!(intake::find_duplicate(&conn, &job).unwrap(), Some(id));
    }
}
