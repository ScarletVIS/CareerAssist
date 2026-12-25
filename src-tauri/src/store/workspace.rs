pub(super) mod profile_details;
use super::application_replies::{self, Details};
use super::fit;
use super::{Owner, Result};
use profile_details::ProfileDetails;
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Clone, Debug, Deserialize, Serialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Profile {
    pub name: String,
    pub role: String,
    pub location: String,
    pub work_format: String,
    pub summary: String,
    pub skills: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) details: Option<ProfileDetails>,
}

impl Profile {
    pub(crate) fn position_titles(&self) -> Vec<String> {
        self.details
            .iter()
            .flat_map(|details| &details.positions)
            .map(|position| position.title.clone())
            .collect()
    }

    pub(crate) fn validate_details(&self) -> Result<()> {
        if let Some(details) = &self.details {
            details.validate()?;
        }
        Ok(())
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ProfileSummary {
    name: String,
    family_name: String,
    ready: bool,
}

// The sidebar and automatic applications do not need the list of profile skills.
pub(crate) fn profile_summary(conn: &Connection) -> Result<ProfileSummary> {
    let (mut profile, has_skills, details) = conn.query_row(
        "SELECT name,role,summary,EXISTS(SELECT 1 FROM profile_skill WHERE profile_id=1),details
         FROM profile WHERE id=1",
        [],
        |row| {
            Ok((
                Profile {
                    name: row.get(0)?,
                    role: row.get(1)?,
                    summary: row.get(2)?,
                    ..Default::default()
                },
                row.get::<_, bool>(3)?,
                row.get::<_, String>(4)?,
            ))
        },
    )?;
    profile.details = Some(serde_json::from_str(&details)?);
    Ok(ProfileSummary {
        ready: has_skills || crate::apply_letter::profile_ready(&profile),
        name: profile.name,
        family_name: profile.details.unwrap_or_default().family_name,
    })
}

pub(crate) fn get_profile(conn: &Connection) -> Result<Profile> {
    let mut stmt = conn.prepare(
        "SELECT p.name, p.role, p.location, p.work_format, p.summary, s.name, p.details
         FROM profile p LEFT JOIN profile_skill ps ON ps.profile_id=p.id
         LEFT JOIN skill s ON s.id=ps.skill_id WHERE p.id=1 ORDER BY s.normalized",
    )?;
    let mut rows = stmt.query([])?;
    let first = rows.next()?.ok_or("Профиль отсутствует в базе.")?;
    let details: ProfileDetails = serde_json::from_str(&first.get::<_, String>(6)?)?;
    let mut profile = Profile {
        details: (!details.is_empty()).then_some(details),
        name: first.get(0)?,
        role: first.get(1)?,
        location: first.get(2)?,
        work_format: first.get(3)?,
        summary: first.get(4)?,
        skills: first.get::<_, Option<String>>(5)?.into_iter().collect(),
    };
    while let Some(row) = rows.next()? {
        profile.skills.push(row.get(5)?);
    }
    Ok(profile)
}

pub(crate) fn write_profile(tx: &Transaction, item: &Profile) -> Result<()> {
    item.validate_details()?;
    let details = match &item.details {
        Some(details) => serde_json::to_string(details)?,
        None => "{}".to_owned(),
    };
    tx.execute(
        "INSERT INTO profile(id,name,role,location,work_format,summary,details) VALUES(1,?1,?2,?3,?4,?5,?6)
         ON CONFLICT(id) DO UPDATE SET name=excluded.name, role=excluded.role, location=excluded.location,
         work_format=excluded.work_format, summary=excluded.summary, details=excluded.details",
        params![item.name.trim(), item.role.trim(), item.location.trim(), item.work_format.trim(), item.summary.trim(), details],
    )?;
    Owner::Profile.replace_skills(tx, 1, &item.skills)
}

#[cfg(test)]
pub(crate) fn save_profile(conn: &mut Connection, item: Profile) -> Result<()> {
    save_profile_with_conditions(conn, item, None)
}

pub(crate) fn save_profile_with_conditions(
    conn: &mut Connection,
    mut item: Profile,
    conditions: Option<&fit::Conditions>,
) -> Result<()> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    // Older callers only edit the original fields. Restore uses write_profile
    // directly and replaces the entire record, including absent details.
    if item.details.is_none() {
        item.details = get_profile(&tx)?.details;
    }
    write_profile(&tx, &item)?;
    if let Some(conditions) = conditions {
        fit::save(&tx, None, conditions)?;
    }
    tx.commit()?;
    Ok(())
}

#[derive(Debug, Deserialize, Serialize, Copy, Clone, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Status {
    Planned,
    Applied,
    Interview,
    Offer,
    Closed,
}

