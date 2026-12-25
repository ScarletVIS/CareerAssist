//! Extra delivery methods for opted-in schedules. The UI never supplies a target.
use super::{
    Result,
    apply_claim::{self, Keys},
    apply_filters::Filters,
    apply_provider, documents,
    external_apply::{self, Contacts},
    intake::{self, Draft},
    scheduled_sources::Provider,
    vacancy_inbox,
};
use crate::{
    apply_letter::Candidate,
    apply_review::{Review, fingerprint},
    apply_target::{self, Target},
    external_apply::destination::employer_url,
    external_form::{Applicant, Outcome},
};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};

mod review;
pub(crate) use review::{Prepared, decline, edit_review, pending, reserve_or_hold};

const STALE: &str = "Изменились условия отправки или отклик уже обработан. / Application changed or already processed.";
const PROFILE: &str =
    "Проверьте профиль и выбранное резюме. / Check your profile and selected résumé.";
const LIMIT: &str = "Достигнут дневной лимит или ещё не прошёл интервал. / Daily limit or submission interval reached.";
pub(crate) const ACCOUNT: &str = "Разрешите отправку через выбранный аккаунт Gmail. / Allow sending from the selected Gmail account.";

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Rule {
    pub enabled: bool,
    providers: Vec<Provider>,
    pub gmail: bool,
    forms: bool,
    pub sender: String,
    origins: Vec<String>,
    interval_minutes: i64,
    daily_limit: i64,
    require_confirmation: bool,
    resume_id: i64,
    filters: Filters,
    pub letter_provider: Option<crate::ai::Provider>,
}

fn load(db: &Connection) -> Result<Rule> {
    let (enabled,config,resume_id):(bool,Option<String>,i64)=db.query_row(
        "SELECT enabled AND (dry_run OR resume_id IS NOT NULL),config,coalesce(resume_id,0) FROM unified_apply_rule",
        [],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
    if let Some(config) = config {
        let mut rule: Rule = serde_json::from_str(&config)?;
        rule.enabled = enabled;
        rule.resume_id = resume_id;
        return Ok(rule);
    }
    Ok(Rule {
        enabled: false,
        providers: vec![
            Provider::Telegram,
            Provider::Geekjob,
            Provider::Getmatch,
            Provider::Talanto,
        ],
        gmail: false,
        forms: true,
        sender: String::new(),
        origins: vec![],
        interval_minutes: 0,
        daily_limit: 5,
        require_confirmation: true,
        resume_id: 0,
        filters: Filters::default(),
        letter_provider: None,
    })
}

fn resume(db: &Connection, id: i64) -> Result<String> {
    db.query_row(
        "SELECT body FROM document_version WHERE id=? AND kind='resume' AND vacancy_id IS NULL",
        [id],
        |r| r.get::<_, String>(0),
    )
    .optional()?
    .filter(|s| !s.trim().is_empty())
    .ok_or(PROFILE.into())
}

pub(crate) fn save(
    db: &mut Connection,
    mut rule: Rule,
    reviewed: Option<Contacts>,
    sender: Option<&str>,
    test: bool,
) -> Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    apply_claim::check_mode(&tx, test)?;
    rule.filters.validate()?;
    if !rule.enabled
        || rule.providers.is_empty()
        || rule.providers.len() > 4
        || rule.providers.iter().any(|p| {
            !matches!(
                p,
                Provider::Telegram | Provider::Geekjob | Provider::Getmatch | Provider::Talanto
            )
        })
        || (!rule.gmail && !rule.forms)
        || !(1..=200).contains(&rule.daily_limit)
        || !(0..=10080).contains(&rule.interval_minutes)
        || rule.origins.len() > 100
    {
        return Err("Проверьте источники, способы отправки и лимиты. / Check sources, delivery methods and limits.".into());
    }
    for origin in &mut rule.origins {
        *origin = employer_url(origin)
            .filter(|u| u.path() == "/" && u.query().is_none() && !origin.contains('#'))
            .ok_or("Укажите HTTPS-адрес сайта без пути. / Enter an HTTPS origin without a path.")?
            .origin()
            .ascii_serialization();
    }
    if !test {
        apply_provider::validate(&tx, rule.letter_provider)?;
        if reviewed.is_none() || reviewed != external_apply::contacts(&tx)? {
            return Err(PROFILE.into());
        }
        if rule.gmail && (sender != Some(&rule.sender) || rule.sender.is_empty()) {
            return Err(ACCOUNT.into());
        }
        resume(&tx, rule.resume_id)?;
    } else if rule.resume_id != 0 {
        resume(&tx, rule.resume_id)?;
    }
    if !rule.gmail || test {
        rule.sender.clear();
    }
    // Never authorize pre-existing previews or queued items with a wider rule.
    clear(&tx)?;
    tx.execute("UPDATE unified_apply_rule SET enabled=1,revision=revision+1,config=?1,contacts=?2,resume_id=nullif(?3,0)",
        params![serde_json::to_string(&rule)?,serde_json::to_string(&reviewed)?,rule.resume_id])?;
    tx.commit()?;
    Ok(())
}

