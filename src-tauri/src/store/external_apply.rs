//! Local schedule and dispatch ledger. A committed pending row precedes every external POST.
use super::{Result, apply_filters::Filters, intake, scheduled_sources, vacancy_inbox};
use crate::external_apply::destination::employer_url;
use crate::external_form::Outcome;
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Rule {
    pub enabled: bool,
    pub search_id: i64,
    pub resume_id: i64,
    pub origins: Vec<String>,
    pub daily_limit: i64,
    #[serde(default)]
    pub filters: Filters,
    pub letter_provider: Option<crate::ai::Provider>,
}

pub(crate) fn load(conn: &Connection) -> Result<Rule> {
    let (mut rule, origins, filters) = conn.query_row(
        "SELECT enabled AND search_id IS NOT NULL AND resume_id IS NOT NULL,
             COALESCE(search_id,0),COALESCE(resume_id,0),origins,daily_limit,letter_provider,filters
         FROM external_apply_rule WHERE singleton=1",
        [],
        |r| {
            Ok((
                Rule {
                    enabled: r.get(0)?,
                    search_id: r.get(1)?,
                    resume_id: r.get(2)?,
                    origins: vec![],
                    daily_limit: r.get(4)?,
                    letter_provider: r.get(5)?,
                    filters: Filters::default(),
                },
                r.get::<_, String>(3)?,
                r.get::<_, String>(6)?,
            ))
        },
    )?;
    rule.origins = serde_json::from_str(&origins)?;
    rule.filters = serde_json::from_str(&filters)?;
    Ok(rule)
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Contacts {
    pub name: String,
    pub email: String,
}

fn valid_email(email: &str) -> bool {
    let Some((user, host)) = email.split_once('@') else {
        return false;
    };
    email.len() <= 320
        && !user.is_empty()
        && user
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".!#$%&'*+/=?^_`{|}~-".contains(&b))
        && host.contains('.')
        && host.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}

pub(crate) fn contacts(conn: &Connection) -> Result<Option<Contacts>> {
    let profile = super::workspace::get_profile(conn)?;
    let details = profile.details.unwrap_or_default();
    let name = [profile.name.trim(), details.family_name.trim()]
        .join(" ")
        .trim()
        .to_owned();
    let mut emails = details.contacts.iter().filter(|c| c.kind == "email");
    let Some(contact) = emails.clone().find(|c| c.primary).or_else(|| emails.next()) else {
        return Ok(None);
    };
    let email = contact.value.trim();
    if profile.name.trim().is_empty()
        || name.len() > 300
        || name.chars().any(char::is_control)
        || !valid_email(email)
    {
        return Ok(None);
    }
    Ok(Some(Contacts {
        name,
        email: email.to_owned(),
    }))
}

// An existing opt-in must not silently start using a different identity.
pub(super) fn migrate_contacts(tx: &Transaction) -> Result<()> {
    let old = tx
        .query_row(
            "SELECT name,email FROM external_apply_rule WHERE enabled=1",
            [],
            |r| {
                Ok(Contacts {
                    name: r.get(0)?,
                    email: r.get(1)?,
                })
            },
        )
        .optional()?;
    if let Some(old) = old
        && contacts(tx)? != Some(old)
    {
        pause(tx)?;
    }
    Ok(())
}

