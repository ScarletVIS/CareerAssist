use super::{
    Claim, FetchError, Listing, Provider, ScheduledSelection, listings, network, scheduled_board,
};
use serde::Deserialize;
use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};
use tokio::sync::Mutex;

pub(super) const QUERY: &str = "catalog:ats-directory";
const URL: &str = "https://raw.githubusercontent.com/moonie0201/ats-directory/main/companies.jsonl";
const BATCH_SIZE: usize = 10;
const TTL: Duration = Duration::from_secs(24 * 60 * 60);
const UNAVAILABLE: &str = "Не удалось загрузить каталог компаний с GitHub. / Could not load the company directory from GitHub.";
const EMPTY: &str = "В каталоге нет доступных страниц этой площадки. / No usable boards for this platform in the directory.";

type Directory = HashMap<Provider, Vec<String>>;
static CACHE: Mutex<Option<(Instant, Directory)>> = Mutex::const_new(None);

#[derive(Deserialize)]
struct Entry<'a> {
    provider: Provider,
    slug: &'a str,
    status: &'a str,
    region: Option<&'a str>,
}

fn parse(bytes: &[u8]) -> Directory {
    let mut directory = Directory::new();
    for line in bytes.split(|&b| b == b'\n') {
        let Ok(Entry {
            provider,
            slug,
            status: "ok",
            region,
        }) = serde_json::from_slice(line)
        else {
            continue;
        };
        // Never use hosts or URLs supplied by the directory. Preserve case-sensitive slugs.
        let host = match (provider, region) {
            (Provider::Greenhouse, None) => "job-boards.greenhouse.io",
            (Provider::Lever, None) => "jobs.lever.co",
            (Provider::Lever, Some("eu")) => "jobs.eu.lever.co",
            (Provider::Ashby, None) => "jobs.ashbyhq.com",
            _ => continue,
        };
        if (1..=200).contains(&slug.len())
            && slug
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        {
            directory
                .entry(provider)
                .or_default()
                .push(format!("https://{host}/{slug}"));
        }
    }
    for urls in directory.values_mut() {
        urls.sort_unstable();
        urls.dedup();
    }
    directory
}

fn rotate(urls: &[String], cursor: &str) -> Vec<String> {
    // Resume even if the previous company disappeared from the directory.
    let start = urls.partition_point(|url| url.as_str() <= cursor);
    urls[start..]
        .iter()
        .chain(&urls[..start])
        .take(BATCH_SIZE)
        .cloned()
        .collect()
}

pub(super) async fn batch(provider: Provider, cursor: &str) -> Result<Vec<String>, String> {
    let mut cache = CACHE.lock().await;
    if cache
        .as_ref()
        .is_none_or(|(loaded, _)| loaded.elapsed() >= TTL)
    {
        let bytes = network::get(URL).await.map_err(|_| UNAVAILABLE)?;
        let directory = parse(&bytes);
        if directory.is_empty() {
            return Err(UNAVAILABLE.into());
        }
        *cache = Some((Instant::now(), directory));
    }
    let urls = cache
        .as_ref()
        .and_then(|(_, directory)| directory.get(&provider))
        .ok_or(EMPTY)?;
    Ok(rotate(urls, cursor))
}

