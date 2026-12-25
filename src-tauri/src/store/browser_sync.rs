//! Read-only hh.ru observations. Never infer a tracker transition from a status label.
use super::{Result, workspace};
use crate::catalog_identity;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

const INVALID: &str = "Некорректные данные отклика hh.ru. / Invalid hh.ru application data.";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Observation {
    external_id: String,
    vacancy_id: String,
    title: String,
    company: String,
    status: String,
    #[serde(default)]
    is_application: bool,
    #[serde(default)]
    messages: Vec<Message>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Message {
    id: String,
    author: String,
    text: String,
    time: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StatusEvent {
    status: String,
    observed_at: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Entry {
    external_id: String,
    hh_vacancy_id: String,
    vacancy_id: Option<i64>,
    title: String,
    company: String,
    status: String,
    updated_at: i64,
    history: Vec<StatusEvent>,
    messages: Vec<Message>,
}

fn valid_id(id: &str) -> bool {
    !id.trim().is_empty() && id.len() <= 256 && !id.chars().any(char::is_control)
}

impl Observation {
    pub(crate) fn discard_messages(&mut self) {
        self.messages.clear();
    }

    fn validate(&self) -> Result<()> {
        if !valid_id(&self.external_id)
            || self
                .external_id
                .strip_prefix("vacancy:")
                .is_some_and(|id| id != self.vacancy_id)
            || !self
                .vacancy_id
                .parse::<u64>()
                .is_ok_and(|id| id > 0 && id.to_string() == self.vacancy_id)
            || self.title.trim().is_empty()
            || self.title.chars().count() > 1024
            || self.company.chars().count() > 1024
            || self.status.trim().is_empty()
            || self.status.chars().count() > 512
            || self.messages.iter().any(|m| {
                !valid_id(&m.id)
                    || m.text.trim().is_empty()
                    || m.text.chars().count() > 32_768
                    || m.author.chars().count() > 1024
                    || m.time.chars().count() > 256
            })
        {
            return Err(INVALID.into());
        }
        Ok(())
    }
}

// A single pass over source URLs, not one collection scan per thread. The same
// vacancy may have several equivalent addresses. A second local ID is ambiguous.
fn local_links(conn: &Connection, items: &[Observation]) -> Result<HashMap<String, Option<i64>>> {
    const PREFIX: &str = "https://hh.ru/vacancy/";
    let wanted: HashSet<_> = items.iter().map(|item| item.vacancy_id.as_str()).collect();
    let mut links = HashMap::new();
    if wanted.is_empty() {
        return Ok(links);
    }
    let mut query = conn.prepare(
        "SELECT id,url FROM vacancy_origin WHERE url LIKE '%/vacancy/%'
         UNION ALL SELECT vacancy_id,value FROM vacancy_exchange_key
             WHERE kind='url' AND value LIKE '%/vacancy/%'",
    )?;
    let mut rows = query.query([])?;
    while let Some(row) = rows.next()? {
        let id = row.get::<_, i64>(0)?;
        let url = row.get_ref(1)?.as_str()?;
        // Most scheduled-search URLs are already canonical.
        let key;
        let hh_id = match url.strip_prefix(PREFIX) {
            Some(raw) if raw.bytes().all(|b| b.is_ascii_digit()) => raw,
            _ => {
                key = catalog_identity::url_key(url);
                let Some(id) = key.as_deref().and_then(|url| url.strip_prefix(PREFIX)) else {
                    continue;
                };
                id
            }
        };
        if wanted.contains(hh_id) {
            let target = links.entry(hh_id.to_string()).or_insert(Some(id));
            if *target != Some(id) {
                *target = None;
            }
        }
    }
    Ok(links)
}

fn save_thread(
    tx: &Transaction<'_>,
    item: &Observation,
    external_id: &str,
    local_id: Option<i64>,
    now: i64,
) -> Result<bool> {
    let previous = tx
        .query_row(
            "SELECT hh_vacancy_id,status FROM hh_thread WHERE external_id=?1",
            [external_id],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )
        .optional()?;
    if previous
        .as_ref()
        .is_some_and(|(id, _)| id != &item.vacancy_id)
    {
        return Err(INVALID.into());
    }
    let mut changed = tx.execute(
        "INSERT INTO hh_thread(external_id,hh_vacancy_id,vacancy_id,title,company,status)
         VALUES(?1,?2,?3,?4,?5,?6) ON CONFLICT(external_id) DO UPDATE SET
             vacancy_id=excluded.vacancy_id,title=excluded.title,company=excluded.company,status=excluded.status
         WHERE vacancy_id IS NOT excluded.vacancy_id OR title<>excluded.title
            OR company<>excluded.company OR status<>excluded.status",
        params![external_id,item.vacancy_id,local_id,item.title,item.company,item.status],
    )? != 0;
    if previous.is_none_or(|(_, status)| status != item.status) {
        tx.execute(
            "INSERT INTO hh_status_event(thread_id,status,observed_at) VALUES(?1,?2,?3)",
            params![external_id, item.status, now],
        )?;
    }

    // The visible chat may be a partial window. Never remove a missing message
    // or re-notify when only its relative timestamp changed.
    let mut insert = tx.prepare_cached(
        "INSERT INTO hh_message(thread_id,message_id,author,body,displayed_time)
         VALUES(?1,?2,?3,?4,?5) ON CONFLICT(thread_id,message_id) DO UPDATE SET
             author=excluded.author,body=excluded.body,displayed_time=excluded.displayed_time
         WHERE author<>excluded.author OR body<>excluded.body",
    )?;
    for message in &item.messages {
        changed |= insert.execute(params![
            external_id,
            message.id,
            message.author,
            message.text,
            message.time
        ])? != 0;
    }
    if item.is_application
        && let Some(vacancy_id) = local_id
        && !tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM application WHERE vacancy_id=?1)",
            [vacancy_id],
            |r| r.get::<_, bool>(0),
        )?
    {
        workspace::record_application(
            tx,
            &workspace::Application {
                vacancy_id,
                status: workspace::Status::Applied,
                next_action: String::new(),
            },
        )?;
        changed = true;
    }
    if changed {
        tx.execute(
            "UPDATE hh_thread SET updated_at=?2 WHERE external_id=?1",
            params![external_id, now],
        )?;
    }
    Ok(changed)
}

// A layout without topic identifiers cannot distinguish multiple conversations
// about one posting. Resolve against the whole scan and the pre-scan cache.
#[derive(Default)]
struct Threads {
    incoming: usize,
    cached: Vec<String>,
}

fn promote(tx: &Transaction<'_>, previous: &str, topic: &str) -> Result<()> {
    // Move children before deleting the fallback so foreign keys stay valid.
    tx.execute(
        "INSERT INTO hh_thread(external_id,hh_vacancy_id,vacancy_id,title,company,status,updated_at)
         SELECT ?2,hh_vacancy_id,vacancy_id,title,company,status,updated_at
         FROM hh_thread WHERE external_id=?1",
        [previous, topic],
    )?;
    tx.execute(
        "UPDATE hh_status_event SET thread_id=?2 WHERE thread_id=?1",
        [previous, topic],
    )?;
    tx.execute(
        "UPDATE hh_message SET thread_id=?2 WHERE thread_id=?1",
        [previous, topic],
    )?;
    tx.execute("DELETE FROM hh_thread WHERE external_id=?1", [previous])?;
    Ok(())
}

pub(crate) fn record(
    tx: &Transaction<'_>,
    revision: &str,
    items: &[Observation],
) -> Result<(usize, bool)> {
    let mut threads = HashMap::<&str, Threads>::new();
    for item in items {
        item.validate()?;
        threads.entry(&item.vacancy_id).or_default().incoming += 1;
    }
    let (current, now) = tx.query_row(
        "SELECT revision=?1,unixepoch() FROM collection_restore_state WHERE singleton=1",
        [revision],
        |r| Ok((r.get::<_, bool>(0)?, r.get::<_, i64>(1)?)),
    )?;
    if !current {
        return Err("Коллекция изменилась. Подключите hh.ru повторно. / Collection changed. Reconnect hh.ru.".into());
    }
    let mut query = tx.prepare("SELECT hh_vacancy_id,external_id FROM hh_thread")?;
    let mut rows = query.query([])?;
    while let Some(row) = rows.next()? {
        if let Some(group) = threads.get_mut(row.get_ref(0)?.as_str()?) {
            group.cached.push(row.get(1)?);
        }
    }
    let links = local_links(tx, items)?;
    let mut changed = HashSet::new();
    let mut partial = false;
    for item in items {
        let group = &threads[item.vacancy_id.as_str()];
        let mut key = item.external_id.as_str();
        if key.starts_with("vacancy:") {
            if group.incoming > 1 || group.cached.len() > 1 {
                partial = true;
                continue;
            }
            if let Some(previous) = group.cached.first() {
                key = previous;
            }
        } else if let Some(previous) = group.cached.iter().find(|id| id.starts_with("vacancy:")) {
            if group.incoming == 1 && group.cached.len() == 1 {
                promote(tx, previous, key)?;
            } else {
                // Preserve ambiguous old history without assigning it to either topic.
                partial = true;
            }
        }
        let local_id = links.get(&item.vacancy_id).copied().flatten();
        if save_thread(tx, item, key, local_id, now)? {
            changed.insert(key);
        }
    }
    Ok((changed.len(), partial))
}

pub(crate) fn clear(tx: &Transaction<'_>) -> Result<()> {
    tx.execute("DELETE FROM hh_thread", [])?;
    Ok(())
}

pub(crate) fn list(conn: &Connection) -> Result<Vec<Entry>> {
    let mut events = conn
        .prepare("SELECT status,observed_at FROM hh_status_event WHERE thread_id=?1 ORDER BY id")?;
    let mut messages = conn.prepare(
        "SELECT message_id,author,body,displayed_time FROM hh_message WHERE thread_id=?1 ORDER BY id",
    )?;
    let mut threads = conn.prepare(
        "SELECT external_id,hh_vacancy_id,vacancy_id,title,company,status,updated_at
         FROM hh_thread ORDER BY updated_at DESC,rowid",
    )?;
    let entries = threads.query_map([], |r| {
        let id = r.get::<_, String>(0)?;
        let history = events
            .query_map([&id], |row| {
                Ok(StatusEvent {
                    status: row.get(0)?,
                    observed_at: row.get(1)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        let messages = messages
            .query_map([&id], |row| {
                Ok(Message {
                    id: row.get(0)?,
                    author: row.get(1)?,
                    text: row.get(2)?,
                    time: row.get(3)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(Entry {
            external_id: id,
            hh_vacancy_id: r.get(1)?,
            vacancy_id: r.get(2)?,
            title: r.get(3)?,
            company: r.get(4)?,
            status: r.get(5)?,
            updated_at: r.get(6)?,
            history,
            messages,
        })
    })?;
    Ok(entries.collect::<rusqlite::Result<_>>()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store;
    use serde_json::json;
    use std::path::Path;

    fn revision(conn: &Connection) -> String {
        conn.query_row("SELECT revision FROM collection_restore_state", [], |r| {
            r.get(0)
        })
        .unwrap()
    }

    fn sync(conn: &mut Connection, items: &[Observation]) -> Result<usize> {
        let (count, partial) = scan(conn, items)?;
        assert!(!partial);
        Ok(count)
    }

    fn scan(conn: &mut Connection, items: &[Observation]) -> Result<(usize, bool)> {
        let tx = conn.transaction()?;
        let changed = record(&tx, &revision(&tx), items)?;
        tx.commit()?;
        Ok(changed)
    }

    fn observation(thread: &str, vacancy: &str) -> Observation {
        serde_json::from_value(json!({
            "externalId": thread, "vacancyId": vacancy, "title":"Engineer", "company":"Example",
            "status":"Просмотрен", "isApplication":true,
            "messages":[{"id":"m1","author":"Recruiter","text":"Private reply","time":"10:12"}]
        }))
        .unwrap()
    }

    fn application_count(db: &Connection) -> i64 {
        db.query_row("SELECT count(*) FROM application_event", [], |r| r.get(0))
            .unwrap()
    }

    #[test]
    fn only_unique_hh_links_create_a_tracker_record_and_only_for_outgoing_applications() {
        let mut db = store::open(Path::new(":memory:")).unwrap();
        db.execute_batch(
            "INSERT INTO vacancy VALUES(1,'Engineer','Example'),(2,'Engineer','Example'),(3,'Engineer','Example');
             INSERT INTO vacancy_intake(vacancy_id,title,company,skills,description,url)
             VALUES(1,'Engineer','Example','[]','','https://krasnoyarsk.hh.ru/vacancy/117?from=test'),
                   (2,'Engineer','Example','[]','','https://hh.ru.fake.example/vacancy/11');
             INSERT INTO vacancy_exchange_key VALUES
                 ('url','https://hh.ru/vacancy/117',1),
                 ('url','https://hh.ru/vacancy/201',2),
                 ('url','https://hh.ru/vacancy/202',3),
                 ('url','https://hh.ru/vacancy/202',1);",
        ).unwrap();
        let mut invite = observation("invitation", "201");
        invite.is_application = false;
        let items = [
            observation("origin", "117"),
            invite,
            observation("duplicate", "202"),
            observation("unknown", "11"),
        ];
        assert_eq!(sync(&mut db, &items).unwrap(), 4);
        assert_eq!(sync(&mut db, &items).unwrap(), 0);
        let entries = list(&db).unwrap();
        let link = |thread: &str| {
            entries
                .iter()
                .find(|e| e.external_id == thread)
                .unwrap()
                .vacancy_id
        };
        assert_eq!(link("origin"), Some(1));
        assert_eq!(link("invitation"), Some(2));
        assert_eq!(link("duplicate"), None);
        assert_eq!(link("unknown"), None);
        assert_eq!(application_count(&db), 1);
        assert_eq!(
            workspace::list_applications(&db).unwrap()[0].status,
            workspace::Status::Applied
        );
        store::delete_job(&mut db, 1).unwrap();
        let items = list(&db).unwrap();
        assert_eq!(
            items
                .iter()
                .find(|e| e.external_id == "origin")
                .unwrap()
                .vacancy_id,
            None
        );
        assert_eq!(application_count(&db), 0);
    }

    fn linked_fixture() -> Connection {
        let db = store::open(Path::new(":memory:")).unwrap();
        db.execute_batch(
            "INSERT INTO vacancy VALUES(3,'Engineer','Example');
             INSERT INTO skill VALUES(1,'Rust','rust');
             INSERT INTO vacancy_skill VALUES(3,1);
             INSERT INTO vacancy_exchange_key VALUES('url','https://hh.ru/vacancy/44',3);",
        )
        .unwrap();
        db
    }

    #[test]
    fn fallback_and_topic_are_the_same_conversation_in_either_direction() {
        let mut db = linked_fixture();
        let fallback = observation("vacancy:44", "44");
        assert_eq!(sync(&mut db, &[fallback]).unwrap(), 1);
        let mut topic = observation("topic:88", "44");
        topic.messages.clear();
        assert_eq!(sync(&mut db, &[topic]).unwrap(), 0);
        let mut unseen_id = observation("vacancy:44", "44");
        unseen_id.status = "Приглашение".into();
        unseen_id.messages[0].id = "m2".into();
        assert_eq!(sync(&mut db, &[unseen_id]).unwrap(), 1);
        let entries = list(&db).unwrap();
        assert_eq!(entries.len(), 1);
        let entry = &entries[0];
        assert_eq!(entry.external_id, "topic:88");
        assert_eq!(entry.history.len(), 2);
        assert_eq!(entry.history[0].status, "Просмотрен");
        assert_eq!(entry.history[1].status, "Приглашение");
        assert_eq!(entry.messages.len(), 2);
        assert_eq!(entry.messages[0].id, "m1");
        assert_eq!(entry.messages[1].id, "m2");
        assert_eq!(application_count(&db), 1);
    }

    #[test]
    fn ambiguous_fallback_never_overwrites_or_merges_explicit_topics() {
        let mut db = linked_fixture();
        let mut ambiguous = observation("vacancy:44", "44");
        ambiguous.status = "Отказ".into();
        let batch = [
            ambiguous,
            observation("topic:9", "44"),
            observation("topic:8", "44"),
        ];
        assert_eq!(scan(&mut db, &batch).unwrap(), (2, true));
        assert_eq!(scan(&mut db, &batch[..1]).unwrap(), (0, true));
        let entries = list(&db).unwrap();
        assert_eq!(entries.len(), 2);
        assert!(
            entries
                .iter()
                .all(|entry| entry.status == "Просмотрен" && entry.history.len() == 1)
        );
        assert_eq!(sync(&mut db, &batch[1..]).unwrap(), 0);
    }

    #[test]
    fn old_fallback_is_not_promoted_to_the_first_of_two_new_topics() {
        let mut db = linked_fixture();
        sync(&mut db, &[observation("vacancy:44", "44")]).unwrap();
        let mut topics = [observation("topic:8", "44"), observation("topic:9", "44")];
        for topic in &mut topics {
            topic.messages.clear();
        }
        assert_eq!(scan(&mut db, &topics).unwrap(), (2, true));
        let entries = list(&db).unwrap();
        assert!(
            entries
                .iter()
                .filter(|e| e.external_id.starts_with("topic:"))
                .all(|e| e.messages.is_empty())
        );
        assert_eq!(
            entries
                .iter()
                .find(|e| e.external_id == "vacancy:44")
                .unwrap()
                .messages
                .len(),
            1
        );
    }

    #[test]
    fn connection_changes_queue_only_previous_profiles_and_rollback_is_atomic() {
        let mut db = linked_fixture();
        db.execute_batch(
            "INSERT INTO hh_connection VALUES(1,'one',0,0,0,0,0);
             UPDATE hh_connection SET profile='one',automatic=1;
             INSERT INTO hh_connection VALUES(1,'two',0,0,0,0,0)
             ON CONFLICT(singleton) DO UPDATE SET profile=excluded.profile;",
        )
        .unwrap();
        let tx = db.transaction().unwrap();
        tx.execute("DELETE FROM hh_connection", []).unwrap();
        tx.rollback().unwrap();
        assert_eq!(
            db.query_row(
                "SELECT group_concat(profile) FROM hh_retired_profile",
                [],
                |r| r.get::<_, String>(0)
            )
            .unwrap(),
            "one"
        );
        db.execute("DELETE FROM hh_connection", []).unwrap();
        assert_eq!(
            db.query_row("SELECT count(*) FROM hh_retired_profile", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            2
        );
    }

    #[test]
    fn reopening_keeps_each_conversation_and_one_local_application_per_vacancy() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hh.sqlite");
        let mut db = store::open(&path).unwrap();
        db.execute_batch(
            "INSERT INTO vacancy VALUES(3,'Engineer','Example');
             INSERT INTO vacancy_exchange_key VALUES('url','https://hh.ru/vacancy/44',3);",
        )
        .unwrap();
        let mut newest = observation("topic:2", "44");
        newest.status = "Приглашение".into();
        let batch = [newest, observation("topic:1", "44")];
        assert_eq!(sync(&mut db, &batch).unwrap(), 2);
        assert_eq!(application_count(&db), 1);
        drop(db);

        let mut db = store::open(&path).unwrap();
        assert_eq!(sync(&mut db, &batch).unwrap(), 0);
        let rows = list(&db).unwrap();
        assert_eq!(rows.len(), 2);
        assert!(
            rows.iter()
                .all(|e| e.history.len() == 1 && e.messages.len() == 1)
        );
        assert_eq!(rows[0].status, "Приглашение");
        assert_eq!(rows[1].status, "Просмотрен");
    }

    #[test]
    fn changing_status_or_messages_never_changes_a_manual_application_or_its_deadline() {
        let mut db = linked_fixture();
        let manual = workspace::Application {
            vacancy_id: 3,
            status: workspace::Status::Interview,
            next_action: "Confirm".into(),
        };
        workspace::save_tracked_application(&mut db, manual, Some("2030-01-02".into()), None)
            .unwrap();
        store::application_replies::set(&mut db, 3, true).unwrap();
        let before = store::backup::export(&mut db).unwrap();
        let mut item = observation("chat", "44");
        assert_eq!(sync(&mut db, std::slice::from_ref(&item)).unwrap(), 1);
        item.messages[0].time = "Yesterday".into();
        assert_eq!(sync(&mut db, std::slice::from_ref(&item)).unwrap(), 0);
        item.messages[0].text = "Updated".into();
        assert_eq!(sync(&mut db, std::slice::from_ref(&item)).unwrap(), 1);
        item.discard_messages();
        item.status = "Отказ".into();
        assert_eq!(sync(&mut db, std::slice::from_ref(&item)).unwrap(), 1);
        assert_eq!(sync(&mut db, &[item]).unwrap(), 0);
        let e = list(&db).unwrap().pop().unwrap();
        assert_eq!(
            e.history
                .iter()
                .map(|event| event.status.as_str())
                .collect::<Vec<_>>(),
            ["Просмотрен", "Отказ"]
        );
        assert_eq!(e.messages.len(), 1);
        assert_eq!(e.messages[0].text, "Updated");
        assert_eq!(store::backup::export(&mut db).unwrap(), before);
        let tx = db.transaction().unwrap();
        clear(&tx).unwrap();
        tx.commit().unwrap();
        assert!(list(&db).unwrap().is_empty());
        assert_eq!(store::backup::export(&mut db).unwrap(), before);
    }

    #[test]
    fn failed_batch_rolls_back_tracker_and_cache_and_restore_rejects_the_old_session() {
        let mut db = linked_fixture();
        db.execute_batch("INSERT INTO hh_connection VALUES(1,'local-only-profile',1,1,0,100,0);")
            .unwrap();
        let old = revision(&db);
        assert!(
            sync(
                &mut db,
                &[observation("chat", "44"), observation("chat", "45")]
            )
            .is_err()
        );
        assert!(list(&db).unwrap().is_empty());
        assert_eq!(application_count(&db), 0);
        assert!(sync(&mut db, &[observation("chat", "44/not-a-vacancy")]).is_err());
        let saved = store::backup::export(&mut db).unwrap();
        assert!(!saved.contains("local-only-profile"));
        sync(&mut db, &[observation("chat", "44")]).unwrap();
        assert!(
            !store::backup::export(&mut db)
                .unwrap()
                .contains("Private reply")
        );
        store::backup::restore(&mut db, &saved).unwrap();
        let tx = db.transaction().unwrap();
        assert!(record(&tx, &old, &[observation("chat", "44")]).is_err());
        assert_eq!(
            tx.query_row("SELECT profile FROM hh_retired_profile", [], |r| r
                .get::<_, String>(0))
                .unwrap(),
            "local-only-profile"
        );
        for table in [
            "hh_connection",
            "hh_thread",
            "hh_message",
            "hh_status_event",
            "application",
        ] {
            let count: i64 = tx
                .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
                .unwrap();
            assert_eq!(count, 0, "{table}");
        }
    }
}
