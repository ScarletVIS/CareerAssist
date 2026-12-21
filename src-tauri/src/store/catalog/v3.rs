//! Atomic mapping between a public v3 snapshot and the local collection.
use super::super::{fit, read_jobs};
use super::{Imported, Job, Result, Snapshot, finish_import, normalized_site, write_job};
use crate::catalog_v3::{
    card::{Card, Details, Language},
    public_link,
};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};

fn confirmed_day(tx: &Transaction<'_>, id: i64, raw: &str) -> Result<Option<String>> {
    // Include only the source's confirmed day. Discovery dates can disclose user activity.
    let key = crate::catalog_identity::url_key(raw).ok_or("missing key")?;
    Ok(tx.query_row(
        "SELECT MAX(day) FROM vacancy_publication
         WHERE vacancy_id=?1 AND confirmed=1 AND source=?2",
        params![id, key],
        |r| r.get(0),
    )?)
}

// Consent to automatic exchange covers only an unchanged source posting.
// The fit_vacancy editor has no immutable source snapshot, so even seemingly
// public details such as a city must stay in the manual preview.
pub(crate) fn automatic_snapshot(tx: &Transaction<'_>, id: i64) -> Result<Option<Card>> {
    let mut query = tx.prepare_cached(
        "SELECT i.url, i.title, i.company, i.description, i.skills
         FROM vacancy_intake i JOIN vacancy v ON v.id=i.vacancy_id
         WHERE i.vacancy_id=?1 AND i.title=v.title AND i.company=v.company
           AND i.reviewed_url IS NULL AND i.reviewed_description IS NULL",
    )?;
    let mut rows = query.query([id])?;
    let Some(row) = rows.next()? else {
        return Ok(None);
    };
    let raw: String = row.get(0)?;
    let Some((source, url)) = public_link(&raw) else {
        return Ok(None);
    };
    // Draft::normalized stores sorted, unique, lowercase labels. Compare the
    // same keys, never the user's preferred spelling in the skill directory.
    let skills: Vec<String> = serde_json::from_str(&row.get::<_, String>(4)?)?;
    let current = tx
        .prepare_cached(
            "SELECT s.normalized FROM vacancy_skill vs JOIN skill s ON s.id=vs.skill_id
         WHERE vs.vacancy_id=?1 ORDER BY s.normalized",
        )?
        .query_map([id], |r| r.get(0))?
        .collect::<rusqlite::Result<Vec<String>>>()?;
    if current != skills {
        return Ok(None);
    }
    Ok(Some(Card {
        source: source.to_owned(),
        url,
        title: row.get(1)?,
        company: row.get(2)?,
        description: row.get(3)?,
        skills,
        published_at: confirmed_day(tx, id, &raw)?,
        details: Details::default(),
    }))
}

pub(crate) fn snapshot(tx: &Transaction<'_>, id: i64) -> Result<Card> {
    // A replacement URL must never turn an unsupported origin into a public one.
    let (raw, reviewed, description): (String, String, String) = tx.query_row(
        "SELECT url, COALESCE(reviewed_url,url), COALESCE(reviewed_description,description)
         FROM vacancy_intake WHERE vacancy_id=?1",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let link = public_link(&raw).ok_or("unsupported source")?;
    if public_link(&reviewed).as_ref() != Some(&link) {
        return Err("source changed".into());
    }
    let (source, url) = link;
    let job = read_jobs(tx, Some(id))?.pop().ok_or("missing job")?;
    let published_at = confirmed_day(tx, id, &raw)?;
    let (conditions, employment_type): (String, Option<String>) = tx
        .query_row(
            "SELECT conditions, employment_type FROM fit_vacancy WHERE vacancy_id=?1",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?
        .unwrap_or_else(|| ("{}".to_owned(), None));
    let c: fit::Conditions = serde_json::from_str(&conditions)?;
    Ok(Card {
        source: source.to_owned(),
        url,
        title: job.title,
        company: job.company,
        description,
        skills: job.skills,
        published_at,
        details: Details {
            location: c.location,
            work_format: c.work_format,
            employment_type,
            remote_scope: serde_json::from_value(serde_json::to_value(c.remote_scope)?)?,
            salary_min: c.salary_min,
            salary: c.salary,
            salary_net: c.salary_net,
            salary_basis_unknown: c.salary_basis_unknown,
            currency: c.currency,
            period: c.period,
            months: c.months,
            seniority: c.seniority,
            languages: c
                .languages
                .into_iter()
                .map(|lang| Language {
                    code: lang.code,
                    level: lang.level,
                })
                .collect(),
        },
    })
}

fn save_details(tx: &Transaction<'_>, id: i64, card: &Card) -> Result<()> {
    let d = &card.details;
    // The UI already displays catalog_vacancy.description. Leave the editable
    // description empty for the user's own summary.
    let details = fit::VacancyDetails {
        description: String::new(),
        location: d.location.clone(),
        work_format: d.work_format.clone(),
        employment_type: d.employment_type.clone(),
        remote_scope: serde_json::from_value(serde_json::to_value(&d.remote_scope)?)?,
        salary_min: d.salary_min,
        salary: d.salary,
        salary_net: d.salary_net,
        salary_basis_unknown: d.salary_basis_unknown,
        currency: d.currency.clone(),
        period: d.period.clone(),
    };
    let requirements = fit::Requirements {
        months: d.months,
        seniority: d.seniority.clone(),
        languages: serde_json::from_value(serde_json::to_value(&d.languages)?)?,
    };
    fit::save_vacancy_details(tx, id, &details, Some(&requirements))
}

// These identity conflicts cannot be resolved by replaying a changes page.
// Only this error can be skipped. SQLite and collection failures must retry.
#[derive(Debug)]
pub(crate) enum ImportConflict {
    ReusedId,
    AmbiguousUrl,
}

impl std::fmt::Display for ImportConflict {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::ReusedId => "catalog id was reused",
            Self::AmbiguousUrl => "ambiguous local vacancy",
        })
    }
}
impl std::error::Error for ImportConflict {}

