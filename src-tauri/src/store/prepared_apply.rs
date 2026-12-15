//! The shortlist and the final click share a single eligibility check.
use super::{Result, documents, vacancy_cards};
use reqwest::Url;
use rusqlite::{Connection, Transaction, TransactionBehavior};
use serde::Serialize;
use std::collections::HashMap;

const STALE: &str = "Вакансия изменилась или отклик уже обработан. Обновите подборку. / The posting changed or was already handled. Refresh the shortlist.";

#[derive(Serialize)]
pub(crate) struct Candidate {
    #[serde(flatten)]
    card: vacancy_cards::Card,
    url: String,
}

#[derive(Serialize)]
pub(crate) struct Shortlist {
    revision: String,
    pub(super) cards: Vec<Candidate>,
}

fn destination(raw: &str) -> Option<String> {
    let url = Url::parse(raw).ok()?;
    let host = url.domain()?;
    if url.scheme() != "https"
        || !host.contains('.')
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
        || raw.chars().any(char::is_control)
        || raw.len() > 4096
    {
        return None;
    }
    if (host == "hh.ru" || host.ends_with(".hh.ru"))
        && let Some(number) = url.path().trim_end_matches('/').strip_prefix("/vacancy/")
        && number.bytes().all(|b| b.is_ascii_digit())
        && let Ok(id) = number.parse::<u64>()
        && id > 0
    {
        return Some(format!(
            "https://hh.ru/applicant/vacancy_response?vacancyId={id}"
        ));
    }
    Some(url.into())
}

// A manual or catalog import may use a regional host or tracking parameters.
// Honor a user action on that copy before an automatic sender reserves the URL.
pub(super) fn tracker_blocks_source(conn: &Connection, url: &str) -> Result<bool> {
    let Some(key) = crate::catalog_identity::url_key(url) else {
        return Ok(false);
    };
    Ok(conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM vacancy_exchange_key k
         WHERE k.kind='url' AND k.value=?1 AND (
          EXISTS(SELECT 1 FROM application WHERE vacancy_id=k.vacancy_id AND status<>'planned')
          OR EXISTS(SELECT 1 FROM application_event WHERE vacancy_id=k.vacancy_id AND status<>'planned')
          OR EXISTS(SELECT 1 FROM document_version WHERE vacancy_id=k.vacancy_id AND sent_at IS NOT NULL)
          OR EXISTS(SELECT 1 FROM vacancy_inbox WHERE vacancy_id=k.vacancy_id AND status='hidden')))",
        [key], |row| row.get(0),
    )?)
}

fn revision(conn: &Connection) -> Result<String> {
    Ok(
        conn.query_row("SELECT revision FROM collection_restore_state", [], |row| {
            row.get(0)
        })?,
    )
}

fn eligible(tx: &Transaction<'_>, id: Option<i64>) -> Result<Vec<Candidate>> {
    // Also check an original URL after the applicant edited the posting, and
    // any Telegram aliases collected when the same vacancy was reposted.
    let mut query = tx.prepare(
        "WITH reserved(url) AS (
            SELECT hh_url FROM external_apply_job WHERE status IN ('sent','pending','uncertain')
            UNION SELECT destination FROM external_apply_job WHERE status IN ('sent','pending','uncertain')
            UNION SELECT post_url FROM telegram_apply_job WHERE status IN ('sent','pending','uncertain')
         ), blocked(id) AS (
            SELECT vacancy_id FROM vacancy_exchange_key WHERE kind='url' AND value IN reserved
            UNION SELECT vacancy_id FROM vacancy_intake_key WHERE kind='telegram' AND value IN reserved
            UNION SELECT vacancy_id FROM vacancy_intake WHERE url IN reserved OR reviewed_url IN reserved
            UNION SELECT vacancy_id FROM catalog_vacancy WHERE url IN reserved
         )
         SELECT v.id, coalesce(nullif(coalesce(i.reviewed_url,i.url),''),
            (SELECT c.url FROM catalog_vacancy c WHERE c.vacancy_id=v.id AND c.url<>''
             ORDER BY trim(c.description)='', c.site LIMIT 1), '')
         FROM vacancy v LEFT JOIN vacancy_intake i ON i.vacancy_id=v.id
         WHERE (?1 IS NULL OR v.id=?1) AND v.id NOT IN blocked
           AND NOT EXISTS(SELECT 1 FROM vacancy_inbox WHERE vacancy_id=v.id AND status='hidden')
           AND NOT EXISTS(SELECT 1 FROM application WHERE vacancy_id=v.id AND status='closed')",
    )?;
    let mut urls = query
        .query_map([id], |r| {
            let raw: String = r.get(1)?;
            Ok((r.get::<_, i64>(0)?, destination(&raw).unwrap_or_default()))
        })?
        .collect::<rusqlite::Result<HashMap<_, _>>>()?;
    Ok(vacancy_cards::list_in_connection(tx, id)?
        .into_iter()
        .filter(|card| !card.applied)
        .filter_map(|card| urls.remove(&card.id).map(|url| Candidate { card, url }))
        .collect())
}

pub(crate) fn candidates(conn: &mut Connection) -> Result<Shortlist> {
    let tx = conn.transaction()?;
    let result = Shortlist {
        revision: revision(&tx)?,
        cards: eligible(&tx, None)?,
    };
    tx.commit()?;
    Ok(result)
}

#[derive(Default, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Sources {
    pub case_ids: Vec<i64>,
    pub letter_case_ids: Vec<i64>,
}

pub(crate) struct Request {
    pub sources: Sources,
    pub id: i64,
    pub url: String,
    pub revision: String,
    pub resume: String,
    pub letter: String,
}

pub(crate) fn apply(
    conn: &mut Connection,
    request: &Request,
    open: impl FnOnce(&str) -> Result<()>,
) -> Result<()> {
    if request.resume.trim().is_empty() || request.letter.trim().is_empty() {
        return Err("Заполните резюме и письмо. / Complete both the résumé and the letter.".into());
    }
    // Keep the reservation check, snapshots and OS handoff under one writer
    // lock. A failed launch rolls back both documents and the tracker event.
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if revision(&tx)? != request.revision {
        return Err(STALE.into());
    }
    let candidate = eligible(&tx, Some(request.id))?
        .pop()
        .filter(|candidate| !candidate.url.is_empty() && candidate.url == request.url)
        .ok_or(STALE)?;
    documents::record_prepared(
        &tx,
        request.id,
        &request.resume,
        &request.letter,
        &request.sources.case_ids,
        &request.sources.letter_case_ids,
    )?;
    open(&candidate.url)?;
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests;
