use super::Result;
use rusqlite::{Connection, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Kind {
    None,
    #[default]
    Received,
    Question,
    Invitation,
    Assignment,
    Offer,
    Rejection,
    Other,
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Stage {
    Screening,
    Hr,
    Technical,
    Assignment,
    Final,
}

#[derive(Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Details {
    // Replies in backups through v16 had only a vacancy ID and timestamp.
    #[serde(default)]
    kind: Kind,
    #[serde(skip_serializing_if = "Option::is_none")]
    stage: Option<Stage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    note: Option<String>,
}

impl Details {
    pub(super) fn validate(&self) -> Result<()> {
        if self.kind == Kind::None && (self.stage.is_some() || self.note.is_some()) {
            return Err(
                "У снятой отметки не может быть деталей. / Cleared replies cannot have details."
                    .into(),
            );
        }
        if self
            .note
            .as_ref()
            .is_some_and(|note| note.chars().count() > 2000)
        {
            return Err("Комментарий к ответу не должен превышать 2000 символов. / Reply notes are limited to 2000 characters.".into());
        }
        Ok(())
    }
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Reply {
    vacancy_id: i64,
    received_at: i64,
    #[serde(flatten)]
    details: Details,
}

pub(crate) fn list(conn: &Connection) -> Result<Vec<Reply>> {
    let mut stmt = conn.prepare(
        "SELECT vacancy_id,received_at,details FROM application_reply ORDER BY vacancy_id",
    )?;
    let mut rows = stmt.query([])?;
    let mut replies = Vec::new();
    while let Some(row) = rows.next()? {
        replies.push(Reply {
            vacancy_id: row.get(0)?,
            received_at: row.get(1)?,
            details: serde_json::from_str(&row.get::<_, String>(2)?)?,
        });
    }
    Ok(replies)
}

// The application and deadline are already up to date in the same transaction.
// A reply change records one combined event, even if the status changed too.
pub(super) fn record_change(
    tx: &Transaction,
    vacancy_id: i64,
    mut details: Details,
) -> Result<bool> {
    details.validate()?;
    details.note = details
        .note
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty());
    let snapshot = serde_json::to_string(&details)?;
    let changed = if details.kind == Kind::None {
        tx.execute(
            "DELETE FROM application_reply WHERE vacancy_id=?1",
            [vacancy_id],
        )?
    } else {
        tx.execute(
            "INSERT INTO application_reply(vacancy_id,details) VALUES (?1,?2)
             ON CONFLICT(vacancy_id) DO UPDATE SET details=excluded.details
             WHERE application_reply.details<>excluded.details",
            params![vacancy_id, snapshot],
        )?
    };
    if changed > 0 {
        tx.execute(
            "INSERT INTO application_event(vacancy_id,status,next_action,due_date,reply)
             SELECT vacancy_id,status,next_action,due_date,?2 FROM application
             LEFT JOIN application_deadline USING(vacancy_id) WHERE vacancy_id=?1",
            params![vacancy_id, snapshot],
        )?;
    }
    Ok(changed > 0)
}

pub(crate) fn set(conn: &mut Connection, vacancy_id: i64, replied: bool) -> Result<()> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let (exists, marked): (bool, bool) = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM application WHERE vacancy_id=?1),
                EXISTS(SELECT 1 FROM application_reply WHERE vacancy_id=?1)",
        [vacancy_id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    if !exists {
        return Err("Отклик не найден. / Application not found.".into());
    }
    // A repeated boolean mark must not overwrite a more specific classification.
    if replied != marked {
        let details = Details {
            kind: if replied { Kind::Received } else { Kind::None },
            ..Default::default()
        };
        record_change(&tx, vacancy_id, details)?;
    }
    tx.commit()?;
    Ok(())
}

pub(super) fn validate(replies: &[Reply], applications: &HashSet<i64>) -> Result<()> {
    let mut seen = HashSet::new();
    for reply in replies {
        reply.details.validate()?;
        if reply.details.kind == Kind::None
            || !applications.contains(&reply.vacancy_id)
            || !seen.insert(reply.vacancy_id)
            || !(1..=8_640_000_000_000).contains(&reply.received_at)
        {
            return Err(
                "Некорректная отметка ответа в резервной копии. / Invalid reply in backup.".into(),
            );
        }
    }
    Ok(())
}

pub(super) fn restore(tx: &Transaction, replies: &[Reply]) -> Result<()> {
    let mut insert = tx.prepare(
        "INSERT INTO application_reply(vacancy_id,received_at,details) VALUES (?1,?2,?3)",
    )?;
    for reply in replies {
        insert.execute(params![
            reply.vacancy_id,
            reply.received_at,
            serde_json::to_string(&reply.details)?
        ])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn marking_a_reply_is_idempotent_and_keeps_the_application_intact() {
        let mut db = crate::store::open(Path::new(":memory:")).unwrap();
        db.execute_batch(
            "INSERT INTO vacancy(id,title,company) VALUES (1,'Engineer','Workshop');
             INSERT INTO application(vacancy_id,status,next_action) VALUES(1,'applied','Wait');
             INSERT INTO application_reply(vacancy_id,received_at) VALUES(1,42);",
        )
        .unwrap();
        set(&mut db, 1, true).unwrap();
        assert_eq!(
            list(&db).unwrap(),
            [Reply {
                vacancy_id: 1,
                received_at: 42,
                details: Details::default(),
            }]
        );
        set(&mut db, 1, false).unwrap();
        assert!(list(&db).unwrap().is_empty());
        assert!(set(&mut db, 2, true).is_err());
        assert_eq!(
            crate::store::workspace::list_applications(&db).unwrap()[0].next_action,
            "Wait"
        );
    }
}
