use super::fit::{self, Requirements};
use super::{Job, Result, write_job};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub(crate) use super::fit::VacancyDetails as Metadata;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Draft {
    pub title: String,
    pub company: String,
    pub skills: Vec<String>,
    pub description: String,
    pub url: String,
    #[serde(
        rename = "applicationUrl",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub application_url: Option<String>,
    #[serde(
        rename = "publishedAt",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub published_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata: Option<Metadata>,
}

impl Draft {
    fn has_source(&self) -> bool {
        !(self.title.is_empty() && self.description.is_empty() && self.url.is_empty())
    }

    fn normalized(&self) -> Result<Self> {
        let mut skills: Vec<_> = self
            .skills
            .iter()
            .map(|skill| {
                skill
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .to_lowercase()
            })
            .collect();
        if skills.iter().any(String::is_empty) {
            return Err("Название навыка пустое. / A skill name is empty.".into());
        }
        skills.sort_unstable();
        skills.dedup();
        Ok(Self {
            title: self.title.trim().to_owned(),
            company: self.company.trim().to_owned(),
            skills,
            description: self.description.trim().to_owned(),
            url: normalized_url(&self.url)?,
            application_url: None,
            published_at: self.published_at.clone(),
            metadata: None,
        })
    }
}

fn normalized_url(url: &str) -> Result<String> {
    let url = url.trim();
    if url.is_empty() {
        return Ok(String::new());
    }
    let parsed = reqwest::Url::parse(url)?;
    if !matches!(parsed.scheme(), "http" | "https")
        || parsed.host().is_none()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || url.chars().any(char::is_control)
    {
        return Err("Некорректная ссылка на вакансию. / Invalid vacancy URL.".into());
    }
    Ok(parsed.into())
}

pub(super) fn normalized_analysis(value: Option<&str>) -> Result<Option<&str>> {
    let text = value.map(str::trim).filter(|text| !text.is_empty());
    if text.is_some_and(|value| value.chars().count() > 4000) {
        return Err(
            "Сократите анализ до 4000 символов. / Shorten the analysis to 4,000 characters.".into(),
        );
    }
    Ok(text)
}

pub(crate) fn canonical_telegram_post(url: &str) -> Option<String> {
    let mut url = reqwest::Url::parse(url.trim()).ok()?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str() != Some("t.me")
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    let position = url
        .query_pairs()
        .find(|(name, _)| name == "n")
        .map(|(_, value)| value.parse::<u32>())
        .transpose()
        .ok()?
        .unwrap_or(1);
    url.set_scheme("https").ok()?;
    url.set_query(None);
    url.set_fragment(None);
    let mut key = crate::telegram::canonical_public_post(url.as_str())?;
    if position > 1 {
        key.push_str(&format!("?n={position}"));
    }
    Some(key)
}

const MIN_DESCRIPTION_WORDS: usize = 12;
const MIN_DESCRIPTION_ALPHANUMERIC: usize = 120;
const DESCRIPTION_PREFIX_LENGTH: usize = 180;
const MAX_TELEGRAM_ALIASES: usize = 256;
const INVALID_TELEGRAM_ALIAS: &str =
    "Недопустимая или повторяющаяся ссылка Telegram. / Invalid or duplicate Telegram alias.";

