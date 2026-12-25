use super::*;

#[derive(Serialize, Deserialize)]
pub(crate) struct Prepared {
    pub work: Work,
    pub letter: String,
    pub edited: Option<String>,
    pub bounds: (usize, usize),
    pub candidate_key: String,
    pub form_key: Option<String>,
    pub posting: String,
    pub page: String,
}

impl Prepared {
    pub(crate) fn message(&self) -> &str {
        self.edited.as_deref().unwrap_or(&self.letter)
    }

    fn unchanged(&self, db: &Connection) -> Result<bool> {
        let candidate = Candidate::read_in(
            db,
            &self.work.draft,
            !self.letter.is_empty() && self.work.rule.filters.include_cases,
        )?;
        Ok(self.candidate_key == fingerprint(&candidate)?)
    }

    fn preview(self, id: String) -> Review {
        let message = self.message().to_owned();
        let w = self.work;
        let title = if w.email() {
            w.subject()
        } else {
            w.draft.title.clone()
        };
        let contacts = if w.email() {
            format!("Gmail · {}", w.rule.sender)
        } else {
            format!("{} · {}", w.contacts.name, w.contacts.email)
        };
        Review {
            id,
            title,
            url: w.draft.url,
            recipient: self.page,
            message,
            min_length: self.bounds.0,
            max_length: self.bounds.1,
            resume: w.resume,
            contacts,
            description: w.draft.description,
        }
    }
}

pub(super) fn reviews(db: &Connection) -> Result<Vec<Review>> {
    let mut stmt=db.prepare("SELECT review_id,review_data FROM active_unified_apply WHERE status='review' ORDER BY id LIMIT 10")?;
    let mut rows = stmt.query([])?;
    let mut out = vec![];
    while let Some(row) = rows.next()? {
        let p: Prepared = serde_json::from_str(&row.get::<_, String>(1)?)?;
        out.push(p.preview(row.get(0)?));
    }
    Ok(out)
}

pub(crate) fn pending(db: &Connection, id: &str) -> Result<Prepared> {
    let data = db
        .query_row(
            "SELECT review_data FROM active_unified_apply WHERE review_id=?",
            [id],
            |r| r.get::<_, String>(0),
        )
        .optional()?
        .ok_or(STALE)?;
    Ok(serde_json::from_str(&data)?)
}

pub(crate) fn edit_review(db: &mut Connection, id: &str, message: &str) -> Result<String> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let mut p = pending(&tx, id)?;
    crate::apply_review::validate_message(message, p.bounds.0, p.bounds.1)?;
    if !p.unchanged(&tx)? || !p.work.current(&tx, Some(id))? {
        return Err(STALE.into());
    }
    if p.message() == message {
        return Ok(id.to_owned());
    }
    p.edited = Some(message.into());
    let key=tx.query_row("UPDATE unified_apply_job SET review_id=lower(hex(randomblob(16))),review_data=? WHERE review_id=? RETURNING review_id",
        params![serde_json::to_string(&p)?,id],|r|r.get(0))?;
    tx.commit()?;
    Ok(key)
}
pub(crate) fn decline(db: &Connection, id: &str) -> Result<()> {
    if db.execute(
        "UPDATE unified_apply_job SET status='skipped',review_id=NULL,review_data=NULL,
        message='Пропущено при проверке. / Skipped during review.' WHERE review_id=?",
        [id],
    )? == 0
    {
        return Err(STALE.into());
    }
    Ok(())
}

// Only a successful pending transition permits a network submission. A review
// never consumes quota. The decision is bound to a single-use preview ID.
pub(crate) fn reserve_or_hold(db: &mut Connection, p: &Prepared, id: Option<&str>) -> Result<bool> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let w = &p.work;
    if !quota(&tx, &w.rule)? {
        return Err(LIMIT.into());
    }
    let mut keys = Keys::new(&w.draft, Some(&p.posting))?;
    keys.include_url(&w.recipient);
    keys.include_page(&p.page);
    let reason = if !w.current(&tx, id)? || !p.unchanged(&tx)? {
        Some(STALE)
    } else if keys.blocked(&tx)? {
        Some(apply_claim::DUPLICATE)
    } else {
        None
    };
    if let Some(reason) = reason {
        tx.execute("UPDATE unified_apply_job SET status='skipped',message=?,review_id=NULL,review_data=NULL
            WHERE id=? AND status IN ('queued','review') AND review_id IS ?",params![reason,w.id,id])?;
        tx.commit()?;
        if id.is_some() {
            return Err(reason.into());
        }
        return Ok(false);
    }
    if w.needs_review() && id.is_none() {
        tx.execute("UPDATE unified_apply_job SET status='review',review_id=lower(hex(randomblob(16))),review_data=?,message=''
            WHERE id=? AND status='queued'",params![serde_json::to_string(p)?,w.id])?;
        tx.commit()?;
        return Ok(false);
    }
    if w.needs_review()!=id.is_some() || tx.execute("UPDATE unified_apply_job SET status='pending',attempted_at=unixepoch(),message='',
        review_id=NULL,review_data=NULL WHERE id=? AND status IN ('queued','review') AND review_id IS ?",params![w.id,id])?!=1{
        return Err(STALE.into())
    }
    keys.claim(&tx, &w.draft.url, false)?;
    tx.commit()?;
    Ok(true)
}