pub(crate) fn save(conn: &mut Connection, rule: &Rule, reviewed: &Contacts) -> Result<()> {
    if !(1..=200).contains(&rule.daily_limit) || rule.origins.len() > 100 {
        return Err("Проверьте дневной лимит (1–200) и список сайтов (до 100). / Check the daily limit (1–200) and the allowed sites (up to 100).".into());
    }
    rule.filters.validate()?;
    let mut origins = Vec::new();
    for origin in &rule.origins {
        let url = employer_url(origin)
            .filter(|url| url.path() == "/" && url.query().is_none() && !origin.contains('#'))
            .ok_or("Введите HTTPS-адрес сайта работодателя без пути. / Enter an employer HTTPS origin without a path.")?;
        let origin = url.origin().ascii_serialization();
        if !origins.contains(&origin) {
            origins.push(origin);
        }
    }
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if rule.enabled {
        super::apply_provider::validate(&tx, rule.letter_provider)?;
    }
    if rule.enabled && contacts(&tx)?.as_ref() != Some(reviewed) {
        return Err("Контакты изменились. Проверьте имя и почту в профиле и откройте автоотклики заново. / Contact details changed. Check your profile name and email and reopen automatic applications.".into());
    }
    let valid_source: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM vacancy_search WHERE id=?1 AND provider='hh' AND (NOT ?2 OR (enabled=1 AND stopped=0)))",
        params![rule.search_id, rule.enabled],
        |r| r.get(0),
    )?;
    if !valid_source && (rule.enabled || rule.search_id != 0) {
        return Err("Выберите действующий поиск hh.ru. / Select an active hh.ru search.".into());
    }
    let valid_resume: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM document_version WHERE id=? AND vacancy_id IS NULL AND kind='resume')",
        [rule.resume_id],
        |r| r.get(0),
    )?;
    if !valid_resume && (rule.enabled || rule.resume_id != 0) {
        return Err(
            "Выберите сохранённую версию общего резюме. / Select a saved general résumé.".into(),
        );
    }
    // A different search or a new opt-in starts at the next discovery.
    tx.execute(
        "DELETE FROM external_apply_job WHERE status IN ('queued','checking','deferred')
         AND (search_id<>?1 OR NOT ?2 OR NOT (SELECT enabled AND resume_id IS NOT NULL AND search_id IS NOT NULL FROM external_apply_rule))",
        params![rule.search_id, rule.enabled],
    )?;
    tx.execute("UPDATE external_apply_rule SET revision=revision+1,enabled=?1,search_id=NULLIF(?2,0),resume_id=NULLIF(?3,0),
            origins=?4,daily_limit=?5,letter='',letter_provider=?6,filters=?7 WHERE singleton=1",
        params![rule.enabled,rule.search_id,rule.resume_id,serde_json::to_string(&origins)?,rule.daily_limit,rule.letter_provider,serde_json::to_string(&rule.filters)?],
    )?;
    tx.commit()?;
    Ok(())
}

pub(crate) fn user_pause(conn: &mut Connection) -> Result<()> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    pause(&tx)?;
    tx.commit()?;
    Ok(())
}

fn pause(tx: &Transaction) -> Result<()> {
    tx.execute(
        "UPDATE external_apply_rule SET enabled=0,revision=revision+1",
        [],
    )?;
    tx.execute(
        "DELETE FROM external_apply_job WHERE status IN ('queued','checking','deferred')",
        [],
    )?;
    Ok(())
}