fn normalized_words(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

pub(crate) fn description_identity(text: &str) -> Option<String> {
    // Short announcements and boilerplate alone do not identify a posting across sources.
    if text.split_whitespace().take(MIN_DESCRIPTION_WORDS).count() < MIN_DESCRIPTION_WORDS
        || text
            .chars()
            .filter(|character| character.is_alphanumeric())
            .take(MIN_DESCRIPTION_ALPHANUMERIC)
            .count()
            < MIN_DESCRIPTION_ALPHANUMERIC
    {
        return None;
    }
    Some(normalized_words(text))
}

fn description_prefix(identity: &str) -> String {
    // The index narrows the lookup. A match still requires the entire normalized text.
    identity.chars().take(DESCRIPTION_PREFIX_LENGTH).collect()
}

fn insert_dedup_keys(
    tx: &Transaction<'_>,
    id: i64,
    urls: [&str; 2],
    descriptions: [&str; 2],
    aliases: &[String],
) -> Result<()> {
    let mut stmt = tx.prepare_cached(
        "INSERT INTO vacancy_intake_key(kind, value, vacancy_id) VALUES (?1, ?2, ?3)
         ON CONFLICT(kind, value, vacancy_id) DO NOTHING",
    )?;
    for key in urls.into_iter().filter_map(canonical_telegram_post) {
        stmt.execute(params!["telegram", key, id])?;
    }
    for alias in aliases {
        stmt.execute(params!["telegram", alias, id])?;
    }
    for identity in descriptions.into_iter().filter_map(description_identity) {
        stmt.execute(params!["description", description_prefix(&identity), id])?;
    }
    Ok(())
}

pub(super) fn backfill_dedup_keys(tx: &Transaction<'_>) -> Result<()> {
    let mut stmt = tx.prepare(
        "SELECT vacancy_id, url, description, reviewed_url, reviewed_description FROM vacancy_intake",
    )?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let original_url: String = row.get(1)?;
        let original_description: String = row.get(2)?;
        let reviewed_url: Option<String> = row.get(3)?;
        let reviewed_description: Option<String> = row.get(4)?;
        insert_dedup_keys(
            tx,
            row.get(0)?,
            [&original_url, reviewed_url.as_deref().unwrap_or("")],
            [
                &original_description,
                reviewed_description.as_deref().unwrap_or(""),
            ],
            &[],
        )?;
    }
    Ok(())
}

pub(crate) fn find_duplicate(conn: &Connection, draft: &Draft) -> Result<Option<i64>> {
    let normalized = draft.normalized()?;
    find_duplicate_normalized(conn, &normalized, &normalized)
}

fn matches_description(row: &Row<'_>, company: &str, text: &str) -> rusqlite::Result<bool> {
    let mut known_company = false;
    let mut matches_company = false;
    for column in [1, 2] {
        let stored_company: String = row.get(column)?;
        let stored_company = normalized_words(&stored_company);
        known_company |= !stored_company.is_empty();
        matches_company |= stored_company == company;
    }
    if !company.is_empty() && known_company && !matches_company {
        return Ok(false);
    }
    let original: String = row.get(3)?;
    let reviewed: Option<String> = row.get(4)?;
    Ok([Some(original), reviewed]
        .into_iter()
        .flatten()
        .any(|candidate| normalized_words(&candidate) == text))
}

fn telegram_aliases(
    conn: &Connection,
    id: i64,
    source: &str,
    reviewed: Option<&str>,
) -> rusqlite::Result<Vec<String>> {
    let mut aliases = conn.prepare_cached(
        "SELECT value FROM vacancy_intake_key
         WHERE vacancy_id=?1 AND kind='telegram' AND value NOT IN (?2, ?3)
         ORDER BY value",
    )?;
    aliases
        .query_map(
            params![
                id,
                canonical_telegram_post(source).unwrap_or_default(),
                reviewed
                    .and_then(canonical_telegram_post)
                    .unwrap_or_default()
            ],
            |row| row.get(0),
        )?
        .collect()
}

pub(crate) fn remember_duplicate_link(tx: &Transaction<'_>, id: i64, draft: &Draft) -> Result<()> {
    let Some(url) = canonical_telegram_post(&draft.url) else {
        return Ok(());
    };
    let taken: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM vacancy_intake_key WHERE kind='telegram' AND value=?1)",
        [&url],
        |row| row.get(0),
    )?;
    if taken {
        return Ok(());
    }
    let Some(text) = description_identity(&draft.description) else {
        return Ok(());
    };
    // A link supplied together with a duplicate belongs to the same job only
    // when its own posting matches the saved text.
    let company = normalized_words(&draft.company);
    let row = tx.query_row(
        "SELECT i.vacancy_id, i.company, v.company, i.description, i.reviewed_description, i.url, i.reviewed_url
         FROM vacancy_intake i JOIN vacancy v ON v.id=i.vacancy_id WHERE i.vacancy_id=?1",
        [id],
        |row| {
            if matches_description(row, &company, &text)? {
                Ok(Some((row.get::<_, String>(5)?, row.get::<_, Option<String>>(6)?)))
            } else {
                Ok(None)
            }
        },
    ).optional()?.flatten();
    if let Some((source, reviewed)) = row
        && telegram_aliases(tx, id, &source, reviewed.as_deref())?.len() < MAX_TELEGRAM_ALIASES
    {
        tx.execute(
            "INSERT INTO vacancy_intake_key(kind,value,vacancy_id) VALUES ('telegram',?1,?2)",
            params![url, id],
        )?;
    }
    Ok(())
}

