//! Shared comparison rules for catalog imports, local collection and publication.
//! Keys narrow the search only. Keep the original URL and description for display.
use reqwest::Url;

type Posting<'a> = (&'a str, &'a str, &'a str, Option<&'a str>);

fn words(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

pub(crate) fn description_key(text: &str) -> Option<String> {
    let prefix: String = words(text).chars().take(180).collect();
    (prefix.chars().count() >= 50).then_some(prefix)
}

fn numeric_path<'a>(url: &'a Url, prefix: &str) -> Option<&'a str> {
    let id = url.path().trim_end_matches('/').strip_prefix(prefix)?;
    (!id.is_empty() && id.bytes().all(|b| b.is_ascii_digit())).then_some(id)
}

pub(crate) fn url_key(input: &str) -> Option<String> {
    let key = source_key(input)?;
    Some(talanto_key(&key).unwrap_or(key))
}

// Older publication histories preserve the original Talanto query and fragment.
pub(crate) fn source_key(input: &str) -> Option<String> {
    let mut url = Url::parse(input.trim()).ok()?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || input.chars().any(char::is_control)
    {
        return None;
    }
    let host = url.host_str()?;
    if url.port().is_none() {
        if ["hh.ru", "hh.kz", "rabota.by"].iter().any(|domain| {
            host == *domain
                || host
                    .split_once('.')
                    .is_some_and(|(_, suffix)| suffix == *domain)
        }) && let Some(id) = numeric_path(&url, "/vacancy/")
        {
            return Some(format!("https://hh.ru/vacancy/{id}"));
        }
        if matches!(host, "career.habr.com" | "www.career.habr.com")
            && let Some(id) = numeric_path(&url, "/vacancies/")
        {
            return Some(format!("https://career.habr.com/vacancies/{id}"));
        }
        if let Some(id) = crate::linkedin::job_id(&url) {
            return Some(format!("https://www.linkedin.com/jobs/view/{id}"));
        }
        if crate::linkedin::linkedin_url(&url)
            && matches!(
                url.path().trim_end_matches('/'),
                "/jobs/search" | "/jobs/search-results"
            )
            && let Some((_, id)) = url.query_pairs().find(|(name, _)| name == "currentJobId")
            && (1..=20).contains(&id.len())
            && id.bytes().all(|b| b.is_ascii_digit())
        {
            return Some(format!("https://www.linkedin.com/jobs/view/{id}"));
        }
        if host == "t.me" {
            return crate::store::intake::canonical_telegram_post(input);
        }
    }
    let mut params: Vec<_> = url
        .query_pairs()
        .into_owned()
        .filter(|(name, _)| {
            let name = name.to_ascii_lowercase();
            !name.starts_with("utm_") && !matches!(name.as_str(), "gclid" | "fbclid" | "yclid")
        })
        .collect();
    params.sort_by(|a, b| a.0.cmp(&b.0));
    url.set_query(None);
    if !params.is_empty() {
        url.query_pairs_mut().extend_pairs(params);
    }
    // An employer may put several roles on one page, distinguished by anchors.
    if matches!(url.fragment(), Some("" | "top")) {
        url.set_fragment(None);
    }
    let path = url.path().trim_end_matches('/').to_owned();
    if url.query().is_none()
        && url.fragment().is_none()
        && matches!(
            path.as_str(),
            "" | "/jobs" | "/careers" | "/vacancies" | "/career"
        )
    {
        return None;
    }
    url.set_path(&path);
    Some(url.into())
}

fn uuid(id: &str) -> bool {
    id.len() == 36
        && id.bytes().enumerate().all(|(index, c)| {
            if matches!(index, 8 | 13 | 18 | 23) {
                c == b'-'
            } else {
                c.is_ascii_hexdigit()
            }
        })
}

pub(crate) fn talanto_key(key: &str) -> Option<String> {
    let path = key
        .strip_prefix("https://")
        .or_else(|| key.strip_prefix("http://"))?;
    let id = path
        .strip_prefix("www.")
        .unwrap_or(path)
        .strip_prefix("talanto.work/jobs/")?
        .split(['?', '#'])
        .next()?
        .trim_end_matches('/');
    uuid(id).then(|| format!("https://talanto.work/jobs/{}", id.to_ascii_lowercase()))
}

pub(crate) fn telegram_link(url: Option<&str>, description: &str) -> Option<String> {
    let post = crate::store::intake::canonical_telegram_post(url?)?;
    if post.contains("?n=") {
        return None;
    }
    crate::telegram::details::posting_key(description)
}

pub(crate) fn stable_id(key: &str) -> bool {
    Url::parse(key).is_ok_and(|url| identifies_posting(&url))
}

fn identifies_posting(url: &Url) -> bool {
    if let Some((team, id)) = url.path().trim_matches('/').split_once('/')
        && !team.is_empty()
        && !url.cannot_be_a_base()
        && url.port().is_none()
    {
        match (url.host_str(), team) {
            (Some("himalayas.app"), "companies") => {
                return crate::job_boards::is_himalayas_card(url);
            }
            (Some("jobs.lever.co" | "jobs.eu.lever.co" | "jobs.ashbyhq.com"), _)
            | (Some("talanto.work"), "jobs") => {
                return uuid(id);
            }
            (
                Some(
                    "job-boards.greenhouse.io"
                    | "boards.greenhouse.io"
                    | "job-boards.eu.greenhouse.io",
                ),
                _,
            ) => {
                return id
                    .strip_prefix("jobs/")
                    .is_some_and(|v| !v.is_empty() && v.bytes().all(|c| c.is_ascii_digit()));
            }
            _ => {}
        }
    }
    matches!(url.host_str(), Some("t.me"))
        || crate::linkedin::job_id(url).is_some()
        || ["/vacancy/", "/vacancies/", "/jobs/", "/job/"]
            .iter()
            .any(|prefix| numeric_path(url, prefix).is_some())
}