fn clear(tx: &Transaction) -> Result<()> {
    tx.execute(
        "UPDATE unified_apply_job SET status='skipped',review_id=NULL,review_data=NULL,
            message='Настройки изменились. / Settings changed.' WHERE status IN ('queued','review')",
        [],
    )?;
    Ok(())
}
pub(crate) fn pause(db: &mut Connection) -> Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    clear(&tx)?;
    tx.execute(
        "UPDATE unified_apply_rule SET enabled=0,revision=revision+1",
        [],
    )?;
    tx.commit()?;
    Ok(())
}
pub(super) fn reset_collection(tx: &Transaction) -> Result<()> {
    tx.execute_batch("UPDATE unified_apply_rule SET enabled=0,revision=revision+1,config=NULL,contacts=NULL,resume_id=NULL;
        DELETE FROM unified_apply_job;
        DELETE FROM apply_claim WHERE simulated=1;")?;
    Ok(())
}
pub(crate) fn set_mode(db: &mut Connection, test: bool) -> Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if apply_claim::dry_run(&tx)? == test {
        return Ok(());
    }
    clear(&tx)?;
    tx.execute_batch(
        "DELETE FROM apply_claim WHERE simulated=1;
        DELETE FROM external_apply_job WHERE status IN ('queued','checking','deferred');
        DELETE FROM telegram_apply_job WHERE status='queued';",
    )?;
    tx.execute(
        "UPDATE unified_apply_rule SET dry_run=?1,enabled=enabled AND ?1,revision=revision+1,
         test_after_id=coalesce((SELECT max(id) FROM unified_apply_job),0)",
        [test],
    )?;
    tx.execute(
        "UPDATE external_apply_rule SET enabled=enabled AND ?1,revision=revision+1",
        [test],
    )?;
    tx.execute(
        "UPDATE telegram_apply_rule SET enabled=enabled AND ?1,revision=revision+1",
        [test],
    )?;
    tx.commit()?;
    Ok(())
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Work {
    id: i64,
    pub revision: i64,
    provider: Provider,
    pub rule: Rule,
    pub draft: Draft,
    pub recipient: String,
    pub contacts: Contacts,
    pub resume: String,
}

impl Work {
    pub(crate) fn subject(&self) -> String {
        let title = if self.provider == Provider::Telegram {
            let post = crate::telegram::details::visible_text(&self.draft.description);
            let heading = post
                .lines()
                .find(|line| !line.trim().is_empty())
                .unwrap_or_default();
            let clean = crate::apply_letter::clean(heading, 160);
            if clean.is_empty() {
                "CV".to_owned()
            } else {
                clean
            }
        } else {
            self.draft.title.clone()
        };
        [title.as_str(), self.draft.company.trim()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" — ")
    }
    pub(crate) fn email(&self) -> bool {
        !self.recipient.starts_with("https://")
    }
    fn needs_review(&self) -> bool {
        self.rule.require_confirmation || (!self.email() && self.rule.origins.is_empty())
    }
    pub(crate) fn applicant(&self, letter: String) -> Applicant {
        Applicant {
            name: self.contacts.name.clone(),
            email: self.contacts.email.clone(),
            resume: self.resume.clone(),
            letter,
        }
    }
    fn current(&self, db: &Connection, review: Option<&str>) -> Result<bool> {
        let active:bool=db.query_row(
            "SELECT EXISTS(SELECT 1 FROM active_unified_apply j CROSS JOIN unified_apply_rule r
                WHERE j.id=?1 AND j.review_id IS ?2 AND r.revision=?3 AND NOT r.dry_run AND j.recipient=?4)",
            params![self.id,review,self.revision,self.recipient],|r|r.get(0))?;
        if !active
            || external_apply::contacts(db)?.as_ref() != Some(&self.contacts)
            || resume(db, self.rule.resume_id)? != self.resume
        {
            return Ok(false);
        }
        Ok(rejection(db, self.id, &self.draft, &self.rule)?.is_none()
            && matches!(route(&self.rule,self.provider,&self.draft),Ok(Target::Email(ref s)|Target::Form(ref s)) if s==&self.recipient))
    }

    pub(crate) fn candidate(&self, db: &Connection, letter: bool) -> Result<Candidate> {
        if !self.current(db, None)? || !quota(db, &self.rule)? {
            return Err(STALE.into());
        }
        Candidate::read_in(db, &self.draft, letter && self.rule.filters.include_cases)
    }
}