pub(super) async fn scan<F: Future<Output = Result<Vec<u8>, FetchError>>>(
    provider: Provider,
    claim: &mut Claim,
    urls: Vec<String>,
    mut fetch: impl FnMut(String) -> F,
    mut report: impl FnMut(usize, usize),
) -> Result<(Vec<Listing>, Option<String>), String> {
    let filter = claim.filter.trim().to_lowercase();
    let mut rows = Vec::new();
    let mut seen = HashSet::new();
    let mut remaining = claim.limit as usize;
    let total = urls.len();
    let mut failures = 0;
    let mut last_error = None;
    report(0, total);
    for (index, url) in urls.into_iter().enumerate() {
        let source = scheduled_board(provider, &url, claim.limit)?;
        let result = fetch(source.endpoint.clone()).await.and_then(|bytes| {
            listings(
                provider,
                &source,
                &bytes,
                &filter,
                remaining,
                Some(ScheduledSelection {
                    provider: claim.provider,
                    known: &claim.known,
                    selected: Some(&seen),
                }),
            )
            .map_err(FetchError::Company)
        });
        match result {
            Ok(postings) => {
                for posting in postings {
                    seen.insert(posting.url.clone());
                    if !claim.known.contains(&posting.url) {
                        remaining -= 1;
                    }
                    rows.push(posting);
                }
            }
            Err(FetchError::Interrupted(message)) => {
                // Keep earlier results and retry this company on the next check.
                return if index == failures {
                    Err(message)
                } else {
                    Ok((rows, Some(message)))
                };
            }
            Err(FetchError::Company(message)) => {
                failures += 1;
                last_error = Some(message);
            }
        }
        claim.catalog_cursor = url;
        report(index + 1, total);
        if remaining == 0 {
            break;
        }
    }
    if failures == total {
        return Err(last_error.unwrap_or_else(|| EMPTY.into()));
    }
    let warning = (failures > 0).then(|| format!(
        "Не удалось проверить часть компаний ({failures}). / Could not check some companies ({failures})."
    ));
    Ok((rows, warning))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{self, scheduled_sources as sources, vacancy_searches};
    use std::{future::ready, path::Path};

    #[test]
    fn only_live_boards_with_supported_slugs_and_regions_are_used() {
        let directory = parse(
            br#"
            {"provider":"greenhouse","slug":"My-Team","status":"ok","url":"https://example.org"}
            {"provider":"greenhouse","slug":"My-Team","status":"ok"}
            {"provider":"lever","slug":"Test_1","region":"eu","status":"ok"}
            {"provider":"lever","slug":"Example","region":null,"status":"ok"}
            {"provider":"ashby","slug":"Another","status":"ok"}
            {"provider":"lever","slug":"company","region":"other","status":"ok"}
            {"provider":"ashby","slug":"gone","status":"dead"}
            {"provider":"ashby","slug":"unverified","status":"unconfirmed"}
            {"provider":"greenhouse","slug":"bad/../path","status":"ok"}
            {"provider":"lever","slug":"x?param","status":"ok"}
            {"provider":"ashby","slug":"","status":"ok"}
            {"provider":"custom","slug":"extra","status":"ok"}
            {"provider":"unknown","slug":"extra","status":"ok"}
            broken
        "#,
        );
        assert_eq!(
            directory[&Provider::Greenhouse],
            ["https://job-boards.greenhouse.io/My-Team"]
        );
        assert_eq!(
            directory[&Provider::Lever],
            [
                "https://jobs.eu.lever.co/Test_1",
                "https://jobs.lever.co/Example"
            ]
        );
        assert_eq!(
            directory[&Provider::Ashby],
            ["https://jobs.ashbyhq.com/Another"]
        );
        assert_eq!(directory.len(), 3);
    }

    #[test]
    fn rotates_after_a_removed_company_and_wraps_without_repeating_short_lists() {
        let all = (0..12).map(|n| format!("team{n:02}")).collect::<Vec<_>>();
        assert_eq!(rotate(&all, ""), all[..10]);
        let batch = rotate(&all, "team09");
        assert_eq!(batch.len(), 10);
        assert_eq!(batch[..3], ["team10", "team11", "team00"]);
        assert_eq!(rotate(&all[..2], "team00a"), ["team01", "team00"]);
    }

    fn claim() -> Claim {
        let mut db = store::open(Path::new(":memory:")).unwrap();
        let source = sources::save(
            &mut db,
            &sources::Settings {
                linkedin_mode: None,
                id: None,
                provider: sources::Provider::Greenhouse,
                name: String::new(),
                query: QUERY.into(),
                filter: "Rust".into(),
                interval: 60,
                limit: 2,
            },
            1,
        )
        .unwrap();
        vacancy_searches::claim(&db, source.id, 1, false)
            .unwrap()
            .unwrap()
    }

    fn urls() -> Vec<String> {
        ["first", "second", "third", "fourth"]
            .map(|slug| format!("https://job-boards.greenhouse.io/{slug}"))
            .into()
    }

    #[tokio::test]
    async fn shared_limit_ignores_known_urls_and_duplicates_from_another_board() {
        let mut claim = claim();
        claim.known.insert("https://example.org/old".into());
        let mut results = [
            Err(FetchError::Company("404".into())),
            Ok(
                br#"{"jobs":[{"title":"Designer","absolute_url":"https://example.org/no"},
                {"title":"Rust","absolute_url":"https://example.org/old"},
                {"title":"Rust","absolute_url":"https://example.org/x"}]}"#
                    .to_vec(),
            ),
            Ok(
                br#"{"jobs":[{"title":"Rust","absolute_url":"https://example.org/x"},
                {"title":"Rust","absolute_url":"https://example.org/y"},
                {"title":"Rust","absolute_url":"https://example.org/z"}]}"#
                    .to_vec(),
            ),
        ]
        .into_iter();
        let mut progress = Vec::new();
        let (rows, warning) = scan(
            Provider::Greenhouse,
            &mut claim,
            urls(),
            |_| ready(results.next().unwrap()),
            |n, total| progress.push((n, total)),
        )
        .await
        .unwrap();
        assert!(warning.is_some());
        assert_eq!(progress, [(0, 4), (1, 4), (2, 4), (3, 4)]);
        assert_eq!(claim.catalog_cursor, urls()[2]);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].company, "second");
        assert_eq!(rows[1].url, "https://example.org/y");
    }

    #[tokio::test]
    async fn interruption_retains_completed_companies_and_retries_the_interrupted_one() {
        let mut claim = claim();
        let mut results = [
            Ok(br#"{"jobs":[{"title":"Rust","absolute_url":"https://example.org/x"}]}"#.to_vec()),
            Err(FetchError::Interrupted("429".into())),
        ]
        .into_iter();
        let (rows, warning) = scan(
            Provider::Greenhouse,
            &mut claim,
            urls(),
            |_| ready(results.next().unwrap()),
            |_, _| {},
        )
        .await
        .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(warning.as_deref(), Some("429"));
        assert_eq!(claim.catalog_cursor, urls()[0]);
        let error = scan(
            Provider::Greenhouse,
            &mut claim,
            urls()[1..].to_vec(),
            |_| ready(Err(FetchError::Interrupted("offline".into()))),
            |_, _| {},
        )
        .await
        .unwrap_err();
        assert_eq!(error, "offline");
        assert_eq!(claim.catalog_cursor, urls()[0]);
    }
}