pub(super) fn reset_collection(tx: &Transaction) -> Result<()> {
    tx.execute("UPDATE external_apply_rule SET enabled=0,revision=revision+1,search_id=NULL,resume_id=NULL,
                origins='[]',filters='{}',letter='',letter_provider=NULL,daily_limit=5",[])?;
    tx.execute(
        "DELETE FROM external_apply_job WHERE status IN ('queued','checking','deferred')",
        [],
    )?;
    Ok(())
}

pub(crate) struct Work {
    revision: i64,
    pub hh_url: String,
    pub application_url: Option<String>,
    pub rule: Rule,
    pub contacts: Contacts,
    pub resume: String,
    pub draft: intake::Draft,
    attempt: i64,
    collection: String,
}

fn quota_available(conn: &Connection, limit: i64) -> Result<bool> {
    Ok(conn.query_row(
        "SELECT COUNT(*)<?1 FROM external_apply_job WHERE status IN ('sent','uncertain','pending')
        AND attempted_at >= unixepoch('now','localtime','start of day','utc')",
        [limit],
        |r| r.get(0),
    )?)
}

pub(crate) fn next(conn: &mut Connection) -> Result<Option<Work>> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let rule = load(&tx)?;
    if !rule.enabled || !quota_available(&tx, rule.daily_limit)? {
        return Ok(None);
    }
    let live = tx.query_row(
        "SELECT r.revision,d.body,c.revision FROM external_apply_rule r
         JOIN vacancy_search s ON s.id=r.search_id JOIN document_version d ON d.id=r.resume_id
         CROSS JOIN collection_restore_state c WHERE r.enabled=1 AND s.provider='hh' AND s.enabled=1 AND s.stopped=0
           AND d.kind='resume' AND d.vacancy_id IS NULL",
        [],
        |r| Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?)),
    ).optional()?;
    let Some((revision, resume, collection)) = live else {
        return Ok(None);
    };
    // Form inspection and letter generation have a lease. A POST reservation never expires.
    let row = tx.query_row(
        "UPDATE external_apply_job SET status='checking',attempt=attempt+1,next_at=unixepoch()+300,attempted_at=unixepoch(),message=''
         WHERE hh_url=(SELECT hh_url FROM external_apply_job WHERE search_id=?1 AND status IN ('queued','deferred','checking')
             AND next_at<=unixepoch() ORDER BY next_at,rowid LIMIT 1)
         RETURNING hh_url,draft,attempt",
        [rule.search_id],
        |r| Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,i64>(2)?)),
    ).optional()?;
    let Some((hh_url, json, attempt)) = row else {
        return Ok(None);
    };
    let draft: intake::Draft = serde_json::from_str(&json)?;
    if draft.url != hh_url
        || !hh_url
            .strip_prefix("https://hh.ru/vacancy/")
            .is_some_and(|id| {
                id.parse::<u64>()
                    .is_ok_and(|n| n > 0 && n.to_string() == id)
            })
    {
        tx.execute("UPDATE external_apply_job SET status='skipped',message='Некорректная ссылка hh.ru. / Invalid hh.ru job URL.' WHERE hh_url=?", [&hh_url])?;
        tx.commit()?;
        return Ok(None);
    }
    let Some(contacts) = contacts(&tx)? else {
        pause(&tx)?;
        tx.commit()?;
        return Ok(None);
    };
    if let Some(reason) = rule.filters.rejection(&tx, &draft)? {
        tx.execute(
            "UPDATE external_apply_job SET status='skipped',message=?1 WHERE hh_url=?2",
            params![reason, hh_url],
        )?;
        tx.commit()?;
        return Ok(None);
    }
    let application_url = draft.application_url.clone();
    tx.commit()?;
    Ok(Some(Work {
        hh_url,
        contacts,
        application_url,
        revision,
        rule,
        resume,
        draft,
        attempt,
        collection,
    }))
}

fn resolve_check(conn: &Connection, work: &Work, status: &str, message: &str) -> Result<()> {
    conn.execute("UPDATE external_apply_job SET status=?3,message=?4 WHERE hh_url=?1 AND attempt=?2 AND status='checking'
        AND (SELECT revision FROM external_apply_rule)=?5",params![work.hh_url,work.attempt,status,message,work.revision],
    )?;
    Ok(())
}

pub(crate) fn skip(conn: &mut Connection, work: &Work, message: &str) -> Result<()> {
    resolve_check(conn, work, "skipped", message)
}

pub(crate) fn hh_only(conn: &mut Connection, work: &Work, message: &str) -> Result<()> {
    resolve_check(conn, work, "hhOnly", message)
}

pub(crate) fn wait_for_settings(conn: &Connection, work: &Work) -> Result<()> {
    conn.execute("UPDATE external_apply_job SET status='deferred',next_at=unixepoch()+60,
        attempt=attempt-1,message='Ожидает настройки ИИ. / Waiting for AI settings.'
        WHERE hh_url=?1 AND attempt=?2 AND status='checking' AND (SELECT revision FROM external_apply_rule)=?3",
        params![work.hh_url,work.attempt,work.revision])?;
    Ok(())
}