fn quota(db: &Connection, r: &Rule) -> Result<bool> {
    Ok(db.query_row("SELECT count(*) < ?1 AND (?2=0 OR NOT EXISTS(
        SELECT 1 FROM unified_apply_job WHERE status IN ('pending','sent','uncertain') AND attempted_at>unixepoch()-60*?2))
        FROM unified_apply_job WHERE status IN ('pending','sent','uncertain')
        AND attempted_at>=unixepoch('now','localtime','start of day','utc')",
        params![r.daily_limit,r.interval_minutes],|row|row.get(0))?)
}

fn route(rule: &Rule, provider: Provider, draft: &Draft) -> std::result::Result<Target, String> {
    let target = apply_target::resolve(provider.key(), draft)?;
    match &target {
        Target::Email(_) if !rule.gmail => {
            return Err("Отправка через Gmail выключена. / Gmail sending is off.".into());
        }
        Target::Form(_) | Target::Manual(_) if !rule.forms => {
            return Err("Отклики на сайтах выключены. / Website applications are off.".into());
        }
        Target::Form(link)
            if !employer_url(link).is_some_and(|url| {
                rule.origins.is_empty()
                    || rule.origins.contains(&url.origin().ascii_serialization())
            }) =>
        {
            return Err("Сайт вне списка разрешённых. / Site outside the allowed list.".into());
        }
        _ => {}
    }
    Ok(target)
}

fn rejection(db: &Connection, id: i64, draft: &Draft, rule: &Rule) -> Result<Option<String>> {
    if let Some(reason) = rule.filters.rejection(db, draft)? {
        return Ok(Some(reason));
    }
    let local = intake::find_duplicate(db, draft)?;
    let blocked:bool=db.query_row("SELECT
        EXISTS(SELECT 1 FROM application WHERE vacancy_id=?1 AND status<>'planned')
        OR EXISTS(SELECT 1 FROM application_event WHERE vacancy_id=?1 AND status<>'planned')
        OR EXISTS(SELECT 1 FROM document_version WHERE vacancy_id=?1 AND sent_at IS NOT NULL)
        OR EXISTS(SELECT 1 FROM vacancy_inbox WHERE vacancy_id=?1 AND status='hidden')
        OR NOT EXISTS(SELECT 1 FROM unified_apply_job j WHERE j.id=?2 AND j.url=?3 AND (
          (j.provider='telegram' AND EXISTS(SELECT 1 FROM telegram_channel_post p
            WHERE p.channel_id=j.source_id AND p.url=j.url AND p.description=?4 AND p.title=?5 AND (p.dismissed=0 OR ?1 IS NOT NULL)))
          OR (j.provider<>'telegram' AND EXISTS(SELECT 1 FROM vacancy_search_post p WHERE p.search_id=j.source_id AND p.url=j.url AND
            ((p.draft IS NULL AND ?1 IS NOT NULL) OR (json_extract(p.draft,'$.description')=?4 AND json_extract(p.draft,'$.title')=?5 AND json_extract(p.draft,'$.applicationUrl') IS ?6))))))",
        params![local,id,draft.url,draft.description,draft.title,draft.application_url],|r|r.get(0))?;
    Ok(blocked.then(|| apply_claim::DUPLICATE.to_owned()))
}

