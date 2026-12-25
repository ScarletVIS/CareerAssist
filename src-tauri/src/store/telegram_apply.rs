//! Schedule and delivery log for applications to contacts listed in Telegram vacancy posts.
use super::{
    Result, apply_claim, apply_filters::Filters, documents, intake, scheduled_sources::Provider,
    vacancy_inbox,
};
use crate::{apply_letter::Candidate, telegram_sender::Delivery};

mod review;
pub(crate) use review::{approve, decline, edit_review, reviews, stage_review};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Rule {
    pub enabled: bool,
    pub channel_ids: Vec<i64>,
    pub resume_id: i64,
    pub daily_limit: i64,
    #[serde(default)]
    pub interval_minutes: i64,
    #[serde(default)]
    pub require_confirmation: bool,
    pub letter_provider: Option<crate::ai::Provider>,
    #[serde(default)]
    pub filters: Filters,
}

pub(crate) fn load(conn: &Connection) -> Result<Rule> {
    let (mut rule, channels, filters) = conn.query_row(
        "SELECT enabled AND resume_id IS NOT NULL,
                (SELECT json_group_array(channel_id ORDER BY channel_id) FROM telegram_apply_channel),
                coalesce(resume_id,0),daily_limit,interval_minutes,letter_provider,filters,require_confirmation
         FROM telegram_apply_rule",
        [],
        |row| {
            Ok((
                Rule {
                    enabled: row.get(0)?,
                    channel_ids: vec![],
                    resume_id: row.get(2)?,
                    daily_limit: row.get(3)?,
                    interval_minutes: row.get(4)?,
                    letter_provider: row.get(5)?,
                    filters: Filters::default(),
                    require_confirmation: row.get(7)?,
                },
                row.get::<_, String>(1)?,
                row.get::<_, String>(6)?,
            ))
        },
    )?;
    rule.channel_ids = serde_json::from_str(&channels)?;
    rule.filters = serde_json::from_str(&filters)?;
    Ok(rule)
}

#[derive(PartialEq, Eq)]
pub(crate) struct Revision {
    rule: i64,
    collection: String,
}

pub(crate) fn revision(conn: &Connection) -> Result<Revision> {
    Ok(conn.query_row(
        "SELECT r.revision,c.revision FROM telegram_apply_rule r CROSS JOIN collection_restore_state c",
        [],
        |row| Ok(Revision { rule: row.get(0)?, collection: row.get(1)? }),
    )?)
}

pub(crate) fn save(
    conn: &mut Connection,
    rule: &Rule,
    account_id: &str,
    expected: &Revision,
) -> Result<()> {
    rule.filters.validate()?;
    if !(1..=200).contains(&rule.daily_limit) {
        return Err("Проверьте дневной лимит (1–200). / Check the daily limit (1–200).".into());
    }
    if !(0..=10_080).contains(&rule.interval_minutes) {
        return Err(
            "Укажите интервал от 0 до 10 080 минут. / Enter an interval of 0 to 10,080 minutes."
                .into(),
        );
    }
    if rule.enabled
        && !account_id
            .parse::<u64>()
            .is_ok_and(|id| id > 0 && id.to_string() == account_id)
    {
        return Err("Подключите аккаунт Telegram. / Connect your Telegram account.".into());
    }
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if &revision(&tx)? != expected {
        return Err("Настройки или коллекция изменились во время сохранения. Откройте настройки заново. / Settings or collection changed while saving. Reopen the settings.".into());
    }
    if rule.enabled {
        super::apply_provider::validate(&tx, rule.letter_provider)?;
    }
    tx.execute("DELETE FROM telegram_apply_channel", [])?;
    let selected = tx.execute(
        "INSERT INTO telegram_apply_channel(channel_id)
         SELECT id FROM telegram_channel WHERE id IN (SELECT value FROM json_each(?1))
           AND (NOT ?2 OR (enabled=1 AND stopped=0))",
        params![serde_json::to_string(&rule.channel_ids)?, rule.enabled],
    )?;
    let active = tx.query_row(
        "SELECT count(*) FROM telegram_channel WHERE enabled=1 AND stopped=0",
        [],
        |row| row.get::<_, usize>(0),
    )?;
    if selected != rule.channel_ids.len() || (rule.enabled && selected != active) {
        return Err("Проверьте расписания Telegram и откройте автоотклики заново. / Check your Telegram schedules and reopen automatic applications.".into());
    }
    let valid_resume:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM document_version WHERE id=? AND kind='resume' AND vacancy_id IS NULL)",
        [rule.resume_id], |r|r.get(0))?;
    if !valid_resume && (rule.enabled || rule.resume_id != 0) {
        return Err("Выберите сохранённое общее резюме. / Select a saved general résumé.".into());
    }
    // Keep waiting posts only for retained channels on the same account.
    tx.execute(
        "DELETE FROM telegram_apply_job WHERE status='queued' AND
         (NOT ?1 OR channel_id NOT IN (SELECT channel_id FROM telegram_apply_channel) OR
          NOT EXISTS(SELECT 1 FROM telegram_apply_rule WHERE enabled=1 AND resume_id IS NOT NULL AND account_id=?2))",
        params![rule.enabled, account_id],
    )?;
    tx.execute(
        "UPDATE telegram_apply_rule SET enabled=?1,revision=revision+1,
        resume_id=nullif(?2,0),daily_limit=?3,message='',letter_provider=?4,account_id=?5,filters=?6,
        interval_minutes=?7,require_confirmation=?8",
        params![
            rule.enabled,
            rule.resume_id,
            rule.daily_limit,
            rule.letter_provider,
            if rule.enabled { account_id } else { "" },
            serde_json::to_string(&rule.filters)?,
            rule.interval_minutes,
            rule.require_confirmation,
        ],
    )?;
    tx.commit()?;
    Ok(())
}

