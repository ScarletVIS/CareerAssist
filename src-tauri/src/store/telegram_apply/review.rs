//! Local edits replace the preview ID. A decision always uses the saved caption.
use super::*;
use crate::apply_review::{Review, fingerprint, validate_message};

const MIN_LENGTH: usize = 1;
const MAX_LENGTH: usize = 1024;

const STALE: &str =
    "Отклик устарел или уже обработан. / The application changed or was already processed.";
const WAIT: &str = "Достигнут дневной лимит или ещё не прошёл интервал между откликами. / The daily limit or time between applications prevents sending now.";

// The résumé, post and account are already stored locally. Bind them and the
// personal facts used by the model to this message without copying the profile.
#[derive(Serialize, Deserialize)]
struct Preview {
    recipient: String,
    message: String,
    fingerprint: String,
}

pub(crate) fn stage_review(
    conn: &mut Connection,
    work: &Work,
    recipient: &str,
    message: &str,
    candidate: &Candidate,
) -> Result<()> {
    if !work.require_confirmation || crate::telegram_apply::recipient_for(work)? != recipient {
        return Err(STALE.into());
    }
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if eligible(&tx, work, recipient, None)?.is_some() {
        if candidate != &Candidate::read_in(&tx, &work.draft(), work.include_cases)? {
            skip(&tx, work, crate::apply_letter::CHANGED)?;
        } else {
            let preview = Preview {
                recipient: recipient.into(),
                message: message.into(),
                fingerprint: fingerprint(&(work, candidate, recipient, message))?,
            };
            tx.execute(
                "UPDATE telegram_apply_job SET review_id=lower(hex(randomblob(16))),
                 review_data=?1,attempted_at=unixepoch()
                 WHERE post_url=?2 AND status='queued' AND review_id IS NULL",
                params![serde_json::to_string(&preview)?, work.post_url],
            )?;
        }
    }
    tx.commit()?;
    Ok(())
}

pub(crate) fn reviews(conn: &Connection) -> Result<Vec<Review>> {
    let mut stmt = conn.prepare(&format!(
        "{WORK} AND r.require_confirmation=1 AND j.review_id IS NOT NULL
         ORDER BY j.attempted_at,j.rowid LIMIT 10"
    ))?;
    let mut rows = stmt.query([])?;
    let mut items = Vec::new();
    while let Some(row) = rows.next()? {
        let work = read_work(row)?;
        let preview: Preview = serde_json::from_str(&row.get::<_, String>(13)?)?;
        items.push(Review {
            id: row.get(12)?,
            title: work.title,
            url: work.post_url,
            recipient: format!("@{}", preview.recipient),
            message: preview.message,
            min_length: MIN_LENGTH,
            max_length: MAX_LENGTH,
            resume: work.resume,
            contacts: format!("Telegram #{}", work.account_id),
            description: work.description,
        });
    }
    Ok(items)
}

pub(crate) fn decline(conn: &Connection, id: &str) -> Result<()> {
    if conn.execute(
        "UPDATE telegram_apply_job SET status='skipped',attempted_at=unixepoch(),
         message='Отклонено пользователем. / Declined by user.'
         WHERE review_id=?1 AND status='queued'",
        [id],
    )? != 1
    {
        return Err(STALE.into());
    }
    Ok(())
}

pub(crate) struct Approved {
    pub work: Work,
    pub recipient: String,
    pub message: String,
}

fn pending(tx: &Transaction, id: &str) -> Result<(Work, Preview)> {
    let (work, data) = tx
        .query_row(
            &format!("{WORK} AND r.require_confirmation=1 AND j.review_id=?1"),
            [id],
            |r| Ok((read_work(r)?, r.get::<_, String>(13)?)),
        )
        .optional()?
        .ok_or(STALE)?;
    Ok((work, serde_json::from_str(&data)?))
}

fn current_candidate(
    tx: &Transaction,
    work: &Work,
    preview: &Preview,
) -> Result<Option<Candidate>> {
    let candidate = Candidate::read_in(tx, &work.draft(), work.include_cases)?;
    let unchanged: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM telegram_channel_post
                       WHERE channel_id=?1 AND url=?2 AND description=?3)",
        params![work.channel_id, work.post_url, work.description],
        |row| row.get(0),
    )?;
    if !unchanged
        || crate::telegram_apply::recipient_for(work).as_ref() != Ok(&preview.recipient)
        || fingerprint(&(work, &candidate, &preview.recipient, &preview.message))?
            != preview.fingerprint
    {
        return Ok(None);
    }
    Ok(Some(candidate))
}

pub(crate) fn edit_review(conn: &mut Connection, id: &str, message: &str) -> Result<String> {
    validate_message(message, MIN_LENGTH, MAX_LENGTH)?;
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let (work, mut preview) = pending(&tx, id)?;
    let candidate = current_candidate(&tx, &work, &preview)?.ok_or(STALE)?;
    if preview.message == message {
        return Ok(id.into());
    }
    preview.message = message.into();
    preview.fingerprint = fingerprint(&(&work, &candidate, &preview.recipient, message))?;
    // Editing consumes no quota. Approval still rechecks the time and daily limit.
    let new_id = tx
        .query_row(
            "UPDATE telegram_apply_job SET review_id=lower(hex(randomblob(16))),review_data=?1
         WHERE review_id=?2 AND status='queued'
         RETURNING review_id",
            params![serde_json::to_string(&preview)?, id],
            |row| row.get(0),
        )
        .optional()?
        .ok_or(STALE)?;
    tx.commit()?;
    Ok(new_id)
}

pub(crate) fn approve(conn: &mut Connection, id: &str) -> Result<Approved> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let (work, preview) = pending(&tx, id)?;
    let ready: bool = tx.query_row(
        &format!("SELECT {DELIVERY_ALLOWED} FROM telegram_apply_rule r"),
        [],
        |r| r.get(0),
    )?;
    if !ready {
        return Err(WAIT.into());
    }
    if current_candidate(&tx, &work, &preview)?.is_none() {
        dismiss(&tx, &work, STALE, Some(id))?;
        tx.commit()?;
        return Err(STALE.into());
    }
    let reserved = reserve_checked(&tx, &work, &preview.recipient, Some(id))?;
    tx.commit()?;
    if !reserved {
        return Err(STALE.into());
    }
    Ok(Approved {
        work,
        recipient: preview.recipient,
        message: preview.message,
    })
}
