//! The shortlist and the final click share a single eligibility check.
use super::{Result, documents, vacancy_cards};
use reqwest::Url;
use rusqlite::{Connection, TransactionBehavior, params};
use serde::Serialize;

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
    total: usize,
    offset: usize,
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

// Include original URLs, reviewed links and Telegram aliases in both the
// shortlist and the final eligibility check under the writer lock.
const BLOCKED: &str =
    "WITH reserved(url) AS (
        SELECT hh_url FROM external_apply_job WHERE status IN ('sent','pending','uncertain')
        UNION SELECT destination FROM external_apply_job WHERE status IN ('sent','pending','uncertain')
        UNION SELECT post_url FROM telegram_apply_job WHERE status IN ('sent','pending','uncertain')
     ), blocked(id) AS (
        SELECT vacancy_id FROM vacancy_exchange_key WHERE kind='url' AND value IN reserved
        UNION SELECT vacancy_id FROM vacancy_intake_key WHERE kind='telegram' AND value IN reserved
        UNION SELECT vacancy_id FROM vacancy_intake WHERE url<>'' AND url IN reserved
        UNION SELECT vacancy_id FROM vacancy_intake WHERE reviewed_url<>'' AND reviewed_url IN reserved
        UNION SELECT vacancy_id FROM catalog_vacancy WHERE url<>'' AND url IN reserved
        UNION SELECT vacancy_id FROM vacancy_inbox WHERE status='hidden'
        UNION SELECT vacancy_id FROM application WHERE status='closed'
        UNION SELECT value FROM json_each(?1)
     )";

fn posting_url(conn: &Connection, id: i64) -> Result<String> {
    let raw: String = conn
        .prepare_cached(
            "SELECT coalesce(nullif(coalesce(i.reviewed_url,i.url),''),
            (SELECT c.url FROM catalog_vacancy c WHERE c.vacancy_id=v.id AND c.url<>''
             ORDER BY trim(c.description)='', c.site LIMIT 1), '')
         FROM vacancy v LEFT JOIN vacancy_intake i ON i.vacancy_id=v.id WHERE v.id=?1",
        )?
        .query_row([id], |row| row.get(0))?;
    Ok(destination(&raw).unwrap_or_default())
}

const PAGE_SIZE: usize = 20;

pub(crate) fn candidate_page(
    conn: &mut Connection,
    offset: usize,
    focus_id: Option<i64>,
    initial_id: Option<i64>,
) -> Result<Shortlist> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    vacancy_cards::fill_ratings(&tx)?;
    let applied = vacancy_cards::applied_ids(&tx, None)?;
    // Rank only IDs. A deep link may surface one archived vacancy, but cannot
    // bypass any eligibility check. Never fetch descriptions for other pages.
    let mut page = tx.prepare(&format!(
        "{BLOCKED}, ranked AS (
            SELECT vacancy_id, row_number() OVER (
                ORDER BY score DESC, covered_skills DESC, vacancy_id DESC
            ) - 1 AS position
            FROM vacancy_rating
            WHERE vacancy_id NOT IN blocked
              AND (vacancy_id=?5 OR vacancy_id NOT IN (SELECT vacancy_id FROM archived_vacancy))
         ), bounds AS (
            SELECT count(*) AS total,
                min(coalesce(max(position) FILTER(WHERE vacancy_id=?2),?3),count(*)-1)/?4*?4 AS start
            FROM ranked
         )
         SELECT vacancy_id,start,total FROM ranked,bounds
         WHERE position BETWEEN start AND start+?4-1 ORDER BY position"
    ))?;
    let mut rows = page.query(params![
        serde_json::to_string(&applied)?,
        focus_id,
        i64::try_from(offset).unwrap_or(i64::MAX),
        PAGE_SIZE,
        initial_id
    ])?;
    let (mut ids, mut offset, mut total) = (Vec::new(), 0, 0);
    while let Some(row) = rows.next()? {
        ids.push(row.get(0)?);
        offset = row.get(1)?;
        total = row.get(2)?;
    }
    drop(rows);
    drop(page);
    let mut cards = Vec::with_capacity(ids.len());
    for card in vacancy_cards::page_cards_with_status(&tx, &ids, &applied)? {
        let url = posting_url(&tx, card.id)?;
        cards.push(Candidate { card, url });
    }
    let result = Shortlist {
        revision: revision(&tx)?,
        cards,
        offset,
        total,
    };
    tx.commit()?;
    Ok(result)
}

#[cfg(test)]
pub(crate) fn candidates(conn: &mut Connection) -> Result<Shortlist> {
    candidate_page(conn, 0, None, None)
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
    let applied = serde_json::to_string(&vacancy_cards::applied_ids(&tx, Some(request.id))?)?;
    let eligible: bool = tx.query_row(
        &format!(
            "{BLOCKED} SELECT EXISTS(SELECT 1 FROM vacancy WHERE id=?2 AND id NOT IN blocked)"
        ),
        params![applied, request.id],
        |row| row.get(0),
    )?;
    if !eligible || request.url.is_empty() || posting_url(&tx, request.id)? != request.url {
        return Err(STALE.into());
    }
    documents::record_prepared(
        &tx,
        request.id,
        &request.resume,
        &request.letter,
        &request.sources.case_ids,
        &request.sources.letter_case_ids,
    )?;
    open(&request.url)?;
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests;