fn find_duplicate_normalized(
    conn: &Connection,
    identity: &Draft,
    reviewed: &Draft,
) -> Result<Option<i64>> {
    let exact = if identity.url.is_empty() {
        conn.query_row(
            "SELECT vacancy_id FROM vacancy_intake
             WHERE url='' AND title=?1 AND company=?2 AND skills=?3 AND description=?4",
            params![
                identity.title,
                identity.company,
                serde_json::to_string(&identity.skills)?,
                identity.description
            ],
            |r| r.get(0),
        )
    } else {
        conn.query_row(
            "SELECT vacancy_id FROM vacancy_intake WHERE url<>'' AND url=?1",
            [&identity.url],
            |r| r.get(0),
        )
    }
    .optional()?;
    if exact.is_some() {
        return Ok(exact);
    }

    if !identity.url.is_empty() || !reviewed.url.is_empty() {
        let by_link = conn
            .query_row(
                "SELECT vacancy_id FROM (
                   SELECT vacancy_id FROM vacancy_intake WHERE url<>'' AND url IN (?1, ?2)
                   UNION ALL
                   SELECT vacancy_id FROM vacancy_intake WHERE reviewed_url<>'' AND reviewed_url IN (?1, ?2)
                 ) ORDER BY vacancy_id LIMIT 1",
                params![identity.url, reviewed.url],
                |r| r.get(0),
            )
            .optional()?;
        if by_link.is_some() {
            return Ok(by_link);
        }
    }
    let urls = [
        Some(&identity.url),
        (identity.url != reviewed.url).then_some(&reviewed.url),
    ];
    let mut link_keys = conn.prepare_cached(
        "SELECT vacancy_id FROM vacancy_intake_key
         WHERE kind='telegram' AND value=?1 ORDER BY vacancy_id LIMIT 1",
    )?;
    for url in urls
        .into_iter()
        .flatten()
        .filter_map(|url| canonical_telegram_post(url))
    {
        if let Some(id) = link_keys.query_row([url], |r| r.get(0)).optional()? {
            return Ok(Some(id));
        }
    }

    // Compare original, reviewed and catalog snapshots before the looser Telegram fallback.
    for draft in [Some(identity), (identity != reviewed).then_some(reviewed)]
        .into_iter()
        .flatten()
    {
        if let Some(id) = super::catalog::matching_posting(conn, draft)? {
            return Ok(Some(id));
        }
    }
    let candidates = [
        Some(identity),
        (identity.description != reviewed.description || identity.company != reviewed.company)
            .then_some(reviewed),
    ];
    let mut by_description = conn.prepare_cached(
        "SELECT i.vacancy_id, i.company, v.company, i.description, i.reviewed_description, i.url
         FROM vacancy_intake_key k
         JOIN vacancy_intake i ON i.vacancy_id=k.vacancy_id
         JOIN vacancy v ON v.id=i.vacancy_id
         WHERE k.kind='description' AND k.value=?1 ORDER BY k.vacancy_id",
    )?;
    for draft in candidates.into_iter().flatten() {
        let Some(text) = description_identity(&draft.description) else {
            continue;
        };
        let company = normalized_words(&draft.company);
        let mut rows = by_description.query([description_prefix(&text)])?;
        while let Some(row) = rows.next()? {
            // Telegram extracts a headline from free text. Other sites provide
            // a job title, so their shared boilerplate alone is insufficient.
            let previous_url: String = row.get(5)?;
            let telegram = [
                canonical_telegram_post(&draft.url),
                canonical_telegram_post(&previous_url),
            ];
            if telegram.iter().all(Option::is_none)
                || telegram.iter().flatten().any(|url| url.contains("?n="))
            {
                continue;
            }
            if matches_description(row, &company, &text)? {
                return Ok(Some(row.get(0)?));
            }
        }
    }
    Ok(None)
}

#[derive(Serialize)]
pub(crate) struct Source {
    pub description: String,
    pub url: String,
    pub analysis: Option<String>,
}