// Local-only simulations can drain a small batch without waiting 30 seconds
// between every posting. Each iteration still checks the current mode.
pub(crate) fn tick(db: &mut Connection) -> Result<Option<Work>> {
    if !apply_claim::dry_run(db)? {
        return next(db);
    }
    for _ in 0..20 {
        if !db.query_row("SELECT EXISTS(SELECT 1 FROM active_unified_apply WHERE status='queued' AND next_at<=unixepoch())",[],|r|r.get::<_,bool>(0))?{break}
        next(db)?;
    }
    Ok(None)
}

pub(crate) fn next(db: &mut Connection) -> Result<Option<Work>> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let rule = load(&tx)?;
    if !rule.enabled {
        return Ok(None);
    }
    let test = apply_claim::dry_run(&tx)?;
    if !test
        && (!quota(&tx, &rule)?
            || tx.query_row(
                "SELECT count(*)>=10 FROM active_unified_apply WHERE status='review'",
                [],
                |r| r.get::<_, bool>(0),
            )?)
    {
        return Ok(None);
    }
    let row=tx.query_row("SELECT id,provider,draft FROM active_unified_apply WHERE status='queued' AND next_at<=unixepoch() ORDER BY id LIMIT 1",
        [],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?))).optional()?;
    let Some((id, provider, data)) = row else {
        return Ok(None);
    };
    let provider = serde_json::from_value(serde_json::Value::String(provider))?;
    let draft: Draft = serde_json::from_str(&data)?;
    let stop = |tx: Transaction,
                status: &str,
                recipient: &str,
                message: &str|
     -> Result<Option<Work>> {
        tx.execute("UPDATE unified_apply_job SET status=?,recipient=?,message=?,attempted_at=unixepoch() WHERE id=?",
            params![status,recipient,message,id])?;
        tx.commit()?;
        Ok(None)
    };
    if let Some(reason) = rejection(&tx, id, &draft, &rule)? {
        return stop(tx, "skipped", "", &reason);
    }
    let target = match route(&rule, provider, &draft) {
        Ok(target) => target,
        Err(reason) => return stop(tx, "skipped", "", &reason),
    };
    let recipient = match &target {
        Target::Form(s) | Target::Email(s) | Target::Manual(s) => s.clone(),
    };
    let keys = Keys::new(&draft, Some(&recipient))?;
    if keys.blocked(&tx)? {
        return stop(tx, "skipped", &recipient, apply_claim::DUPLICATE);
    }
    if matches!(target, Target::Manual(_)) {
        return stop(
            tx,
            "manual",
            &recipient,
            "Нужен отклик на сайте. / Apply on the website.",
        );
    }
    if test {
        keys.claim(&tx, &draft.url, true)?;
        return stop(tx, "tested", &recipient, apply_claim::TEST);
    }
    let (revision, saved): (i64, String) = tx.query_row(
        "SELECT revision,contacts FROM unified_apply_rule",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let contacts: Contacts = serde_json::from_str(&saved)?;
    if external_apply::contacts(&tx)?.as_ref() != Some(&contacts) {
        return stop(tx, "skipped", &recipient, PROFILE);
    }
    let resume = resume(&tx, rule.resume_id)?;
    tx.execute(
        "UPDATE unified_apply_job SET recipient=?,next_at=unixepoch()+300 WHERE id=?",
        params![recipient, id],
    )?;
    tx.commit()?;
    Ok(Some(Work {
        id,
        revision,
        provider,
        rule,
        draft,
        recipient,
        contacts,
        resume,
    }))
}