pub(crate) fn defer(conn: &mut Connection, work: &Work, message: &str) -> Result<()> {
    conn.execute("UPDATE external_apply_job SET status=CASE WHEN attempt>=4 THEN 'skipped' ELSE 'deferred' END,
        next_at=unixepoch()+600*attempt,message=?3 WHERE hh_url=?1 AND attempt=?2 AND status='checking'
        AND (SELECT revision FROM external_apply_rule)=?4",params![work.hh_url,work.attempt,message,work.revision],
    )?;
    Ok(())
}

fn local_vacancy(conn: &Connection, work: &Work, destination: &str) -> Result<Option<i64>> {
    let by_url = conn
        .query_row(
            "SELECT vacancy_id FROM vacancy_intake WHERE url=?1 OR reviewed_url=?1 LIMIT 1",
            [destination],
            |r| r.get(0),
        )
        .optional()?;
    if by_url.is_some() {
        return Ok(by_url);
    }
    intake::find_duplicate(conn, &work.draft)
}

pub(crate) fn reserve(conn: &mut Connection, work: &Work, destination: &str) -> Result<bool> {
    check(conn, work, destination, true)
}

pub(crate) fn prepare_letter(
    conn: &mut Connection,
    work: &Work,
    destination: &str,
    vacancy: &intake::Draft,
) -> Result<crate::apply_letter::Candidate> {
    if !check(conn, work, destination, false)? {
        return Err("Application no longer eligible".into());
    }
    crate::apply_letter::Candidate::read(conn, vacancy, work.rule.filters.include_cases)
}

fn check(conn: &mut Connection, work: &Work, destination: &str, reserve: bool) -> Result<bool> {
    let url = employer_url(destination)
        .ok_or("Проверьте адрес формы отклика. / Check the application form URL.")?;
    if !work.rule.origins.is_empty()
        && !work
            .rule
            .origins
            .contains(&url.origin().ascii_serialization())
    {
        return Err(
            "Сайт отсутствует в выбранном списке. / Site is outside the selected origins.".into(),
        );
    }
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let live: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM external_apply_rule r JOIN vacancy_search s ON s.id=r.search_id
         WHERE r.revision=?1 AND r.enabled=1 AND r.resume_id IS NOT NULL AND s.enabled=1 AND s.stopped=0 AND s.provider='hh'
           AND EXISTS(SELECT 1 FROM external_apply_job WHERE hh_url=?2 AND attempt=?3 AND status='checking'))",
        params![work.revision, work.hh_url, work.attempt],
        |r| r.get(0),
    )?;
    if !live || !quota_available(&tx, work.rule.daily_limit)? {
        return Ok(false);
    }
    if contacts(&tx)?.as_ref() != Some(&work.contacts) {
        resolve_check(
            &tx,
            work,
            "skipped",
            "Контакты в профиле изменились. / Profile contacts changed.",
        )?;
        tx.commit()?;
        return Ok(false);
    }
    if let Some(reason) = work.rule.filters.rejection(&tx, &work.draft)? {
        resolve_check(&tx, work, "skipped", &reason)?;
        tx.commit()?;
        return Ok(false);
    }
    let local = intake::find_duplicate(&tx, &work.draft)?;
    let duplicate: bool = tx.query_row(
        "WITH matches(id) AS (
             SELECT vacancy_id FROM vacancy_intake WHERE url=?1 OR reviewed_url=?1
             UNION SELECT ?2
         )
         SELECT EXISTS(SELECT 1 FROM external_apply_job WHERE destination=?1 AND status IN ('sent','uncertain','pending'))
           OR EXISTS(SELECT 1 FROM application WHERE vacancy_id IN matches AND status<>'planned')
           OR EXISTS(SELECT 1 FROM application_event WHERE vacancy_id IN matches AND status<>'planned')
           OR EXISTS(SELECT 1 FROM document_version WHERE vacancy_id IN matches AND sent_at IS NOT NULL)
           OR EXISTS(SELECT 1 FROM vacancy_inbox WHERE vacancy_id IN matches AND status='hidden')
           OR NOT EXISTS(SELECT 1 FROM vacancy_search_post WHERE search_id=?3 AND url=?4 AND (draft IS NOT NULL OR ?2 IS NOT NULL))",
        params![url.as_str(),local, work.rule.search_id, work.hh_url],
        |r| r.get(0),
    )?;
    let changed = if duplicate
        || super::workspace::tracker_blocks_source(&tx, &work.hh_url)?
        || super::workspace::tracker_blocks_source(&tx, url.as_str())?
    {
        tx.execute("UPDATE external_apply_job SET status='skipped',message='Уже обработана или скрыта. / Already handled or hidden.'
                    WHERE status='checking' AND attempt=?1 AND hh_url=?2",
            params![work.attempt,work.hh_url],
        )?;
        false
    } else if !reserve {
        true
    } else {
        tx.execute("UPDATE external_apply_job SET status='pending',attempted_at=unixepoch(),destination=?3,message=''
            WHERE hh_url=?1 AND status='checking' AND attempt=?2",
            params![work.hh_url,work.attempt,url.as_str()],
        )? == 1
    };
    tx.commit()?;
    Ok(changed)
}

