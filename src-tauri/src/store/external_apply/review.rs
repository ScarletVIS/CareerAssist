//! Each saved edit gets a fresh ID. Approval can refer only to the displayed snapshot.
use super::*;
use crate::{
    apply_letter::Candidate,
    apply_review::{Review, fingerprint, validate_message},
    external_form::Applicant,
};

#[derive(Serialize, Deserialize)]
pub(crate) struct Prepared {
    pub work: Work,
    pub target: String,
    pub posting: String,
    pub form_page: String,
    pub description: Option<String>,
    pub letter: String,
    pub form_key: String,
    pub candidate_key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub letter_bounds: Option<(usize, usize)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edited_letter: Option<String>,
}

impl Prepared {
    fn bounds(&self) -> (usize, usize) {
        if self.letter.is_empty() {
            return (0, 0);
        }
        // Older previews did not store field limits. The fresh form supplies
        // the exact limits again before a delivery can be reserved.
        self.letter_bounds.unwrap_or((1, 4000))
    }

    pub(crate) fn original_applicant(&self) -> Applicant {
        Applicant {
            name: self.work.contacts.name.clone(),
            email: self.work.contacts.email.clone(),
            resume: self.work.resume.clone(),
            letter: self.letter.clone(),
        }
    }

    fn candidate(&self, conn: &Connection) -> Result<Candidate> {
        let mut draft = self.work.draft.clone();
        if let Some(full) = &self.description {
            draft.description.clone_from(full);
        }
        Candidate::read_in(
            conn,
            &draft,
            !self.letter.is_empty() && self.work.rule.filters.include_cases,
        )
    }

    fn key_for(&self, candidate: &Candidate) -> Result<String> {
        // The original form key includes the generated letter. Bind any
        // replacement to that same form and candidate without changing the original.
        match &self.edited_letter {
            Some(text) => fingerprint(&(candidate, &self.form_key, text)),
            None => fingerprint(candidate),
        }
    }

    pub(super) fn current(&self, conn: &Connection) -> Result<bool> {
        Ok(self.key_for(&self.candidate(conn)?)? == self.candidate_key)
    }

    fn preview(self, id: String) -> Review {
        let (min_length, max_length) = self.bounds();
        let work = self.work;
        Review {
            id,
            title: work.draft.title,
            url: work.hh_url,
            recipient: self.form_page,
            message: self.edited_letter.unwrap_or(self.letter),
            min_length,
            max_length,
            resume: work.resume,
            contacts: format!("{} · {}", work.contacts.name, work.contacts.email),
            description: self.description.unwrap_or(work.draft.description),
        }
    }
}

pub(crate) fn hold(conn: &mut Connection, prepared: &Prepared) -> Result<bool> {
    check(
        conn,
        &prepared.work,
        &prepared.posting,
        Action::Hold(prepared),
    )
}

const ACTIVE: &str = "FROM external_apply_job j
    JOIN external_apply_search a ON a.search_id=j.search_id
    JOIN vacancy_search s ON s.id=a.search_id
    CROSS JOIN external_apply_rule r
    WHERE j.status='checking' AND j.review_id IS NOT NULL AND r.enabled=1 AND r.require_confirmation=1
      AND s.enabled=1 AND s.stopped=0 AND s.provider='hh'";
const LIMIT: usize = 10;

pub(super) fn full(conn: &Connection) -> Result<bool> {
    Ok(
        conn.query_row(&format!("SELECT count(*) >= {LIMIT} {ACTIVE}"), [], |r| {
            r.get(0)
        })?,
    )
}

pub(crate) fn reviews(conn: &Connection) -> Result<Vec<Review>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT j.review_id,j.review_data {ACTIVE} ORDER BY j.attempted_at,j.rowid LIMIT {LIMIT}",
    ))?;
    let mut rows = stmt.query([])?;
    let mut items = Vec::new();
    while let Some(row) = rows.next()? {
        let data: Prepared = serde_json::from_str(&row.get::<_, String>(1)?)?;
        items.push(data.preview(row.get(0)?));
    }
    Ok(items)
}

pub(crate) fn pending_review(conn: &Connection, id: &str) -> Result<Prepared> {
    let json = conn.query_row(
        &format!("SELECT j.review_data {ACTIVE} AND j.review_id=?1"),
        [id], |row| row.get::<_, String>(0),
    ).optional()?.ok_or("Отклик больше не ожидает подтверждения. / This application is no longer awaiting review.")?;
    Ok(serde_json::from_str(&json)?)
}

pub(crate) fn edit_review(conn: &mut Connection, id: &str, message: &str) -> Result<String> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let mut prepared = pending_review(&tx, id)?;
    let (minimum, maximum) = prepared.bounds();
    validate_message(message, minimum, maximum)?;
    let candidate = prepared.candidate(&tx)?;
    if prepared.key_for(&candidate)? != prepared.candidate_key {
        return Err("Профиль или кейсы изменились. / The profile or examples have changed.".into());
    }
    let current = prepared
        .edited_letter
        .as_deref()
        .unwrap_or(&prepared.letter);
    if current == message {
        return Ok(id.to_owned());
    }
    prepared.edited_letter = (message != prepared.letter).then(|| message.to_owned());
    prepared.candidate_key = prepared.key_for(&candidate)?;
    let new_id = tx.query_row(
        "UPDATE external_apply_job SET review_id=lower(hex(randomblob(16))),review_data=?2
         WHERE review_id=?1 AND status='checking' RETURNING review_id",
        params![id, serde_json::to_string(&prepared)?],
        |row| row.get(0),
    )?;
    tx.commit()?;
    Ok(new_id)
}

pub(crate) fn decline(conn: &Connection, id: &str) -> Result<()> {
    if conn.execute(
        "UPDATE external_apply_job SET status='skipped',attempted_at=unixepoch(),message='Пропущено при проверке. / Skipped during review.'
         WHERE review_id=?1 AND status='checking'", [id],
    )? == 0 {
        return Err("Отклик больше не ожидает подтверждения. / This application is no longer awaiting review.".into());
    }
    Ok(())
}

pub(crate) fn approve(conn: &mut Connection, id: &str, prepared: &Prepared) -> Result<bool> {
    check(
        conn,
        &prepared.work,
        &prepared.posting,
        Action::Approve(id, prepared),
    )
}