pub(crate) fn source(conn: &Connection, id: i64) -> Result<Option<Source>> {
    Ok(conn
        .query_row(
            "SELECT COALESCE(reviewed_description, description), COALESCE(reviewed_url, url), analysis
             FROM vacancy_intake WHERE vacancy_id=?1",
            [id],
            |row| {
                Ok(Source {
                    description: row.get(0)?,
                    url: row.get(1)?,
                    analysis: row.get(2)?,
                })
            },
        )
        .optional()?)
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Entry {
    pub(super) vacancy_id: i64,
    draft: Draft,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reviewed_description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reviewed_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    analysis: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    telegram_aliases: Vec<String>,
}

impl Entry {
    fn insert(&self, tx: &Transaction<'_>) -> Result<()> {
        let d = &self.draft;
        tx.execute(
            "INSERT INTO vacancy_intake(vacancy_id,title,company,skills,description,url,reviewed_description,reviewed_url,analysis)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            params![
                self.vacancy_id,
                d.title,
                d.company,
                serde_json::to_string(&d.skills)?,
                d.description,
                d.url,
                self.reviewed_description,
                self.reviewed_url,
                self.analysis
            ],
        )?;
        insert_dedup_keys(
            tx,
            self.vacancy_id,
            [&d.url, self.reviewed_url.as_deref().unwrap_or("")],
            [
                &d.description,
                self.reviewed_description.as_deref().unwrap_or(""),
            ],
            &self.telegram_aliases,
        )?;
        super::catalog::reindex(tx, self.vacancy_id)
    }
}

#[derive(Default)]
pub(crate) struct Review<'a> {
    pub original: Option<&'a Draft>,
    pub analysis: Option<&'a str>,
    pub requirements: Option<&'a Requirements>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Imported {
    pub id: i64,
    pub existing: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub description_updated: bool,
}

#[cfg(test)]
pub(crate) fn save(conn: &mut Connection, draft: &Draft) -> Result<Imported> {
    save_review(conn, draft, Review::default())
}

pub(crate) fn save_review(
    conn: &mut Connection,
    draft: &Draft,
    review: Review<'_>,
) -> Result<Imported> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let url = review.original.unwrap_or(draft).url.trim();
    let imported = save_review_in_transaction(&tx, draft, review)?;
    if crate::linkedin::is_canonical_posting(url)
        && tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM linkedin_search_post WHERE url=?1)",
            [url],
            |row| row.get(0),
        )?
    {
        super::vacancy_inbox::mark_scheduled(
            &tx,
            imported.id,
            super::scheduled_sources::Provider::Linkedin,
            url,
        )?;
    }
    tx.commit()?;
    Ok(imported)
}

// Keep the original Telegram snapshot, all local edits and the existing analysis.
// An async request can arrive after a different description has been saved.
pub(crate) fn append_telegram_details(
    tx: &Transaction<'_>,
    id: i64,
    description: &str,
) -> Result<bool> {
    use crate::telegram::details;
    let Some(current) = source(tx, id)? else {
        return Ok(false);
    };
    let url = current.url;
    if canonical_telegram_post(&url).is_none() || details::has_details(&current.description) {
        return Ok(false);
    }
    let post = details::post_text(description);
    let same = post == current.description;
    // Older versions lost a URL behind “Подробнее”. Restore it only when
    // everything the user previously saw is unchanged.
    let recovered = !same
        && details::visible_text(post) == current.description
        && details::posting_key(post).is_some();
    if !(recovered || same && details::has_details(description)) {
        return Ok(false);
    }
    tx.execute(
        "UPDATE vacancy_intake SET reviewed_description=NULLIF(?2,description) WHERE vacancy_id=?1",
        params![id, description],
    )?;
    insert_dedup_keys(tx, id, [&url, ""], [description, ""], &[])?;
    super::catalog::reindex(tx, id)?;
    Ok(true)
}

pub(super) fn fill_linked_description(
    tx: &Transaction<'_>,
    id: i64,
    listing: &Draft,
) -> Result<bool> {
    use crate::{catalog_identity, telegram::details};
    if listing.description.trim().is_empty() {
        return Ok(false);
    }
    if let Some(url) = canonical_telegram_post(&listing.url) {
        if !details::has_details(&listing.description)
            && !listing.description.contains(" ⟨https://")
        {
            return Ok(false);
        }
        if source(tx, id)?.and_then(|s| canonical_telegram_post(&s.url)) != Some(url) {
            return Ok(false);
        }
        return append_telegram_details(tx, id, &listing.description);
    }
    let Some(key) =
        catalog_identity::url_key(&listing.url).filter(|key| catalog_identity::stable_id(key))
    else {
        return Ok(false);
    };
    let Some(post) = source(tx, id)? else {
        return Ok(false);
    };
    if details::has_details(&post.description)
        || catalog_identity::telegram_link(Some(&post.url), &post.description) != Some(key)
        || !details::matches_post(&post.description, listing)
    {
        return Ok(false);
    }
    append_telegram_details(tx, id, &details::with_details(&post.description, listing))
}