fn record_sent(tx: &Transaction, work: &Work, destination: &str) -> Result<()> {
    let vacancy_id = match local_vacancy(tx, work, destination)? {
        Some(id) => id,
        None => intake::save_review_in_transaction(tx, &work.draft, intake::Review::default())?.id,
    };
    vacancy_inbox::mark_scheduled(
        tx,
        vacancy_id,
        scheduled_sources::Provider::Hh,
        &work.hh_url,
    )?;
    super::documents::record_sent_resume(tx, vacancy_id, work.rule.resume_id, &work.resume)
}

pub(crate) fn finish(conn: &mut Connection, work: &Work, outcome: &Outcome) -> Result<()> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let (status, message) = match outcome {
        Outcome::Sent => ("sent", ""),
        Outcome::Skipped(message) => ("skipped", message.as_str()),
        Outcome::Uncertain(message) => ("uncertain", message.as_str()),
    };
    let target = tx
        .query_row(
            "UPDATE external_apply_job SET status=?3,message=?4
        WHERE hh_url=?1 AND attempt=?2 AND status='pending' RETURNING destination",
            params![work.hh_url, work.attempt, status, message],
            |r| r.get::<_, String>(0),
        )
        .optional()?;
    if let Some(target) = target
        && matches!(outcome, Outcome::Sent)
        && tx.query_row(
            "SELECT revision=? FROM collection_restore_state",
            [&work.collection],
            |r| r.get::<_, bool>(0),
        )?
    {
        record_sent(&tx, work, &target)?;
    }
    tx.commit()?;
    Ok(())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Entry {
    title: String,
    company: String,
    hh_url: String,
    status: String,
    message: String,
    attempted_at: i64,
}

pub(crate) fn history(conn: &Connection) -> Result<Vec<Entry>> {
    let mut stmt = conn.prepare(
        "SELECT json_extract(draft,'$.title'),json_extract(draft,'$.company'),hh_url,status,message,attempted_at
         FROM external_apply_job WHERE status<>'queued' ORDER BY attempted_at DESC,rowid DESC LIMIT 100",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(Entry {
            title: r.get(0)?,
            company: r.get(1)?,
            hh_url: r.get(2)?,
            status: r.get(3)?,
            message: r.get(4)?,
            attempted_at: r.get(5)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

#[cfg(test)]
mod tests;
#[cfg(test)]
use super::workspace;