impl Status {
    const ALL: [Self; 5] = [
        Self::Planned,
        Self::Applied,
        Self::Interview,
        Self::Offer,
        Self::Closed,
    ];

    fn parse(value: &str) -> Result<Self> {
        Self::ALL
            .into_iter()
            .find(|status| status.as_str() == value)
            .ok_or_else(|| "Неизвестный статус отклика.".into())
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Planned => "planned",
            Self::Applied => "applied",
            Self::Interview => "interview",
            Self::Offer => "offer",
            Self::Closed => "closed",
        }
    }
}

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Application {
    pub vacancy_id: i64,
    pub status: Status,
    pub next_action: String,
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

pub(crate) fn list_applications(conn: &Connection) -> Result<Vec<Application>> {
    let mut stmt = conn.prepare(
        "SELECT vacancy_id,status,next_action FROM application ORDER BY vacancy_id DESC",
    )?;
    let mut rows = stmt.query([])?;
    let mut items = vec![];
    while let Some(row) = rows.next()? {
        let value: String = row.get(1)?;
        let status = Status::parse(&value)?;
        items.push(Application {
            vacancy_id: row.get(0)?,
            status,
            next_action: row.get(2)?,
        });
    }
    Ok(items)
}

pub(crate) fn write_application(conn: &Connection, item: &Application) -> Result<()> {
    conn.execute(
        "INSERT INTO application(vacancy_id,status,next_action) VALUES(?1,?2,?3)
         ON CONFLICT(vacancy_id) DO UPDATE SET status=excluded.status, next_action=excluded.next_action",
        params![item.vacancy_id, item.status.as_str(), item.next_action.trim()],
    )?;
    Ok(())
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Deadline {
    vacancy_id: i64,
    due_date: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Event {
    vacancy_id: i64,
    occurred_at: i64,
    status: Status,
    next_action: String,
    due_date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reply: Option<Details>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct TrackerDetails {
    deadlines: Vec<Deadline>,
    events: Vec<Event>,
}

// Dates are calendar days in the user's locale, without a time or UTC offset.
pub(super) fn validate_date(date: &str) -> Result<()> {
    let bytes = date.as_bytes();
    if bytes.len() == 10
        && bytes.iter().enumerate().all(|(i, b)| {
            if matches!(i, 4 | 7) {
                *b == b'-'
            } else {
                b.is_ascii_digit()
            }
        })
    {
        let year: u32 = date[..4].parse()?;
        let month: u32 = date[5..7].parse()?;
        let day: u32 = date[8..].parse()?;
        let days = match month {
            2 if year.is_multiple_of(4)
                && (!year.is_multiple_of(100) || year.is_multiple_of(400)) =>
            {
                29
            }
            2 => 28,
            4 | 6 | 9 | 11 => 30,
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            _ => 0,
        };
        if year > 0 && (1..=days).contains(&day) {
            return Ok(());
        }
    }
    Err("Введите календарную дату ГГГГ-ММ-ДД / Enter a calendar date YYYY-MM-DD".into())
}

impl TrackerDetails {
    pub(crate) fn validate(&self, tracked: &HashSet<i64>) -> Result<()> {
        let mut seen = HashSet::new();
        for deadline in &self.deadlines {
            if !tracked.contains(&deadline.vacancy_id) || !seen.insert(deadline.vacancy_id) {
                return Err("Срок связан с неизвестным откликом или продублирован.".into());
            }
            validate_date(&deadline.due_date)?;
        }
        for event in &self.events {
            if !tracked.contains(&event.vacancy_id)
                || !(0..=253402300799).contains(&event.occurred_at)
            {
                return Err("Неверная запись журнала отклика.".into());
            }
            if let Some(reply) = &event.reply {
                reply.validate()?;
            }
            if let Some(date) = &event.due_date {
                validate_date(date)?;
            }
        }
        Ok(())
    }
}

pub(crate) fn tracker_details(conn: &Connection) -> Result<TrackerDetails> {
    let deadlines = conn
        .prepare("SELECT vacancy_id,due_date FROM application_deadline ORDER BY vacancy_id")?
        .query_map([], |r| {
            Ok(Deadline {
                vacancy_id: r.get(0)?,
                due_date: r.get(1)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    // ID orders commits even if two saves happen within a second or the system clock changes.
    let mut stmt = conn.prepare("SELECT vacancy_id,occurred_at,status,next_action,due_date,reply FROM application_event ORDER BY id")?;
    let mut rows = stmt.query([])?;
    let mut events = Vec::new();
    while let Some(row) = rows.next()? {
        events.push(Event {
            vacancy_id: row.get(0)?,
            occurred_at: row.get(1)?,
            status: Status::parse(&row.get::<_, String>(2)?)?,
            next_action: row.get(3)?,
            due_date: row.get(4)?,
            reply: row
                .get::<_, Option<String>>(5)?
                .as_deref()
                .map(serde_json::from_str)
                .transpose()?,
        });
    }
    Ok(TrackerDetails { deadlines, events })
}

pub(crate) fn restore_tracker(tx: &Transaction, tracker: &TrackerDetails) -> Result<()> {
    for deadline in &tracker.deadlines {
        tx.execute(
            "INSERT INTO application_deadline(vacancy_id,due_date) VALUES(?1,?2)",
            params![deadline.vacancy_id, deadline.due_date],
        )?;
    }
    for event in &tracker.events {
        let reply = event
            .reply
            .as_ref()
            .map(serde_json::to_string)
            .transpose()?;
        tx.execute("INSERT INTO application_event(vacancy_id,occurred_at,status,next_action,due_date,reply) VALUES(?1,?2,?3,?4,?5,?6)",
            params![event.vacancy_id,event.occurred_at,event.status.as_str(),event.next_action,event.due_date,reply])?;
    }
    Ok(())
}

fn current_deadline(conn: &Connection, id: i64) -> Result<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT due_date FROM application_deadline WHERE vacancy_id=?1",
            [id],
            |r| r.get(0),
        )
        .optional()?)
}

// Called inside the same transaction as any document send that changes an application.
pub(crate) fn record_application(tx: &Transaction, item: &Application) -> Result<()> {
    let due = current_deadline(tx, item.vacancy_id)?;
    record_with_deadline(tx, item, due.as_deref(), None)
}

fn record_with_deadline(
    tx: &Transaction,
    item: &Application,
    due: Option<&str>,
    reply: Option<Details>,
) -> Result<()> {
    if let Some(date) = due {
        validate_date(date)?;
    }
    let unchanged: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM application a LEFT JOIN application_deadline d USING(vacancy_id)
         WHERE a.vacancy_id=?1 AND a.status=?2 AND a.next_action=?3 AND d.due_date IS ?4)",
        params![item.vacancy_id,item.status.as_str(),item.next_action.trim(),due], |r| r.get(0))?;
    if !unchanged {
        write_application(tx, item)?;
        if let Some(date) = due {
            tx.execute(
                "INSERT INTO application_deadline(vacancy_id,due_date) VALUES(?1,?2)
                 ON CONFLICT(vacancy_id) DO UPDATE SET due_date=excluded.due_date",
                params![item.vacancy_id, date],
            )?;
        } else {
            tx.execute(
                "DELETE FROM application_deadline WHERE vacancy_id=?1",
                [item.vacancy_id],
            )?;
        }
    }
    let reply_recorded = match reply {
        Some(details) => application_replies::record_change(tx, item.vacancy_id, details)?,
        None => false,
    };
    if unchanged || reply_recorded {
        return Ok(());
    }
    tx.execute(
        "INSERT INTO application_event(vacancy_id,status,next_action,due_date) VALUES(?1,?2,?3,?4)",
        params![
            item.vacancy_id,
            item.status.as_str(),
            item.next_action.trim(),
            due
        ],
    )?;
    Ok(())
}

pub(crate) fn save_application(conn: &mut Connection, item: Application) -> Result<()> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    record_application(&tx, &item)?;
    tx.commit()?;
    Ok(())
}

pub(crate) fn save_tracked_application(
    conn: &mut Connection,
    item: Application,
    due_date: Option<String>,
    reply: Option<Details>,
) -> Result<()> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    record_with_deadline(&tx, &item, due_date.as_deref(), reply)?;
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tracker_tests;