pub(super) fn attach_queued_board(tx: &Transaction<'_>, id: i64, key: &str) -> Result<()> {
    // The board may already be queued. Only a real observation contributes
    // another publication, never the mere presence of a URL in a post.
    let queued = tx
        .query_row(
            "SELECT p.draft FROM vacancy_search s CROSS JOIN vacancy_search_post p
             WHERE p.search_id=s.id AND p.url=?1 AND p.draft IS NOT NULL LIMIT 1",
            [key],
            |row| row.get::<_, String>(0),
        )
        .optional()?;
    if let Some(json) = queued {
        let listing = super::vacancy_searches::queued_draft(&json)?;
        super::publications::record(tx, id, Some(key), listing.published_at.as_deref(), None)?;
        super::vacancy_searches::record_pending_days(tx, id, key)?;
        fill_linked_description(tx, id, &listing)?;
    }
    Ok(())
}

pub(super) fn save_review_in_transaction(
    tx: &Transaction<'_>,
    draft: &Draft,
    review: Review<'_>,
) -> Result<Imported> {
    let normalized = draft.normalized()?;
    if normalized.title.is_empty() {
        return Err("Введите название вакансии. / Enter a vacancy title.".into());
    }
    let original = review.original.map(Draft::normalized).transpose()?;
    let identity = original.as_ref().unwrap_or(&normalized);
    if !identity.has_source() {
        return Err("Нет исходного объявления. / Missing source posting.".into());
    }
    // A pasted description can acquire its first link during review. Use
    // that link on first save so reimporting it does not create a second event.
    let source = if identity.url.is_empty() {
        &normalized
    } else {
        identity
    };
    let linked = crate::catalog_identity::telegram_link(Some(&source.url), &source.description);
    let record_source = |id| -> Result<()> {
        super::publications::record(
            tx,
            id,
            Some(&source.url),
            source
                .published_at
                .as_deref()
                .or(normalized.published_at.as_deref()),
            None,
        )?;
        super::vacancy_searches::record_pending_days(tx, id, &source.url)?;
        super::telegram_channels::resolve_import(tx, id, source)
    };
    if let Some(id) = find_duplicate_normalized(tx, identity, &normalized)? {
        let mut description_updated = fill_linked_description(tx, id, &normalized)?;
        if identity.url == normalized.url
            && !normalized.description.is_empty()
            && crate::linkedin::is_canonical_posting(&identity.url)
        {
            let description = if identity.description.is_empty() {
                &normalized.description
            } else {
                &identity.description
            };
            let reviewed_description =
                (description != &normalized.description).then_some(normalized.description.as_str());
            let filled_linkedin = tx.execute(
                "UPDATE vacancy_intake SET description=?3, reviewed_description=?4, analysis=?5
                 WHERE vacancy_id=?1 AND url=?2 AND description='' AND COALESCE(reviewed_description,'')=''",
                params![
                    id,
                    identity.url,
                    description,
                    reviewed_description,
                    normalized_analysis(review.analysis)?
                ],
            )? != 0;
            if filled_linkedin {
                description_updated = true;
                super::catalog::reindex(tx, id)?;
                if let Some(details) = &draft.metadata {
                    fit::fill_vacancy_location(tx, id, details)?;
                }
                insert_dedup_keys(
                    tx,
                    id,
                    [&identity.url, &normalized.url],
                    [description, &normalized.description],
                    &[],
                )?;
            }
        }
        remember_duplicate_link(tx, id, source)?;
        record_source(id)?;
        return Ok(Imported {
            id,
            existing: true,
            description_updated,
        });
    }
    let job = Job {
        id: None,
        title: draft.title.clone(),
        company: draft.company.clone(),
        skills: draft.skills.clone(),
    };
    let id = write_job(tx, &job, true)?;
    record_source(id)?;
    if draft.metadata.is_some() || review.requirements.is_some() {
        fit::save_vacancy_details(
            tx,
            id,
            draft.metadata.as_ref().unwrap_or(&Metadata::default()),
            review.requirements,
        )?;
    }
    Entry {
        vacancy_id: id,
        reviewed_description: (identity.description != normalized.description)
            .then(|| normalized.description.clone()),
        reviewed_url: (identity.url != normalized.url).then(|| normalized.url.clone()),
        draft: original.unwrap_or(normalized),
        analysis: normalized_analysis(review.analysis)?.map(str::to_owned),
        telegram_aliases: Vec::new(),
    }
    .insert(tx)?;
    if let Some(key) = linked {
        attach_queued_board(tx, id, &key)?;
    }
    Ok(Imported {
        id,
        existing: false,
        description_updated: false,
    })
}

