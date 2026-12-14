use super::Result;
use rusqlite::{Connection, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Reply {
    vacancy_id: i64,
    received_at: i64,
}

pub(crate) fn list(conn: &Connection) -> Result<Vec<Reply>> {
    Ok(conn
        .prepare("SELECT vacancy_id,received_at FROM application_reply ORDER BY vacancy_id")?
        .query_map([], |row| {
            Ok(Reply {
                vacancy_id: row.get(0)?,
                received_at: row.get(1)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn set(conn: &mut Connection, vacancy_id: i64, replied: bool) -> Result<()> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let exists: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM application WHERE vacancy_id=?1)",
        [vacancy_id],
        |row| row.get(0),
    )?;
    if !exists {
        return Err("Отклик не найден. / Application not found.".into());
    }
    if replied {
        tx.execute(
            "INSERT INTO application_reply(vacancy_id) VALUES (?1) ON CONFLICT DO NOTHING",
            [vacancy_id],
        )?;
    } else {
        tx.execute(
            "DELETE FROM application_reply WHERE vacancy_id=?1",
            [vacancy_id],
        )?;
    }
    tx.commit()?;
    Ok(())
}

pub(super) fn validate(replies: &[Reply], applications: &HashSet<i64>) -> Result<()> {
    let mut seen = HashSet::new();
    for reply in replies {
        if !applications.contains(&reply.vacancy_id)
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
    let mut insert =
        tx.prepare("INSERT INTO application_reply(vacancy_id,received_at) VALUES (?1,?2)")?;
    for reply in replies {
        insert.execute(params![reply.vacancy_id, reply.received_at])?;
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
             INSERT INTO application_reply VALUES(1,42);",
        )
        .unwrap();
        set(&mut db, 1, true).unwrap();
        assert_eq!(
            list(&db).unwrap(),
            [Reply {
                vacancy_id: 1,
                received_at: 42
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
