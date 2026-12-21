//! Link-only v3 contract. Keep this file identical in the API and in
//! CareerAssist/src-tauri/src/catalog_v3/sources.rs. Never forward raw input.

fn slug(s: &str) -> bool {
    (1..=80).contains(&s.len())
        && s.starts_with(|c: char| c.is_ascii_alphanumeric())
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
}

fn numeric(s: &str) -> bool {
    !s.starts_with(['+', '0']) && s.parse::<u64>().is_ok()
}

fn posting_uuid(s: &str) -> bool {
    s.len() == 36
        && s.bytes().enumerate().all(|(i, c)| match i {
            8 | 13 | 18 | 23 => c == b'-',
            _ => c.is_ascii_hexdigit(),
        })
}

fn hh_host(host: &str) -> bool {
    const DOMAINS: [&str; 3] = ["hh.ru", "hh.kz", "rabota.by"];
    DOMAINS.contains(&host)
        || host.split_once('.').is_some_and(|(region, suffix)| {
            DOMAINS.contains(&suffix) && slug(region) && !region.contains('_')
        })
}

// Match a small grammar before any browser-style normalization of credentials,
// dot segments, encoded separators or backslashes. Rebuild every returned URL.
pub(super) fn public_link(raw: &str) -> Option<(&'static str, String)> {
    if raw.len() > 500 || raw.contains(['#', '\\']) || !raw.bytes().all(|c| c.is_ascii_graphic()) {
        return None;
    }
    let (base, query) = raw.split_once('?').unwrap_or((raw, ""));
    let (host, path) = base.strip_prefix("https://")?.split_once('/')?;
    let host = host.to_ascii_lowercase();
    let path = path.strip_suffix('/').unwrap_or(path);
    let parts: Vec<_> = path.split('/').collect();
    let (source, url) = match (host.as_str(), parts.as_slice()) {
        (domain, ["vacancy", id]) if hh_host(domain) && numeric(id) => {
            ("hh", format!("https://hh.ru/vacancy/{id}"))
        }
        ("career.habr.com" | "www.career.habr.com", ["vacancies", id]) if numeric(id) => {
            ("habr", format!("https://career.habr.com/vacancies/{id}"))
        }
        ("jobs.lever.co" | "jobs.eu.lever.co", [board, id]) if slug(board) && posting_uuid(id) => (
            "lever",
            format!("https://{host}/{board}/{}", id.to_ascii_lowercase()),
        ),
        (
            "boards.greenhouse.io" | "job-boards.greenhouse.io" | "job-boards.eu.greenhouse.io",
            [board, "jobs", id],
        ) if slug(board) && numeric(id) => {
            let domain = if host == "boards.greenhouse.io" {
                "job-boards.greenhouse.io"
            } else {
                &host
            };
            ("greenhouse", format!("https://{domain}/{board}/jobs/{id}"))
        }
        _ => return None,
    };
    if !query.is_empty() {
        for pair in query.split('&') {
            let (name, _) = pair.split_once('=')?;
            if !(name.starts_with("utm_")
                || matches!(name, "gclid" | "fbclid" | "yclid")
                || matches!(
                    (source, name),
                    ("hh", "hhtmFrom" | "hhtmFromLabel")
                        | ("greenhouse", "gh_src")
                        | ("lever", "lever-source")
                ))
            {
                return None;
            }
        }
    }
    Some((source, url))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_public_links_are_stable() {
        for (raw, source, url) in [
            (
                "https://spb.hh.ru/vacancy/42/?hhtmFrom=search&utm_source=x",
                "hh",
                "https://hh.ru/vacancy/42",
            ),
            ("https://hh.kz/vacancy/42", "hh", "https://hh.ru/vacancy/42"),
            (
                "https://minsk.rabota.by/vacancy/42",
                "hh",
                "https://hh.ru/vacancy/42",
            ),
            (
                "https://www.career.habr.com/vacancies/42?gclid=x",
                "habr",
                "https://career.habr.com/vacancies/42",
            ),
            (
                "https://boards.greenhouse.io/test-co/jobs/42?gh_src=ref",
                "greenhouse",
                "https://job-boards.greenhouse.io/test-co/jobs/42",
            ),
            (
                "https://job-boards.eu.greenhouse.io/test/jobs/42/",
                "greenhouse",
                "https://job-boards.eu.greenhouse.io/test/jobs/42",
            ),
            (
                "https://jobs.eu.lever.co/acme/12345678-1234-1234-1234-123456789ABC?lever-source=x",
                "lever",
                "https://jobs.eu.lever.co/acme/12345678-1234-1234-1234-123456789abc",
            ),
        ] {
            let expected = Some((source, url.to_owned()));
            assert_eq!(public_link(raw), expected);
            assert_eq!(public_link(url), expected);
        }
    }

    #[test]
    fn reject_ambiguous_or_private_links() {
        for raw in [
            "http://hh.ru/vacancy/42",
            "https://user@hh.ru/vacancy/42",
            "https://hh.ru:443/vacancy/42",
            "https://hh.ru.evil.com/vacancy/42",
            "https://hh.ru/vacancy/42?token=secret",
            "https://hh.ru/vacancy/42?n=2",
            "https://hh.ru/vacancy/42#private",
            "https://hh.ru/vacancy/042",
            "https://hh.ru/vacancy/+42",
            "https://hh.ru/vacancy/18446744073709551616",
            "https://hh.ru/other/../vacancy/42",
            "https://hh.ru/vacancy/42%2F",
            "https://career.habr.com/vacancies/0",
            "https://career.habr.com/vacancies/42//",
            "https://jobs.lever.co/acme/not-a-uuid",
            "https://jobs.lever.co/acme/12345678-1234-1234-1234-123456789abc/apply",
            "https://job-boards.greenhouse.io/../jobs/42",
            "https://himalayas.app/jobs/42",
            "https://t.me/private/42",
        ] {
            assert_eq!(public_link(raw), None, "{raw}");
        }
    }
}