pub(crate) fn matches(a: Posting<'_>, b: Posting<'_>) -> bool {
    let same_role =
        || !a.0.trim().is_empty() && words(a.0) == words(b.0) && words(a.1) == words(b.1);
    if let (Some(left), Some(right)) = (a.3.and_then(url_key), b.3.and_then(url_key))
        && let (Ok(left), Ok(right)) = (Url::parse(&left), Url::parse(&right))
    {
        if left == right {
            return identifies_posting(&left) || same_role();
        }
        let linked_left = telegram_link(Some(left.as_str()), a.2);
        let linked_right = telegram_link(Some(right.as_str()), b.2);
        if linked_left.as_deref() == Some(right.as_str())
            || linked_right.as_deref() == Some(left.as_str())
            || (linked_left.is_some() && linked_left == linked_right)
        {
            return true;
        }
        // Separate positions in one post or on one landing page are distinct.
        // New posting IDs can be daily reposts of precisely the same job.
        if left.host_str() == right.host_str()
            && (left.path() == right.path() || a.1.trim().is_empty())
        {
            return false;
        }
    }
    description_key(a.2).is_some() && same_role() && words(a.2) == words(b.2)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stable_job_ids_survive_tracking_slugs_and_regional_domains() {
        for (original, other) in [
            (
                "https://www.talanto.work/jobs/ED45DE2C-A54F-4343-93E2-004F3B10D1DC/?ref=telegram#apply",
                "https://talanto.work/jobs/ed45de2c-a54f-4343-93e2-004f3b10d1dc",
            ),
            (
                "https://krsk.hh.ru/vacancy/123?hhtmFrom=search",
                "https://hh.kz/vacancy/123/",
            ),
            (
                "https://de.linkedin.com/jobs/view/backend-dev-777?trk=feed",
                "https://www.linkedin.com/jobs/view/777",
            ),
            (
                "https://www.linkedin.com/jobs/search-results/?currentJobId=777&trackingId=example",
                "https://www.linkedin.com/jobs/view/777/",
            ),
            (
                "https://t.me/s/Example/111?single",
                "https://t.me/example/111?n=1",
            ),
            (
                "https://jobs.example/job/?id=2&utm_source=web#top",
                "https://jobs.example/job?id=2",
            ),
        ] {
            assert!(url_key(original).is_some());
            assert_eq!(url_key(original), url_key(other));
        }
        assert_ne!(
            url_key("https://t.me/example/111?n=2"),
            url_key("https://t.me/example/111")
        );
        assert_ne!(
            url_key("https://jobs.example/?id=1"),
            url_key("https://jobs.example/?id=2")
        );
        assert!(url_key("https://example.org/careers/").is_none());
        assert!(url_key("https://user:password@example.org/job").is_none());
    }
    #[test]
    fn board_aliases_require_a_stable_posting_id() {
        assert!(stable_id(
            "https://jobs.lever.co/team/00000000-0000-4000-8000-000000000000"
        ));
        assert!(stable_id(
            "https://jobs.ashbyhq.com/team/11111111-aaaa-ffff-8888-999999999999"
        ));
        assert!(stable_id("https://job-boards.greenhouse.io/team/jobs/1234"));
        assert!(!stable_id("https://talanto.work/jobs/engineering"));
        assert!(!stable_id(
            "https://talanto.work/companies/11111111-aaaa-ffff-8888-999999999999"
        ));
        assert!(!stable_id("https://jobs.lever.co/team/engineering"));
        assert!(!stable_id("https://example.com/team/jobs/1234"));
    }

    #[test]
    fn a_company_page_can_advertise_several_openings() {
        let shared = Some("https://company.example/join-us");
        assert!(!matches(
            ("Designer", "Example", "", shared),
            ("Engineer", "Example", "", shared)
        ));
        assert_ne!(
            url_key("https://company.example/ru/careers#designer"),
            url_key("https://company.example/ru/careers#developer")
        );
    }

    #[test]
    fn a_repost_with_a_new_id_requires_the_entire_text_and_same_role() {
        let text = "DevOps Engineer for the infrastructure and production team. ".repeat(5);
        let a = (
            "Разработчик",
            "A",
            &text[..],
            Some("https://hh.ru/vacancy/1"),
        );
        assert!(matches(
            a,
            (" разработчик ", "a", &text.to_uppercase(), None)
        ));
        assert!(matches(
            a,
            ("Разработчик", "A", &text, Some("https://hh.ru/vacancy/2"))
        ));
        assert!(!matches(a, ("Разработчик", "B", &text, None)));
        assert!(!matches(
            a,
            ("Разработчик", "A", &format!("{text}extra"), None)
        ));
        assert!(!matches(
            ("Role", "", "Short", None),
            ("Role", "", "Short", None)
        ));
    }
}