pub(crate) fn pause(conn: &mut Connection) -> Result<()> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute(
        "UPDATE telegram_apply_rule SET enabled=0,revision=revision+1",
        [],
    )?;
    tx.execute("DELETE FROM telegram_apply_job WHERE status='queued'", [])?;
    tx.commit()?;
    Ok(())
}

pub(super) fn reset_collection(tx: &Transaction) -> Result<()> {
    tx.execute("DELETE FROM telegram_apply_channel", [])?;
    tx.execute(
        "UPDATE telegram_apply_rule SET enabled=0,revision=revision+1,
        resume_id=NULL,daily_limit=5,interval_minutes=0,require_confirmation=0,account_id='',message='',letter_provider=NULL,filters='{}'",
        [],
    )?;
    tx.execute("DELETE FROM telegram_apply_job WHERE status='queued'", [])?;
    Ok(())
}

#[derive(Serialize)]
pub(crate) struct Work {
    pub post_url: String,
    pub title: String,
    pub description: String,
    pub resume: String,
    pub account_id: String,
    pub letter_provider: Option<crate::ai::Provider>,
    pub require_confirmation: bool,
    include_cases: bool,
    revision: i64,
    collection: String,
    resume_id: i64,
    channel_id: i64,
}

impl Work {
    pub(crate) fn draft(&self) -> intake::Draft {
        intake::Draft {
            title: self.title.clone(),
            company: String::new(),
            description: self.description.clone(),
            url: self.post_url.clone(),
            skills: vec![],
            metadata: None,
            application_url: None,
            published_at: None,
        }
    }
}

// Both limits apply across Telegram channels. Only the daily limit resets at midnight.
const DELIVERY_ALLOWED: &str = "
    (SELECT count(*) FROM telegram_apply_job WHERE status IN ('sent','uncertain','pending')
        AND attempted_at >= unixepoch('now','localtime','start of day','utc')) < r.daily_limit
    AND (r.interval_minutes=0 OR NOT EXISTS(
        SELECT 1 FROM telegram_apply_job WHERE status IN ('sent','uncertain','pending')
          AND attempted_at > unixepoch() - 60*r.interval_minutes))";

const WORK: &str = "
    SELECT j.post_url,j.title,j.description,d.body,r.account_id,r.letter_provider,r.revision,
           cs.revision,d.id,c.id,coalesce(json_extract(r.filters,'$.includeCases'),0),r.require_confirmation,
           j.review_id,j.review_data
    FROM telegram_apply_rule r
    JOIN document_version d ON d.id=r.resume_id
    JOIN telegram_apply_job j ON j.status='queued'
    JOIN telegram_apply_channel a ON a.channel_id=j.channel_id
    JOIN telegram_channel c ON c.id=a.channel_id
    CROSS JOIN collection_restore_state cs
    WHERE r.enabled=1 AND c.enabled=1 AND c.stopped=0 AND d.kind='resume' AND d.vacancy_id IS NULL";

fn read_work(r: &rusqlite::Row<'_>) -> rusqlite::Result<Work> {
    Ok(Work {
        post_url: r.get(0)?,
        title: r.get(1)?,
        description: r.get(2)?,
        resume: r.get(3)?,
        account_id: r.get(4)?,
        letter_provider: r.get(5)?,
        revision: r.get(6)?,
        collection: r.get(7)?,
        resume_id: r.get(8)?,
        channel_id: r.get(9)?,
        include_cases: r.get(10)?,
        require_confirmation: r.get(11)?,
    })
}