pub(super) fn snapshot(tx: &Transaction<'_>) -> Result<Vec<Entry>> {
    let mut stmt = tx.prepare(
        "SELECT vacancy_id,title,company,skills,description,url,reviewed_description,reviewed_url,analysis
         FROM vacancy_intake ORDER BY vacancy_id",
    )?;
    let mut rows = stmt.query([])?;
    let mut entries = Vec::new();
    while let Some(row) = rows.next()? {
        let id = row.get(0)?;
        let url: String = row.get(5)?;
        let reviewed_url: Option<String> = row.get(7)?;
        entries.push(Entry {
            vacancy_id: id,
            telegram_aliases: telegram_aliases(tx, id, &url, reviewed_url.as_deref())?,
            draft: Draft {
                title: row.get(1)?,
                company: row.get(2)?,
                skills: serde_json::from_str(&row.get::<_, String>(3)?)?,
                description: row.get(4)?,
                url,
                application_url: None,
                published_at: None,
                metadata: None,
            },
            reviewed_description: row.get(6)?,
            reviewed_url,
            analysis: row.get(8)?,
        });
    }
    Ok(entries)
}

pub(super) fn validate(
    entries: &[Entry],
    vacancies: &HashSet<i64>,
    allow_telegram_aliases: bool,
) -> Result<()> {
    let mut ids = HashSet::new();
    let mut urls = HashSet::new();
    let mut blocks = HashSet::new();
    // Older data may contain several source URLs for one canonical post. Preserve
    // each source, and reserve those keys before validating any learned aliases.
    let mut telegram_keys: HashSet<String> = entries
        .iter()
        .flat_map(|entry| {
            [&entry.draft.url]
                .into_iter()
                .chain(entry.reviewed_url.iter())
        })
        .filter_map(|url| canonical_telegram_post(url))
        .collect();
    for entry in entries {
        let draft = &entry.draft;
        if !vacancies.contains(&entry.vacancy_id)
            || !ids.insert(entry.vacancy_id)
            || !draft.has_source()
            || draft.normalized()? != *draft
            || normalized_analysis(entry.analysis.as_deref())? != entry.analysis.as_deref()
            || entry
                .reviewed_description
                .as_ref()
                .is_some_and(|description| {
                    description.trim() != description || *description == draft.description
                })
            || entry
                .reviewed_url
                .as_ref()
                .is_some_and(|url| url == &draft.url)
        {
            return Err(
                "Некорректный источник вакансии. / Invalid imported vacancy source.".into(),
            );
        }
        if draft.url.is_empty()
            && !blocks.insert((
                &draft.title,
                &draft.company,
                &draft.skills,
                &draft.description,
            ))
        {
            return Err(
                "Дублирующийся источник вакансии. / Duplicate imported vacancy source.".into(),
            );
        }
        for url in [&draft.url].into_iter().chain(entry.reviewed_url.iter()) {
            if normalized_url(url)? != *url || (!url.is_empty() && !urls.insert(url)) {
                return Err(
                    "Недопустимый или повторяющийся URL. / Invalid or duplicate URL.".into(),
                );
            }
        }
        if (!allow_telegram_aliases && !entry.telegram_aliases.is_empty())
            || entry.telegram_aliases.len() > MAX_TELEGRAM_ALIASES
        {
            return Err(INVALID_TELEGRAM_ALIAS.into());
        }
        for alias in &entry.telegram_aliases {
            if canonical_telegram_post(alias).as_deref() != Some(alias)
                || !telegram_keys.insert(alias.clone())
            {
                return Err(INVALID_TELEGRAM_ALIAS.into());
            }
        }
    }
    Ok(())
}

pub(super) fn restore(tx: &Transaction<'_>, entries: &[Entry]) -> Result<()> {
    for entry in entries {
        entry.insert(tx)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