pub(crate) fn resolve(db: &Connection, work: &Work, status: &str, message: &str) -> Result<()> {
    db.execute("UPDATE unified_apply_job SET status=?1,message=?2,attempted_at=unixepoch(),next_at=unixepoch()+60
        WHERE id=?3 AND status='queued' AND (SELECT revision FROM unified_apply_rule)=?4",
        params![status,message,work.id,work.revision])?;
    Ok(())
}

pub(crate) fn finish(db: &mut Connection, work: &Work, outcome: &Outcome) -> Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let (status, message) = match outcome {
        Outcome::Sent => ("sent", ""),
        Outcome::Uncertain(s) => ("uncertain", s.as_str()),
        Outcome::Skipped(s) => ("skipped", s.as_str()),
    };
    if tx.execute(
        "UPDATE unified_apply_job SET status=?,message=? WHERE id=? AND status='pending'",
        params![status, message, work.id],
    )? == 1
    {
        if matches!(outcome, Outcome::Sent) {
            let id = match intake::find_duplicate(&tx, &work.draft)? {
                Some(id) => id,
                None => {
                    intake::save_review_in_transaction(&tx, &work.draft, intake::Review::default())?
                        .id
                }
            };
            vacancy_inbox::mark_scheduled(&tx, id, work.provider, &work.draft.url)?;
            documents::record_sent_resume(&tx, id, work.rule.resume_id, &work.resume)?;
        } else if matches!(outcome, Outcome::Skipped(_)) {
            apply_claim::release(&tx, &work.draft.url)?;
        }
    }
    tx.commit()?;
    Ok(())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Snapshot {
    rule: Rule,
    contacts: Option<Contacts>,
    dry_run: bool,
    test_summary: Option<TestSummary>,
    reviews: Vec<Review>,
    history: Vec<serde_json::Value>,
}
#[derive(Serialize)]
struct TestSummary {
    queued: i64,
    email: i64,
    forms: i64,
    manual: i64,
    skipped: i64,
}

pub(crate) fn state(db: &mut Connection) -> Result<Snapshot> {
    let dry_run = apply_claim::dry_run(db)?;
    let test_summary = if dry_run {
        Some(db.query_row(
            "SELECT
            count(*) FILTER (WHERE status='queued'),
            count(*) FILTER (WHERE status='tested' AND recipient NOT LIKE 'https://%'),
            count(*) FILTER (WHERE status='tested' AND recipient LIKE 'https://%'),
            count(*) FILTER (WHERE status='manual'),
            count(*) FILTER (WHERE status='skipped')
            FROM unified_apply_job WHERE id>(SELECT test_after_id FROM unified_apply_rule)",
            [],
            |row| {
                Ok(TestSummary {
                    queued: row.get(0)?,
                    email: row.get(1)?,
                    forms: row.get(2)?,
                    manual: row.get(3)?,
                    skipped: row.get(4)?,
                })
            },
        )?)
    } else {
        None
    };

    let mut stmt=db.prepare("SELECT provider,url,json_extract(draft,'$.title'),json_extract(draft,'$.company'),recipient,status,message,attempted_at
        FROM unified_apply_job WHERE status<>'review' ORDER BY attempted_at DESC,id DESC LIMIT 100")?;
    let history=stmt.query_map([],|r|{
        let string=|i|r.get::<_,String>(i);
        Ok(serde_json::json!({"provider":string(0)?,"url":string(1)?,"title":string(2)?,"company":string(3)?,
        "recipient":string(4)?,"status":string(5)?,"message":string(6)?,"attemptedAt":r.get::<_,i64>(7)?}))
    })?.collect::<rusqlite::Result<_>>()?;
    Ok(Snapshot {
        rule: load(db)?,
        contacts: external_apply::contacts(db)?,
        dry_run,
        test_summary,
        reviews: review::reviews(db)?,
        history,
    })
}

#[cfg(test)]
mod tests;