pub(crate) fn next(conn: &mut Connection) -> Result<Option<Work>> {
    let work = conn
        .query_row(
            &format!(
                "{WORK} AND j.review_id IS NULL AND ((SELECT dry_run FROM unified_apply_rule) OR ({DELIVERY_ALLOWED}))
           AND (r.require_confirmation=0 OR (SELECT count(*) FROM telegram_apply_job q
                 JOIN telegram_channel ch ON ch.id=q.channel_id
                 WHERE q.review_id IS NOT NULL AND ch.enabled=1 AND ch.stopped=0)<10)
         ORDER BY j.rowid LIMIT 1"
            ),
            [],
            read_work,
        )
        .optional()?;
    if let Some(work) = &work
        && apply_claim::dry_run(conn)?
    {
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let reason = match crate::telegram_apply::recipient_for(work) {
            Ok(_) => {
                let keys = apply_claim::Keys::new(&work.draft(), None)?;
                if let Some(reason) = load(&tx)?.filters.rejection(&tx, &work.draft())? {
                    reason
                } else if keys.blocked(&tx)? {
                    apply_claim::DUPLICATE.into()
                } else {
                    keys.claim(&tx, &work.post_url, true)?;
                    apply_claim::TEST.into()
                }
            }
            Err(reason) => reason.to_owned(),
        };
        skip(&tx, work, &reason)?;
        tx.commit()?;
        return Ok(None);
    }
    Ok(work)
}

pub(crate) fn skip(conn: &Connection, work: &Work, reason: &str) -> Result<()> {
    dismiss(conn, work, reason, None)
}

fn dismiss(conn: &Connection, work: &Work, reason: &str, review_id: Option<&str>) -> Result<()> {
    conn.execute(
        "UPDATE telegram_apply_job SET status='skipped',message=?1,attempted_at=unixepoch()
        WHERE post_url=?2 AND status='queued' AND review_id IS ?4
          AND EXISTS(SELECT 1 FROM telegram_apply_rule WHERE revision=?3)",
        params![reason, work.post_url, work.revision, review_id],
    )?;
    Ok(())
}

pub(crate) fn reserve(conn: &mut Connection, work: &Work, recipient: &str) -> Result<bool> {
    if work.require_confirmation {
        return Ok(false);
    }
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let username = crate::telegram::channel_name(recipient)?;
    let reserved = reserve_checked(&tx, work, &username, None)?;
    tx.commit()?;
    Ok(reserved)
}

fn reserve_checked(
    tx: &Transaction,
    work: &Work,
    username: &str,
    review_id: Option<&str>,
) -> Result<bool> {
    let Some(body_key) = eligible(tx, work, username, review_id)? else {
        return Ok(false);
    };
    let reserved=tx.execute("UPDATE telegram_apply_job SET status='pending',attempted_at=unixepoch(),recipient=?1,body_key=?2
        WHERE post_url=?3 AND status='queued' AND review_id IS ?4",
        params![username,body_key,work.post_url,review_id])? == 1;
    if reserved {
        apply_claim::Keys::new(&work.draft(), None)?.claim(tx, &work.post_url, false)?;
    }
    Ok(reserved)
}

pub(crate) fn prepare_letter(
    conn: &mut Connection,
    work: &Work,
    recipient: &str,
) -> Result<Candidate> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let username = crate::telegram::channel_name(recipient)?;
    if eligible(&tx, work, &username, None)?.is_none() {
        tx.commit()?;
        return Err("Application no longer eligible".into());
    }
    let candidate = Candidate::read_in(&tx, &work.draft(), work.include_cases)?;
    tx.commit()?;
    Ok(candidate)
}