fn find(tx: &Transaction<'_>, site: &str, remote: i64, card: &Card) -> Result<Option<i64>> {
    let previous: Option<(i64, Option<String>)> = tx
        .query_row(
            "SELECT vacancy_id,url FROM catalog_vacancy WHERE site=?1 AND remote_id=?2",
            params![site, remote],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    if let Some((id, url)) = previous {
        // The same pilot port can be reused after its temporary database resets.
        if !url
            .as_deref()
            .and_then(public_link)
            .is_some_and(|(_, u)| u == card.url)
        {
            return Err(ImportConflict::ReusedId.into());
        }
        return Ok(Some(id));
    }
    // Stable posting URLs are authoritative. Don't infer a match from similar text.
    let suffix = card.url.rsplit_once('/').ok_or("missing posting id")?.1;
    let mut stmt = tx.prepare(
        "SELECT vacancy_id,value FROM vacancy_exchange_key WHERE kind='url' AND value LIKE ?1
         UNION SELECT vacancy_id,source FROM vacancy_publication WHERE source LIKE ?1",
    )?;
    let mut rows = stmt.query([format!("%/{suffix}%")])?;
    let mut found = None;
    while let Some(row) = rows.next()? {
        let raw: String = row.get(1)?;
        if public_link(&raw).is_some_and(|(_, url)| url == card.url) {
            let id = row.get(0)?;
            if found.is_some_and(|existing| existing != id) {
                return Err(ImportConflict::AmbiguousUrl.into());
            }
            found = Some(id);
        }
    }
    Ok(found)
}

pub(crate) fn import(
    conn: &mut Connection,
    site: &str,
    remote: i64,
    card: Card,
    revision: &str,
) -> Result<Imported> {
    let site = normalized_site(site)?;
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if crate::browser_profiles::revision(&tx)? != revision || !card.valid() {
        return Err("stale or invalid card".into());
    }
    let existing = find(&tx, &site, remote, &card)?;
    let id = if let Some(id) = existing {
        // A v3 binding would disable the v2 review/retry controls. Keep an
        // unresolved publication attached only to the original collection.
        if tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM publication_pending WHERE vacancy_id=?1)",
            [id],
            |row| row.get::<_, bool>(0),
        )? {
            return Ok(Imported { id, existing: true });
        }
        id
    } else {
        let id = write_job(
            &tx,
            &Job {
                id: None,
                title: card.title.clone(),
                company: card.company.clone(),
                skills: card.skills.clone(),
            },
            true,
        )?;
        save_details(&tx, id, &card)?;
        id
    };
    finish_import(
        &tx,
        site,
        remote,
        id,
        Snapshot {
            description: &card.description,
            url: Some(&card.url),
            published: card.published_at.as_deref(),
        },
    )?;
    tx.commit()?;
    Ok(Imported {
        id,
        existing: existing.is_some(),
    })
}
