use super::{STALE, revision};
use crate::store;
use rusqlite::{Connection, TransactionBehavior, params};
use serde::Deserialize;

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Message {
    internal_date: String,
    #[serde(default)]
    label_ids: Vec<String>,
    payload: Payload,
}

#[derive(Default, Deserialize)]
struct Payload {
    #[serde(default)]
    headers: Vec<Header>,
}

#[derive(Deserialize)]
struct Header {
    name: String,
    value: String,
}

struct Job {
    id: i64,
    title: String,
    company: String,
    applied: i64,
}

fn words(value: &str) -> String {
    let terms = value
        .split(|c: char| !c.is_alphanumeric() && !matches!(c, '+' | '#'))
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    format!(" {terms} ")
}

impl Message {
    pub(super) fn in_window(&self, start: i64, end: i64) -> bool {
        self.internal_date
            .parse::<i64>()
            .is_ok_and(|t| (start..end).contains(&(t / 1000)))
    }

    fn header(&self, name: &str) -> &str {
        self.payload
            .headers
            .iter()
            .find(|h| h.name.eq_ignore_ascii_case(name))
            .map(|h| h.value.as_str())
            .unwrap_or("")
    }

    fn match_job(&self, jobs: &[Job]) -> Option<(i64, i64)> {
        let received = self.internal_date.parse::<i64>().ok()? / 1000;
        if !(1..=8_640_000_000_000).contains(&received)
            || self
                .label_ids
                .iter()
                .any(|label| matches!(label.as_str(), "SENT" | "DRAFT" | "TRASH" | "SPAM"))
            || !matches!(
                self.header("Auto-Submitted").to_ascii_lowercase().as_str(),
                "" | "no"
            )
            || !self.header("List-Unsubscribe").is_empty()
        {
            return None;
        }
        let subject = self.header("Subject").to_lowercase();
        let sender = self.header("From").to_lowercase();
        if sender.is_empty()
            || ["no-reply", "noreply", "do-not-reply"]
                .iter()
                .any(|s| sender.contains(s))
            || [
                "application received",
                "thanks for applying",
                "thank you for applying",
                "we received",
                "отклик получен",
                "ваш отклик доставлен",
                "спасибо за отклик",
                "получили ваше резюме",
                "automatic reply",
                "out of office",
                "автоответ",
            ]
            .iter()
            .any(|s| subject.contains(s))
        {
            return None;
        }
        if !(subject.starts_with("re:")
            || [
                "interview",
                "next steps",
                "rejection",
                "job offer",
                "приглашение",
                "собеседован",
                "интервью",
                "отказ",
                "оффер",
                "ответ на отклик",
            ]
            .iter()
            .any(|term| subject.contains(term)))
        {
            return None;
        }
        let title = words(&subject);
        let origin = words(&sender);
        let mut candidates = jobs.iter().filter(|job| {
            received >= job.applied
                && title.contains(&job.title)
                && (origin.contains(&job.company) || title.contains(&job.company))
        });
        let job = candidates.next()?;
        candidates.next().is_none().then_some((job.id, received))
    }
}

pub(super) fn record(
    conn: &mut Connection,
    collection: &str,
    messages: &[Message],
) -> store::Result<usize> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if revision(&tx)? != collection {
        return Err(STALE.into());
    }
    let jobs = tx
        .prepare(
            "SELECT v.id, v.title, v.company, min(e.occurred_at)
         FROM vacancy v JOIN application a ON v.id=a.vacancy_id
         JOIN application_event e ON e.vacancy_id=v.id AND e.status='applied'
         WHERE a.status IN ('applied','interview','offer')
         GROUP BY v.id",
        )?
        .query_map([], |row| {
            Ok(Job {
                id: row.get(0)?,
                title: words(&row.get::<_, String>(1)?),
                company: words(&row.get::<_, String>(2)?),
                applied: row.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let jobs: Vec<_> = jobs
        .into_iter()
        .filter(|j| j.title.trim().chars().count() >= 3 && j.company.trim().chars().count() >= 2)
        .collect();
    let mut matches: Vec<_> = messages.iter().filter_map(|m| m.match_job(&jobs)).collect();
    matches.sort_unstable();
    let mut count = 0;
    for (id, time) in matches {
        count += tx.execute("INSERT INTO application_reply(vacancy_id,received_at) VALUES(?1,?2) ON CONFLICT DO NOTHING", params![id, time])?;
    }
    tx.commit()?;
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn message(subject: &str) -> Message {
        Message {
            internal_date: "200000".into(),
            payload: Payload {
                headers: vec![
                    Header {
                        name: "From".into(),
                        value: "Jane <jane@acme.co>".into(),
                    },
                    Header {
                        name: "Subject".into(),
                        value: subject.into(),
                    },
                ],
            },
            ..Default::default()
        }
    }

    #[test]
    fn only_matches_unique_new_reply_and_preserves_tracker() {
        let mut conn = store::open(Path::new(":memory:")).unwrap();
        let rev = revision(&conn).unwrap();
        conn.execute_batch("INSERT INTO vacancy(id,title,company) VALUES(1,'Rust developer','Acme');
            INSERT INTO application VALUES(1,'applied','Wait');
            INSERT INTO application_event(vacancy_id,status,next_action,occurred_at) VALUES(1,'applied','Wait',100);").unwrap();
        let sample = || message("Приглашение на интервью · Rust developer");
        let mut sent = sample();
        sent.label_ids.push("SENT".into());
        let mut old = sample();
        old.internal_date = "99000".into();
        assert_eq!(
            record(
                &mut conn,
                &rev,
                &[
                    old,
                    sent,
                    message("Re: application received Rust developer"),
                    message("Re: Java developer")
                ]
            )
            .unwrap(),
            0
        );
        assert!(record(&mut conn, "stale", &[sample()]).is_err());
        assert_eq!(record(&mut conn, &rev, &[sample(), sample()]).unwrap(), 1);
        assert_eq!(record(&mut conn, &rev, &[sample()]).unwrap(), 0);
        conn.execute_batch("DELETE FROM application_reply;
            INSERT INTO vacancy(id,title,company) VALUES(2,'Rust developer','Acme');
            INSERT INTO application VALUES(2,'applied','Wait');
            INSERT INTO application_event(vacancy_id,status,next_action,occurred_at) VALUES(2,'applied','Wait',100);").unwrap();
        assert_eq!(record(&mut conn, &rev, &[sample()]).unwrap(), 0);
    }
}