// The same checks run before drafting, before showing a preview and again in
// the transaction that turns an approved (or automatic) delivery into pending.
fn eligible(
    tx: &Transaction,
    work: &Work,
    username: &str,
    review_id: Option<&str>,
) -> Result<Option<String>> {
    let draft = work.draft();
    let filters = tx
        .query_row(
            &format!(
                "SELECT r.filters FROM telegram_apply_rule r
         JOIN telegram_apply_job j ON j.post_url=?2 AND j.status='queued' AND j.review_id IS ?3
         JOIN telegram_apply_channel a ON a.channel_id=j.channel_id
         JOIN telegram_channel c ON c.id=a.channel_id
         JOIN document_version d ON d.id=r.resume_id
         WHERE r.enabled=1 AND r.revision=?1 AND c.enabled=1 AND c.stopped=0
           AND d.id=?4 AND d.body=?5 AND d.kind='resume' AND d.vacancy_id IS NULL
           AND r.require_confirmation=?6 AND r.account_id=?7 AND c.id=?8
           AND j.title=?9 AND j.description=?10
           AND (SELECT revision FROM collection_restore_state)=?11 AND {DELIVERY_ALLOWED}"
            ),
            params![
                work.revision,
                work.post_url,
                review_id,
                work.resume_id,
                work.resume,
                work.require_confirmation,
                work.account_id,
                work.channel_id,
                work.title,
                work.description,
                work.collection
            ],
            |r| r.get::<_, String>(0),
        )
        .optional()?;
    let Some(filters) = filters else {
        return Ok(None);
    };
    if let Some(reason) = serde_json::from_str::<Filters>(&filters)?.rejection(tx, &draft)? {
        dismiss(tx, work, &reason, review_id)?;
        return Ok(None);
    }
    let local = intake::find_duplicate(tx, &draft)?;
    let body_key = work
        .description
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    let unavailable: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM telegram_apply_job WHERE recipient=?1 AND body_key=?2
                   AND status IN ('pending','sent','uncertain'))
          OR EXISTS(SELECT 1 FROM application_event WHERE vacancy_id=?3 AND status<>'planned')
          OR EXISTS(SELECT 1 FROM application WHERE vacancy_id=?3 AND status<>'planned')
          OR EXISTS(SELECT 1 FROM document_version WHERE vacancy_id=?3 AND sent_at IS NOT NULL)
          OR EXISTS(SELECT 1 FROM vacancy_inbox WHERE vacancy_id=?3 AND status='hidden')
          OR NOT EXISTS(SELECT 1 FROM telegram_channel_post WHERE channel_id=?4 AND url=?5
                       AND description=?6 AND (dismissed=0 OR ?3 IS NOT NULL))",
        params![
            username,
            body_key,
            local,
            work.channel_id,
            work.post_url,
            work.description
        ],
        |r| r.get(0),
    )?;
    if unavailable
        || apply_claim::dry_run(tx)?
        || apply_claim::Keys::new(&draft, None)?.blocked(tx)?
        || super::workspace::tracker_blocks_source(tx, &work.post_url)?
    {
        dismiss(
            tx,
            work,
            "Вакансия уже обработана, скрыта или исключена из очереди. / Posting already handled, hidden or dismissed.",
            review_id,
        )?;
        return Ok(None);
    }
    Ok(Some(body_key))
}

pub(crate) fn finish(conn: &mut Connection, work: &Work, outcome: &Delivery) -> Result<()> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let (status, message) = match outcome {
        Delivery::Sent => ("sent", ""),
        Delivery::Skipped(why) => ("skipped", why.as_str()),
        Delivery::Pause(why) => ("paused", why.as_str()),
        Delivery::Uncertain(why) => ("uncertain", why.as_str()),
    };
    let changed = tx.execute(
        "UPDATE telegram_apply_job SET status=?1,message=?2
        WHERE post_url=?3 AND status='pending'",
        params![status, message, work.post_url],
    )?;
    if changed == 1 && matches!(outcome, Delivery::Skipped(_) | Delivery::Pause(_)) {
        apply_claim::release(&tx, &work.post_url)?;
    }
    if changed == 1
        && tx.query_row(
            "SELECT revision=? FROM collection_restore_state",
            [&work.collection],
            |r| r.get::<_, bool>(0),
        )?
    {
        if matches!(outcome,Delivery::Sent) {
            let draft=work.draft();
            let vacancy_id=match intake::find_duplicate(&tx,&draft)? {
                Some(id)=>id,
                None=>intake::save_review_in_transaction(&tx,&draft,intake::Review::default())?.id,
            };
            vacancy_inbox::mark_scheduled(&tx,vacancy_id,Provider::Telegram,&work.post_url)?;
            documents::record_sent_resume(&tx,vacancy_id,work.resume_id,&work.resume)?;
        } else if matches!(outcome,Delivery::Pause(_)) && tx.execute(
            "UPDATE telegram_apply_rule SET enabled=0,revision=revision+1 WHERE enabled=1 AND account_id=?",
            [&work.account_id])?==1 {
            tx.execute("DELETE FROM telegram_apply_job WHERE status='queued'",[])?;
        }
    }
    tx.commit()?;
    Ok(())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Entry {
    post_url: String,
    title: String,
    status: String,
    message: String,
    attempted_at: i64,
    recipient: String,
}

pub(crate) fn history(conn: &Connection) -> Result<Vec<Entry>> {
    Ok(conn
        .prepare(
            "SELECT post_url,title,status,message,attempted_at,recipient FROM telegram_apply_job
        WHERE status<>'queued' ORDER BY attempted_at DESC,rowid DESC LIMIT 100",
        )?
        .query_map([], |r| {
            Ok(Entry {
                post_url: r.get(0)?,
                title: r.get(1)?,
                status: r.get(2)?,
                message: r.get(3)?,
                attempted_at: r.get(4)?,
                recipient: r.get(5)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

#[cfg(test)]
mod tests;
