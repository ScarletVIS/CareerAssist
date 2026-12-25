//! Local schedule and dispatch ledger. A committed pending row precedes every external POST.
use super::{
    Result, apply_claim, apply_filters::Filters, intake, scheduled_sources, vacancy_inbox,
};
use crate::external_apply::destination::employer_url;
use crate::external_form::Outcome;
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
mod review;
pub(crate) use review::{Prepared, approve, decline, edit_review, hold, pending_review, reviews};

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Rule {
    pub enabled: bool,
    pub search_ids: Vec<i64>,
    pub interval_minutes: i64,
    #[serde(default)]
    pub require_confirmation: bool,
    pub resume_id: i64,
    pub origins: Vec<String>,
    pub daily_limit: i64,
    #[serde(default)]
    pub filters: Filters,
    pub letter_provider: Option<crate::ai::Provider>,
}

pub(crate) fn load(conn: &Connection) -> Result<Rule> {
    let (mut rule, searches, origins, filters) = conn.query_row(
        "SELECT enabled AND resume_id IS NOT NULL,
             (SELECT json_group_array(search_id ORDER BY search_id) FROM external_apply_search),
             COALESCE(resume_id,0),origins,daily_limit,letter_provider,filters,interval_minutes,require_confirmation
         FROM external_apply_rule WHERE singleton=1",
        [],
        |r| {
            Ok((
                Rule {
                    enabled: r.get(0)?,
                    search_ids: vec![],
                    interval_minutes: r.get(7)?,
                    require_confirmation: r.get(8)?,
                    resume_id: r.get(2)?,
                    origins: vec![],
                    daily_limit: r.get(4)?,
                    letter_provider: r.get(5)?,
                    filters: Filters::default(),
                },
                r.get::<_, String>(1)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(6)?,
            ))
        },
    )?;
    rule.search_ids = serde_json::from_str(&searches)?;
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

pub(crate) fn valid_email(email: &str) -> bool {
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
    let (first, json): (String, String) =
        conn.query_row("SELECT name,details FROM profile WHERE id=1", [], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })?;
    let details: super::workspace::profile_details::ProfileDetails = serde_json::from_str(&json)?;
    let name = [first.trim(), details.family_name.trim()]
        .join(" ")
        .trim()
        .to_owned();
    let mut emails = details.contacts.iter().filter(|c| c.kind == "email");
    let Some(contact) = emails.clone().find(|c| c.primary).or_else(|| emails.next()) else {
        return Ok(None);
    };
    let email = contact.value.trim();
    if first.trim().is_empty()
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
    if !(0..=10_080).contains(&rule.interval_minutes) {
        return Err(
            "Укажите интервал от 0 до 10 080 минут. / Enter an interval of 0 to 10,080 minutes."
                .into(),
        );
    }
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
    tx.execute("DELETE FROM external_apply_search", [])?;
    let selected = tx.execute(
        "INSERT INTO external_apply_search(search_id)
         SELECT id FROM vacancy_search WHERE id IN (SELECT value FROM json_each(?1))
           AND provider='hh' AND (NOT ?2 OR (enabled=1 AND stopped=0))",
        params![serde_json::to_string(&rule.search_ids)?, rule.enabled],
    )?;
    let active: usize = tx.query_row(
        "SELECT COUNT(*) FROM vacancy_search WHERE provider='hh' AND enabled=1 AND stopped=0",
        [],
        |r| r.get(0),
    )?;
    if (rule.enabled && selected != active) || selected != rule.search_ids.len() {
        return Err("Проверьте расписания hh.ru и откройте автоотклики заново. / Check your hh.ru schedules and reopen automatic applications.".into());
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
    // Only retained searches may keep their waiting jobs.
    tx.execute(
        "DELETE FROM external_apply_job WHERE status IN ('queued','checking','deferred')
         AND (search_id NOT IN (SELECT search_id FROM external_apply_search) OR NOT ?1
              OR NOT (SELECT enabled AND resume_id IS NOT NULL FROM external_apply_rule))",
        [rule.enabled],
    )?;
    tx.execute("UPDATE external_apply_rule SET revision=revision+1,enabled=?1,search_id=NULL,interval_minutes=?2,resume_id=NULLIF(?3,0),
            origins=?4,daily_limit=?5,letter='',letter_provider=?6,filters=?7,require_confirmation=?8 WHERE singleton=1",
        params![rule.enabled,rule.interval_minutes,rule.resume_id,serde_json::to_string(&origins)?,rule.daily_limit,rule.letter_provider,serde_json::to_string(&rule.filters)?,rule.require_confirmation],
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
    tx.execute("DELETE FROM external_apply_search", [])?;
    tx.execute("UPDATE external_apply_rule SET enabled=0,revision=revision+1,search_id=NULL,resume_id=NULL,
                origins='[]',filters='{}',letter='',letter_provider=NULL,daily_limit=5,interval_minutes=0,require_confirmation=0",[])?;
    tx.execute(
        "DELETE FROM external_apply_job WHERE status IN ('queued','checking','deferred')",
        [],
    )?;
    Ok(())
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Work {
    search_id: i64,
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

// All selected searches share both limits. The interval can span local midnight.
fn quota_available(conn: &Connection, limit: i64, interval_minutes: i64) -> Result<bool> {
    Ok(conn.query_row(
        "SELECT (SELECT COUNT(*) FROM external_apply_job WHERE status IN ('pending','sent','uncertain')
            AND attempted_at >= unixepoch('now','localtime','start of day','utc')) < ?1
          AND (?2=0 OR NOT EXISTS(SELECT 1 FROM external_apply_job WHERE status IN ('pending','sent','uncertain')
            AND attempted_at > unixepoch()-60*?2))",
        [limit, interval_minutes],
        |r| r.get(0),
    )?)
}

pub(crate) fn next(conn: &mut Connection) -> Result<Option<Work>> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let rule = load(&tx)?;
    if !rule.enabled
        || rule.search_ids.is_empty()
        || (!apply_claim::dry_run(&tx)?
            && !quota_available(&tx, rule.daily_limit, rule.interval_minutes)?)
        || (rule.require_confirmation && review::full(&tx)?)
    {
        return Ok(None);
    }
    let live = tx
        .query_row(
            "SELECT r.revision,d.body,c.revision FROM external_apply_rule r
         JOIN document_version d ON d.id=r.resume_id
         CROSS JOIN collection_restore_state c WHERE r.enabled=1
           AND d.kind='resume' AND d.vacancy_id IS NULL",
            [],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            },
        )
        .optional()?;
    let Some((revision, resume, collection)) = live else {
        return Ok(None);
    };
    // Form inspection and letter generation have a lease. A POST reservation never expires.
    let row = tx.query_row(
        "UPDATE external_apply_job SET status='checking',attempt=attempt+1,next_at=unixepoch()+300,attempted_at=unixepoch(),message=''
         WHERE hh_url=(SELECT j.hh_url FROM external_apply_job j
             JOIN external_apply_search a ON a.search_id=j.search_id
             JOIN vacancy_search s ON s.id=a.search_id
             WHERE s.provider='hh' AND s.enabled=1 AND s.stopped=0 AND j.status IN ('queued','deferred','checking')
             AND j.review_id IS NULL AND j.next_at<=unixepoch() ORDER BY j.next_at,j.rowid LIMIT 1)
         RETURNING hh_url,draft,attempt,search_id",
        [],
        |r| Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,i64>(2)?,r.get::<_,i64>(3)?)),
    ).optional()?;
    let Some((hh_url, json, attempt, search_id)) = row else {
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
    if apply_claim::dry_run(&tx)? {
        let keys = apply_claim::Keys::new(&draft, application_url.as_deref())?;
        let reason = if keys.blocked(&tx)? {
            apply_claim::DUPLICATE
        } else if application_url
            .as_deref()
            .and_then(employer_url)
            .is_some_and(|url| {
                rule.origins.is_empty()
                    || rule.origins.contains(&url.origin().ascii_serialization())
            })
        {
            keys.claim(&tx, &hh_url, true)?;
            apply_claim::TEST
        } else {
            "Тест. Нет разрешённого адреса в выдаче. / Test. No allowed destination in the search result."
        };
        tx.execute(
            "UPDATE external_apply_job SET status='skipped',message=? WHERE hh_url=?",
            params![reason, hh_url],
        )?;
        tx.commit()?;
        return Ok(None);
    }
    tx.commit()?;
    Ok(Some(Work {
        search_id,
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

#[cfg(test)]
pub(crate) fn reserve(conn: &mut Connection, work: &Work, destination: &str) -> Result<bool> {
    check(conn, work, destination, Action::ReservePage(destination))
}

pub(crate) fn reserve_page(
    conn: &mut Connection,
    work: &Work,
    destination: &str,
    page: &str,
) -> Result<bool> {
    check(conn, work, destination, Action::ReservePage(page))
}

pub(crate) fn prepare_letter(
    conn: &mut Connection,
    work: &Work,
    destination: &str,
    vacancy: &intake::Draft,
) -> Result<crate::apply_letter::Candidate> {
    if !check(conn, work, destination, Action::Prepare)? {
        return Err("Application no longer eligible".into());
    }
    crate::apply_letter::Candidate::read(conn, vacancy, work.rule.filters.include_cases)
}

enum Action<'a> {
    Prepare,
    ReservePage(&'a str),
    Hold(&'a Prepared),
    Approve(&'a str, &'a Prepared),
}

fn check(
    conn: &mut Connection,
    work: &Work,
    destination: &str,
    action: Action<'_>,
) -> Result<bool> {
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
    let (review_id, expected_review) = match action {
        Action::Approve(id, data) => (Some(id), Some(serde_json::to_string(data)?)),
        _ => (None, None),
    };
    if !matches!(action, Action::Prepare)
        && work.rule.require_confirmation != matches!(action, Action::Approve(..) | Action::Hold(_))
    {
        return Ok(false);
    }
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let live: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM external_apply_rule r
         JOIN external_apply_job j ON j.hh_url=?2 AND j.attempt=?3 AND j.status='checking'
         JOIN external_apply_search a ON a.search_id=j.search_id
         JOIN vacancy_search s ON s.id=a.search_id
         JOIN document_version d ON d.id=r.resume_id
         CROSS JOIN collection_restore_state c
         WHERE r.revision=?1 AND r.enabled=1 AND r.resume_id=?5 AND d.body=?6
           AND d.kind='resume' AND d.vacancy_id IS NULL AND c.revision=?7
           AND r.require_confirmation=?8 AND j.review_id IS ?9 AND j.review_data IS ?10
           AND j.search_id=?4 AND s.provider='hh' AND s.enabled=1 AND s.stopped=0)",
        params![
            work.revision,
            work.hh_url,
            work.attempt,
            work.search_id,
            work.rule.resume_id,
            work.resume,
            work.collection,
            work.rule.require_confirmation,
            review_id,
            expected_review
        ],
        |r| r.get(0),
    )?;
    if !live || apply_claim::dry_run(&tx)? {
        return Ok(false);
    }
    if !quota_available(&tx, work.rule.daily_limit, work.rule.interval_minutes)? {
        if review_id.is_some() {
            return Err("Достигнут дневной лимит или ещё не прошёл интервал. Повторите позже. / Daily limit or submission interval reached. Try again later.".into());
        }
        return Ok(false);
    }
    if let Action::Hold(prepared) | Action::Approve(_, prepared) = action
        && !prepared.current(&tx)?
    {
        resolve_check(&tx, work, "skipped", crate::apply_letter::CHANGED)?;
        tx.commit()?;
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
        params![url.as_str(),local, work.search_id, work.hh_url],
        |r| r.get(0),
    )?;
    let mut keys = apply_claim::Keys::new(&work.draft, Some(url.as_str()))?;
    match action {
        Action::ReservePage(page) => keys.include_page(page),
        Action::Hold(p) | Action::Approve(_, p) => keys.include_page(&p.form_page),
        _ => {}
    }
    let changed = if duplicate
        || keys.blocked(&tx)?
        || super::workspace::tracker_blocks_source(&tx, &work.hh_url)?
        || super::workspace::tracker_blocks_source(&tx, url.as_str())?
    {
        tx.execute("UPDATE external_apply_job SET status='skipped',message='Уже обработана или скрыта. / Already handled or hidden.'
                    WHERE status='checking' AND attempt=?1 AND hh_url=?2",
            params![work.attempt,work.hh_url],
        )?;
        false
    } else if let Action::Hold(prepared) = action {
        tx.execute("UPDATE external_apply_job SET review_id=lower(hex(randomblob(16))),review_data=?3,attempted_at=unixepoch()
                    WHERE hh_url=?1 AND attempt=?2 AND status='checking' AND review_id IS NULL",
            params![work.hh_url,work.attempt,serde_json::to_string(prepared)?],
        )? == 1
    } else if matches!(action, Action::Prepare) {
        true
    } else {
        tx.execute("UPDATE external_apply_job SET status='pending',attempted_at=unixepoch(),destination=?3,message=''
            WHERE hh_url=?1 AND status='checking' AND attempt=?2",
            params![work.hh_url,work.attempt,url.as_str()],
        )? == 1
    };
    if changed && matches!(action, Action::ReservePage(_) | Action::Approve(..)) {
        keys.claim(&tx, &work.hh_url, false)?;
    }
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
    if target.is_some() && matches!(outcome, Outcome::Skipped(_)) {
        apply_claim::release(&tx, &work.hh_url)?;
    }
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
         FROM external_apply_job WHERE status<>'queued' AND review_id IS NULL ORDER BY attempted_at DESC,rowid DESC LIMIT 100",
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
