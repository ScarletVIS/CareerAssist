//! Shared by all delivery channels. Check and claim inside the same IMMEDIATE
//! transaction as the pending transition. A crash must never unlock a POST.
use super::{Result, apply_filters::normalize, intake::Draft, workspace};
use crate::{
    apply_review::fingerprint,
    catalog_identity::{telegram_link, url_key},
};
use rusqlite::{Connection, Transaction, params};

pub(super) const DUPLICATE: &str =
    "Вакансия уже обработана или скрыта. / This job was already handled or hidden.";
pub(super) const TEST: &str = "Тестовый режим. Отправки не было. / Test mode. Nothing sent.";

pub(crate) fn dry_run(db: &Connection) -> Result<bool> {
    Ok(db.query_row("SELECT dry_run FROM unified_apply_rule", [], |r| r.get(0))?)
}
pub(crate) fn check_mode(db: &Connection, expected: bool) -> Result<()> {
    if dry_run(db)? != expected {
        return Err("Режим отправки изменился. Заново откройте автоотклики. / Sending mode changed. Reopen automatic applications.".into());
    }
    Ok(())
}

// Direct form links and links to the same posting can arrive via different boards.
fn posting_key(raw: &str) -> Option<String> {
    let key = url_key(raw)?;
    if let Some(parent) = key.strip_suffix("/apply")
        && let Some((section, id)) = parent.rsplit_once('/')
        && !id.is_empty()
        && ["/jobs", "/job", "/vacancies", "/vacancy", "/positions"]
            .iter()
            .any(|p| section.ends_with(p))
    {
        return Some(parent.to_owned());
    }
    Some(key)
}

pub(super) struct Keys(Vec<String>);
impl Keys {
    pub(super) fn new(draft: &Draft, destination: Option<&str>) -> Result<Self> {
        Self::from_parts(&draft.url, &draft.description, destination)
    }
    fn from_parts(url: &str, description: &str, destination: Option<&str>) -> Result<Self> {
        let mut keys = vec![posting_key(url).unwrap_or_else(|| url.into())];
        keys.extend(telegram_link(Some(url), description).and_then(|u| posting_key(&u)));
        keys.extend(destination.and_then(posting_key));
        // Match complete reposts, never a shared mailbox, company or a title alone.
        let text = normalize(description);
        if text.chars().count() >= 50 {
            keys.push(format!("text:{}", fingerprint(&text)?));
        }
        keys.sort();
        keys.dedup();
        Ok(Self(keys))
    }
    pub(super) fn include_page(&mut self, url: &str) {
        if reqwest::Url::parse(url)
            .is_ok_and(|u| u.query().is_some() || u.path().trim_matches('/').contains('/'))
        {
            self.include_url(url);
        }
    }
    pub(super) fn include_url(&mut self, url: &str) {
        if let Some(key) = posting_key(url)
            && !self.0.contains(&key)
        {
            self.0.push(key)
        }
    }
    pub(super) fn blocked(&self, db: &Connection) -> Result<bool> {
        for key in &self.0 {
            if db.query_row(
                "SELECT EXISTS(SELECT 1 FROM apply_claim WHERE identity=?)",
                [key],
                |r| r.get::<_, bool>(0),
            )? || workspace::tracker_blocks_source(db, key)?
            {
                return Ok(true);
            }
        }
        Ok(false)
    }
    pub(super) fn claim(&self, tx: &Transaction, owner: &str, simulated: bool) -> Result<()> {
        check_mode(tx, simulated)?;
        for key in &self.0 {
            tx.execute(
                "INSERT INTO apply_claim(identity,owner,simulated) VALUES(?,?,?)",
                params![key, owner, simulated],
            )?;
        }
        Ok(())
    }
}
pub(super) fn release(tx: &Transaction, owner: &str) -> Result<()> {
    tx.execute(
        "DELETE FROM apply_claim WHERE owner=? AND simulated=0",
        [owner],
    )?;
    Ok(())
}

pub(super) fn backfill(tx: &Transaction) -> Result<()> {
    let mut stmt=tx.prepare("SELECT post_url,description,NULL FROM telegram_apply_job
        WHERE status IN ('pending','sent','uncertain') UNION ALL
        SELECT hh_url,CASE WHEN json_valid(draft) THEN coalesce(json_extract(draft,'$.description'),'') ELSE '' END,destination
        FROM external_apply_job WHERE status IN ('pending','sent','uncertain')")?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let url: String = row.get(0)?;
        let keys = Keys::from_parts(
            &url,
            &row.get::<_, String>(1)?,
            row.get::<_, Option<String>>(2)?.as_deref(),
        )?;
        for key in keys.0 {
            tx.execute(
                "INSERT OR IGNORE INTO apply_claim(identity,owner,simulated) VALUES(?,?,0)",
                params![key, url],
            )?;
        }
    }
    Ok(())
}
