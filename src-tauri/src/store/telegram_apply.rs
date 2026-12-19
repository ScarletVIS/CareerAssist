//! Schedule and delivery log for applications to contacts listed in Telegram vacancy posts.
use super::{
    Result, apply_filters::Filters, documents, intake, scheduled_sources::Provider, vacancy_inbox,
};
use crate::telegram_sender::Delivery;
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Rule {
    pub enabled: bool,
    pub channel_ids: Vec<i64>,
    pub resume_id: i64,
    pub daily_limit: i64,
    pub letter_provider: Option<crate::ai::Provider>,
    #[serde(default)]
    pub filters: Filters,
}

pub(crate) fn load(conn: &Connection) -> Result<Rule> {
    let (enabled, channels, resume_id, daily_limit, letter_provider, filters) = conn.query_row(
        "SELECT enabled AND resume_id IS NOT NULL,
                (SELECT json_group_array(channel_id ORDER BY channel_id) FROM telegram_apply_channel),
                coalesce(resume_id,0),daily_limit,letter_provider,filters FROM telegram_apply_rule",
        [],
        |row| {
            Ok((
                row.get::<_, bool>(0)?,
                row.get::<_, String>(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get::<_, String>(5)?,
            ))
        },
    )?;
    let channel_ids: Vec<i64> = serde_json::from_str(&channels)?;
    Ok(Rule {
        enabled: enabled && !channel_ids.is_empty(),
        channel_ids,
        resume_id,
        daily_limit,
        letter_provider,
        filters: serde_json::from_str(&filters)?,
    })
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
    if (rule.enabled && selected == 0) || selected != rule.channel_ids.len() {
        return Err("Выберите активные каналы Telegram без повторов. / Select active Telegram channels without duplicates.".into());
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
        resume_id=nullif(?2,0),daily_limit=?3,message='',letter_provider=?4,account_id=?5,filters=?6",
        params![
            rule.enabled,
            rule.resume_id,
            rule.daily_limit,
            rule.letter_provider,
            if rule.enabled { account_id } else { "" },
            serde_json::to_string(&rule.filters)?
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
        resume_id=NULL,daily_limit=5,account_id='',message='',letter_provider=NULL,filters='{}'",
        [],
    )?;
    tx.execute("DELETE FROM telegram_apply_job WHERE status='queued'", [])?;
    Ok(())
}

pub(crate) struct Work {
    pub post_url: String,
    pub title: String,
    pub description: String,
    pub resume: String,
    pub account_id: String,
    pub letter_provider: Option<crate::ai::Provider>,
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

pub(crate) fn next(conn: &mut Connection) -> Result<Option<Work>> {
    Ok(conn.query_row(
        "SELECT j.post_url,j.title,j.description,d.body,r.account_id,r.letter_provider,r.revision,
                cs.revision,d.id,c.id,coalesce(json_extract(r.filters,'$.includeCases'),0)
         FROM telegram_apply_rule r
         JOIN document_version d ON d.id=r.resume_id
         JOIN telegram_apply_job j ON j.status='queued'
         JOIN telegram_apply_channel a ON a.channel_id=j.channel_id
         JOIN telegram_channel c ON c.id=a.channel_id
         CROSS JOIN collection_restore_state cs
         WHERE r.enabled=1 AND c.enabled=1 AND c.stopped=0 AND d.kind='resume' AND d.vacancy_id IS NULL
           AND (SELECT count(*) FROM telegram_apply_job WHERE status IN ('pending','sent','uncertain')
                AND attempted_at>=unixepoch('now','localtime','start of day','utc'))<r.daily_limit
         ORDER BY j.rowid LIMIT 1",[],|r|Ok(Work {
            post_url:r.get(0)?,title:r.get(1)?,description:r.get(2)?,resume:r.get(3)?,
            account_id:r.get(4)?,letter_provider:r.get(5)?,revision:r.get(6)?,collection:r.get(7)?,
            resume_id:r.get(8)?,channel_id:r.get(9)?,include_cases:r.get(10)?,
        })).optional()?)
}

pub(crate) fn skip(conn: &Connection, work: &Work, reason: &str) -> Result<()> {
    conn.execute("UPDATE telegram_apply_job SET status='skipped',message=?1,attempted_at=unixepoch()
        WHERE post_url=?2 AND status='queued' AND EXISTS(SELECT 1 FROM telegram_apply_rule WHERE revision=?3)",
        params![reason,work.post_url,work.revision])?;
    Ok(())
}

pub(crate) fn reserve(conn: &mut Connection, work: &Work, recipient: &str) -> Result<bool> {
    check(conn, work, recipient, true)
}

pub(crate) fn prepare_letter(
    conn: &mut Connection,
    work: &Work,
    recipient: &str,
) -> Result<crate::apply_letter::Candidate> {
    if !check(conn, work, recipient, false)? {
        return Err("Application no longer eligible".into());
    }
    crate::apply_letter::Candidate::read(conn, &work.draft(), work.include_cases)
}

fn check(conn: &mut Connection, work: &Work, recipient: &str, reserve: bool) -> Result<bool> {
    let username = crate::telegram::channel_name(recipient)?;
    let draft = work.draft();
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let filters = tx.query_row(
        "SELECT r.filters FROM telegram_apply_rule r
         JOIN telegram_apply_job j ON j.post_url=?2 AND j.status='queued'
         JOIN telegram_apply_channel a ON a.channel_id=j.channel_id
         JOIN telegram_channel c ON c.id=a.channel_id
         WHERE r.enabled=1 AND r.revision=?1 AND r.resume_id IS NOT NULL AND c.enabled=1 AND c.stopped=0
           AND (SELECT count(*) FROM telegram_apply_job WHERE status IN ('pending','sent','uncertain')
                AND attempted_at>=unixepoch('now','localtime','start of day','utc'))<r.daily_limit",
        params![work.revision, work.post_url],
        |r| r.get::<_, String>(0),
    ).optional()?;
    let Some(filters) = filters else {
        return Ok(false);
    };
    if let Some(reason) = serde_json::from_str::<Filters>(&filters)?.rejection(&tx, &draft)? {
        skip(&tx, work, &reason)?;
        tx.commit()?;
        return Ok(false);
    }
    let local = intake::find_duplicate(&tx, &draft)?;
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
                       AND (dismissed=0 OR ?3 IS NOT NULL))",
        params![username, body_key, local, work.channel_id, work.post_url],
        |r| r.get(0),
    )?;
    if unavailable || super::workspace::tracker_blocks_source(&tx, &work.post_url)? {
        skip(
            &tx,
            work,
            "Вакансия уже обработана, скрыта или исключена из очереди. / Posting already handled, hidden or dismissed.",
        )?;
        tx.commit()?;
        return Ok(false);
    }
    if !reserve {
        return Ok(true);
    }
    tx.execute("UPDATE telegram_apply_job SET status='pending',attempted_at=unixepoch(),recipient=?1,body_key=?2
        WHERE post_url=?3",params![username,body_key,work.post_url])?;
    tx.commit()?;
    Ok(true)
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
