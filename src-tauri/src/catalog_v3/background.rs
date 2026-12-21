//! Both directions start at the moment of consent. The desktop timer requests
//! one bounded step at a time. Session loss drops both cursors and consent.
use super::*;
use std::collections::HashSet;

// 10 cards of up to 64 KiB plus the envelope stay below the 1 MiB HTTP limit.
const OUTGOING: usize = 10;
const INCOMING: usize = 20;

pub(super) struct Progress {
    after: i64,
    cursor: String,
    // Don't resubmit a manual publication or import our own upsert events.
    manual: HashSet<i64>,
    own: HashSet<i64>,
}

impl Progress {
    pub(super) fn record(&mut self, local: i64, remote: i64) {
        if local > self.after {
            self.manual.insert(local);
        }
        self.own.insert(remote);
    }
}

#[derive(Default, Serialize)]
pub(crate) struct Stats {
    imported: usize,
    published: usize,
    skipped: usize,
    more: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Delta {
    events: Vec<Event>,
    next_cursor: String,
    has_more: bool,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
enum Event {
    Upsert { vacancy: serde_json::Value },
    Withdrawn { id: i64 },
}

fn high_water(conn: &Connection) -> Result<i64> {
    conn.query_row("SELECT COALESCE(MAX(id),0) FROM vacancy", [], |row| {
        row.get(0)
    })
    .map_err(|_| "collection")
}

struct Outbox {
    after: i64,
    requests: Vec<(String, Card)>,
    more: bool,
    skipped: usize,
}

fn outbox(conn: &mut Connection, current: &Installation, progress: &Progress) -> Result<Outbox> {
    let tx = conn.transaction().map_err(|_| "collection")?;
    if !current.active()
        || !crate::browser_profiles::revision(&tx).is_ok_and(|r| r == current.collection)
    {
        return Err(UNAUTHORIZED);
    }
    // save_board_post adds an inbox marker when it commits the posting.
    // An external application can also mark a pasted HH duplicate, but records
    // the sent document in the same transaction. Keep such jobs manual-only.
    let mut candidates = tx
        .prepare_cached(
            "SELECT v.id,q.provider FROM vacancy v JOIN vacancy_intake i ON i.vacancy_id=v.id
         JOIN vacancy_inbox q ON q.vacancy_id=v.id
         WHERE v.id > ?1
         AND NOT EXISTS (SELECT 1 FROM catalog_vacancy c WHERE c.vacancy_id=v.id)
         AND NOT EXISTS (SELECT 1 FROM publication_pending p WHERE p.vacancy_id=v.id)
         AND q.status IN ('new','favorite') AND q.provider IN ('hh','greenhouse','lever')
         AND NOT EXISTS (SELECT 1 FROM archived_vacancy a WHERE a.vacancy_id=v.id)
         AND NOT EXISTS (SELECT 1 FROM document_version d WHERE d.vacancy_id=v.id AND d.sent_at IS NOT NULL)
         ORDER BY v.id LIMIT ?2",
        )
        .map_err(|_| "collection")?
        .query_map([progress.after, OUTGOING as i64 + 1], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
        })
        .map_err(|_| "collection")?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|_| "collection")?;
    let more = candidates.len() > OUTGOING;
    candidates.truncate(OUTGOING);
    let after = if more {
        candidates[OUTGOING - 1].0
    } else {
        high_water(&tx)?.max(progress.after)
    };
    let mut requests = Vec::new();
    let mut skipped = 0;
    for (id, provider) in candidates {
        if progress.manual.contains(&id) {
            continue;
        }
        if !valid_id(id) || catalog_publish::local_only(&tx, id).map_err(|_| "collection")? {
            skipped += 1;
            continue;
        }
        match store::catalog::v3::automatic_snapshot(&tx, id).map_err(|_| "collection")? {
            Some(card) if provider == card.source && card.valid() && !contains_contacts(&card) => {
                requests.push((current.request_id(&card)?, card));
            }
            _ => skipped += 1,
        }
    }
    Ok(Outbox {
        after,
        requests,
        more,
        skipped,
    })
}

impl Outbox {
    fn payload(&self) -> serde_json::Value {
        let items: Vec<_> = self
            .requests
            .iter()
            .map(|(id, card)| json!({"requestId":id, "vacancy":card}))
            .collect();
        json!({"items":items})
    }

    fn acknowledge(
        &self,
        results: Vec<Receipt>,
        progress: &mut Progress,
        stats: &mut Stats,
    ) -> Result<()> {
        // Check the whole response before advancing. If a response is lost,
        // unchanged cards reproduce the same request IDs on the next pass.
        if results.len() != self.requests.len()
            || results
                .iter()
                .zip(&self.requests)
                .any(|(result, (key, _))| !result.valid(key))
        {
            return Err(INVALID);
        }
        for result in results {
            if let Some(id) = result.id {
                if result.status != "existing" {
                    progress.own.insert(id);
                    stats.published += 1;
                }
            } else {
                stats.skipped += 1;
            }
        }
        progress.after = self.after;
        progress.manual.retain(|id| *id > self.after);
        stats.more = self.more;
        stats.skipped += self.skipped;
        Ok(())
    }
}

fn receive(
    conn: &mut Connection,
    origin: &str,
    collection: &str,
    progress: &mut Progress,
    page: Delta,
    stats: &mut Stats,
) -> Result<()> {
    let mut consumed = Vec::new();
    for event in page.events {
        let raw = match event {
            // Never delete a user's copy or application when a listing disappears.
            Event::Withdrawn { id } if valid_id(id) => {
                consumed.push(id);
                continue;
            }
            Event::Withdrawn { .. } => return Err(INVALID),
            Event::Upsert { vacancy } => vacancy,
        };
        if raw["source"] == "demo" {
            continue;
        }
        let Listing::Full(entry) = serde_json::from_value::<Listing>(raw).map_err(|_| INVALID)?
        else {
            continue;
        };
        if !valid_id(entry.id) || !entry.card.valid() {
            return Err(INVALID);
        }
        if progress.own.contains(&entry.id) {
            consumed.push(entry.id);
            continue;
        }
        if contains_contacts(&entry.card) {
            stats.skipped += 1;
            continue;
        }
        // import() checks the revision inside each SQLite transaction and
        // preserves existing cards. A failed page can be replayed from its start.
        match store::catalog::v3::import(conn, origin, entry.id, entry.card, collection) {
            Ok(saved) if !saved.existing => stats.imported += 1,
            Ok(_) => (),
            Err(error) if error.is::<store::catalog::v3::ImportConflict>() => stats.skipped += 1,
            Err(_) => return Err("import_failed"),
        }
    }
    for id in consumed {
        progress.own.remove(&id);
    }
    progress.cursor = page.next_cursor;
    stats.more |= page.has_more;
    Ok(())
}

impl Pilot {
    async fn delta(
        &self,
        db: &Collection,
        session: &mut Option<Installation>,
        cursor: Option<&str>,
    ) -> Result<Delta> {
        let route = if let Some(cursor) = cursor {
            let mut url = reqwest::Url::parse(self.base()?).map_err(|_| INVALID)?;
            url.query_pairs_mut()
                .append_pair("cursor", cursor)
                .append_pair("limit", &INCOMING.to_string());
            format!("/vacancies/changes?{}", url.query().ok_or(INVALID)?)
        } else {
            "/vacancies/changes?start=now".to_owned()
        };
        let bytes = self.request(db, session, Method::GET, &route, None).await?;
        let page: Delta = serde_json::from_slice(&bytes).map_err(|_| INVALID)?;
        if page.events.len() > INCOMING
            || !cursor_ok(&page.next_cursor)
            || (cursor.is_none() && (!page.events.is_empty() || page.has_more))
            || ((page.has_more || !page.events.is_empty()) && cursor == Some(&page.next_cursor))
        {
            return Err(INVALID);
        }
        Ok(page)
    }

    pub(super) async fn automatic(
        &self,
        db: &Collection,
        enabled: bool,
        consent: bool,
    ) -> Result<()> {
        let mut session = self.session.lock().await;
        if !enabled {
            if let Some(current) = session.as_mut() {
                current.automatic = None;
            }
            return Ok(());
        }
        if !authorized(&mut session, db) {
            return Err(UNAUTHORIZED);
        }
        let current = session.as_ref().ok_or(UNAUTHORIZED)?;
        if !consent || !current.enabled {
            return Err("consent_required");
        }
        if current.automatic.is_some() {
            return Ok(());
        }
        let cursor = self.delta(db, &mut session, None).await?.next_cursor;
        let current = session.as_mut().ok_or(UNAUTHORIZED)?;
        let conn = db.lock().map_err(|_| "collection")?;
        current.automatic = Some(Progress {
            after: high_water(&conn)?,
            cursor,
            manual: HashSet::new(),
            own: HashSet::new(),
        });
        Ok(())
    }

    async fn step(&self, db: &Collection, session: &mut Option<Installation>) -> Result<Stats> {
        let current = session.as_ref().ok_or(UNAUTHORIZED)?;
        if !current.enabled {
            return Err("consent_required");
        }
        let progress = current.automatic.as_ref().ok_or("consent_required")?;
        let outgoing = {
            let mut conn = db.lock().map_err(|_| "collection")?;
            outbox(&mut conn, current, progress)?
        };
        let results = if outgoing.requests.is_empty() {
            vec![]
        } else {
            let response = self
                .request(
                    db,
                    session,
                    Method::POST,
                    "/vacancies/batch",
                    Some(&outgoing.payload()),
                )
                .await?;
            serde_json::from_slice::<Batch>(&response)
                .map_err(|_| INVALID)?
                .results
        };
        let mut stats = Stats::default();
        let progress = session
            .as_mut()
            .and_then(|s| s.automatic.as_mut())
            .ok_or("consent_required")?;
        outgoing.acknowledge(results, progress, &mut stats)?;
        let cursor = progress.cursor.clone();
        let page = self.delta(db, session, Some(&cursor)).await?;
        let current = session.as_mut().ok_or(UNAUTHORIZED)?;
        let mut conn = db.lock().map_err(|_| "collection")?;
        let origin = self.base()?.strip_suffix("/api/v3").ok_or("unavailable")?;
        receive(
            &mut conn,
            origin,
            &current.collection,
            current.automatic.as_mut().ok_or("consent_required")?,
            page,
            &mut stats,
        )?;
        Ok(stats)
    }

    pub(super) async fn sync(&self, db: &Collection) -> Result<Stats> {
        let mut session = self.session.lock().await;
        if !authorized(&mut session, db) {
            return Err(UNAUTHORIZED);
        }
        let response = self.step(db, &mut session).await;
        if matches!(response, Err("cursor_expired"))
            && let Some(current) = session.as_mut()
        {
            current.automatic = None;
        }
        if matches!(response, Err(UNAUTHORIZED)) || !authorized(&mut session, db) {
            *session = None;
            return Err(UNAUTHORIZED);
        }
        response
    }
}

#[cfg(test)]
use store::scheduled_sources::{self, Provider};

#[cfg(test)]
fn queue_post(
    conn: &mut Connection,
    provider: Provider,
    query: &str,
    job: &store::intake::Draft,
) -> i64 {
    let settings = scheduled_sources::Settings {
        id: None,
        provider,
        linkedin_mode: None,
        name: "Example".into(),
        query: query.into(),
        filter: String::new(),
        interval: 30,
        limit: 10,
    };
    let id = scheduled_sources::save(conn, &settings, 1).unwrap().id;
    let claim = store::vacancy_searches::claim(conn, id, 1, false)
        .unwrap()
        .unwrap();
    store::vacancy_searches::finish(conn, &claim, 2, std::slice::from_ref(job), None).unwrap();
    id
}

#[cfg(test)]
fn save_hh(conn: &mut Connection, job: &store::intake::Draft) -> i64 {
    let id = queue_post(conn, Provider::Hh, &job.title, job);
    assert!(
        scheduled_sources::save_board_post(
            conn,
            Provider::Hh,
            id,
            job,
            job,
            store::intake::Review::default()
        )
        .unwrap()
    );
    high_water(conn).unwrap()
}

#[cfg(test)]
fn posting(num: i64) -> store::intake::Draft {
    store::intake::Draft {
        title: format!("Engineer {num}"),
        company: format!("Example {num}"),
        url: format!("https://hh.ru/vacancy/{num}"),
        description: format!("Create data tools and services for product {num}."),
        skills: vec!["Rust".into()],
        application_url: None,
        published_at: None,
        metadata: None,
    }
}

#[cfg(test)]
fn add(conn: &mut Connection, num: i64) -> i64 {
    save_hh(conn, &posting(num))
}

#[cfg(test)]
pub(super) async fn live(writer: &Pilot, db: &Collection, reader: &Pilot, second: &Collection) {
    assert_eq!(
        writer.automatic(db, true, false).await,
        Err("consent_required")
    );
    assert_eq!(writer.sync(db).await.err(), Some("consent_required"));
    add(&mut db.lock().unwrap(), 5001);
    writer.automatic(db, true, true).await.unwrap();
    reader.automatic(second, true, true).await.unwrap();
    add(&mut db.lock().unwrap(), 5002);
    store::intake::save(&mut db.lock().unwrap(), &posting(5003)).unwrap();
    writer.automatic(db, true, true).await.unwrap();
    let sent = writer.sync(db).await.unwrap();
    assert_eq!((sent.published, sent.imported), (1, 0));
    let received = reader.sync(second).await.unwrap();
    assert_eq!((received.published, received.imported), (0, 1));
    assert_eq!(reader.sync(second).await.unwrap().imported, 0);
    assert_eq!(reader.list(second, None).await.unwrap().data.len(), 2);
    let jobs = store::vacancy_choices(&second.lock().unwrap()).unwrap();
    assert!(jobs.iter().any(|j| j.title == "Engineer 5002"));
    assert!(!jobs.iter().any(|j| j.title == "Engineer 5001"));
    reader.automatic(second, false, false).await.unwrap();
    assert_eq!(reader.sync(second).await.err(), Some("consent_required"));
}

#[cfg(test)]
mod tests {
    use super::*;
    fn setup() -> (Connection, Installation, Progress) {
        let conn = store::open(std::path::Path::new(":memory:")).unwrap();
        let current = Installation::test(crate::browser_profiles::revision(&conn).unwrap());
        let progress = Progress {
            after: 0,
            cursor: "c.0".into(),
            own: HashSet::new(),
            manual: HashSet::new(),
        };
        (conn, current, progress)
    }

    #[test]
    fn exclude_private_archived_queued_imported_and_manual() {
        let (mut conn, current, mut progress) = setup();
        for n in 1..=9 {
            assert_eq!(add(&mut conn, n), n);
        }
        conn.execute_batch("UPDATE vacancy_age SET added_at=1 WHERE vacancy_id=1;
            UPDATE vacancy_inbox SET status='hidden' WHERE vacancy_id=2;
            INSERT INTO publication_pending(site,vacancy_id) VALUES('https://example.org',3);
            INSERT INTO catalog_vacancy(site,remote_id,vacancy_id,description) VALUES('https://example.org',4,4,'');
            UPDATE vacancy_intake SET reviewed_description='mail@example.com' WHERE vacancy_id=5;
            UPDATE vacancy_intake SET url='https://himalayas.app/jobs/42' WHERE vacancy_id=6;
            UPDATE vacancy_intake SET reviewed_url='https://hh.ru/vacancy/12' WHERE vacancy_id=7;").unwrap();
        progress.record(8, 42);
        let batch = outbox(&mut conn, &current, &progress).unwrap();
        assert_eq!(batch.requests.len(), 1);
        assert_eq!(batch.requests[0].1.title, "Engineer 9");
        assert_eq!(batch.skipped, 3);
        assert!(!batch.payload().to_string().contains("mail@example.com"));
    }

    #[test]
    fn sent_application_does_not_make_a_pasted_duplicate_public() {
        let (mut conn, current, progress) = setup();
        let mut manual = posting(55);
        manual.description = "Private notes for the interview".into();
        let id = store::intake::save(&mut conn, &manual).unwrap().id;
        // external_apply::record_sent can attach an inbox marker to an existing job.
        conn.execute(
            "INSERT INTO vacancy_inbox(vacancy_id,provider,status) VALUES(?1,'hh','new')",
            [id],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO document_version(vacancy_id,kind,body,sent_at) VALUES(?1,'resume','Example',1)",
            [id],
        )
        .unwrap();
        let batch = outbox(&mut conn, &current, &progress).unwrap();
        assert!(batch.requests.is_empty());
    }

    #[test]
    fn scheduled_public_posts_are_eligible_only_after_save_and_with_matching_provider() {
        for (provider, query, url, source) in [
            (Provider::Hh, "Rust", "https://hh.ru/vacancy/42", "hh"),
            (
                Provider::Greenhouse,
                "https://job-boards.greenhouse.io/team",
                "https://job-boards.greenhouse.io/team/jobs/42",
                "greenhouse",
            ),
            (
                Provider::Lever,
                "https://jobs.lever.co/team",
                "https://jobs.lever.co/team/01234567-89ab-4cde-b012-3456789abcde",
                "lever",
            ),
        ] {
            let (mut conn, current, progress) = setup();
            let job = store::intake::Draft {
                title: "Engineer".into(),
                company: "Example".into(),
                url: url.into(),
                description: "Build and support data tools.".into(),
                skills: vec!["Rust".into()],
                application_url: None,
                published_at: None,
                metadata: None,
            };
            let id = queue_post(&mut conn, provider, query, &job);
            assert!(
                outbox(&mut conn, &current, &progress)
                    .unwrap()
                    .requests
                    .is_empty()
            );
            assert!(
                scheduled_sources::save_board_post(
                    &mut conn,
                    provider,
                    id,
                    &job,
                    &job,
                    store::intake::Review::default()
                )
                .unwrap()
            );
            let batch = outbox(&mut conn, &current, &progress).unwrap();
            assert_eq!(batch.requests.len(), 1);
            assert_eq!(batch.requests[0].1.source, source);
            conn.execute("UPDATE vacancy_inbox SET status='favorite'", [])
                .unwrap();
            assert_eq!(
                outbox(&mut conn, &current, &progress)
                    .unwrap()
                    .requests
                    .len(),
                1
            );
            conn.execute("UPDATE vacancy_inbox SET status='hidden'", [])
                .unwrap();
            assert!(
                outbox(&mut conn, &current, &progress)
                    .unwrap()
                    .requests
                    .is_empty()
            );
            for other in [
                "linkedin",
                "telegram",
                if source == "hh" { "lever" } else { "hh" },
            ] {
                conn.execute("UPDATE vacancy_inbox SET provider=?1,status='new'", [other])
                    .unwrap();
                assert!(
                    outbox(&mut conn, &current, &progress)
                        .unwrap()
                        .requests
                        .is_empty()
                );
            }
        }
    }

    #[test]
    fn auto_only_shares_unchanged_postings_without_user_details() {
        let (mut conn, current, progress) = setup();
        for n in 1..=6 {
            add(&mut conn, n);
        }
        conn.execute_batch(
            "UPDATE vacancy SET title='private title' WHERE id=1;
            UPDATE vacancy SET company='private company' WHERE id=2;
            UPDATE vacancy_intake SET reviewed_description='private' WHERE vacancy_id=3;
            UPDATE vacancy_intake SET reviewed_url='https://spb.hh.ru/vacancy/4' WHERE vacancy_id=4;
            DELETE FROM vacancy_skill WHERE vacancy_id=5;
            UPDATE vacancy_intake SET description='mail@example.org' WHERE vacancy_id=6;",
        )
        .unwrap();

        let untouched = store::intake::Draft {
            title: "Engineer".into(),
            company: "Example".into(),
            url: "https://hh.ru/vacancy/7".into(),
            description: "A new position".into(),
            skills: vec!["SQL".into(), " Rust ".into(), "sql".into()],
            application_url: None,
            published_at: Some("2026-10-20".into()),
            metadata: Some(store::intake::Metadata {
                location: "private city".into(),
                ..Default::default()
            }),
        };
        save_hh(&mut conn, &untouched);
        let pasted = store::intake::save(&mut conn, &posting(8)).unwrap();
        assert!(preview(&conn.transaction().unwrap(), pasted.id).is_ok());
        let batch = outbox(&mut conn, &current, &progress).unwrap();
        assert_eq!(batch.requests.len(), 1);
        assert_eq!(batch.skipped, 6);
        let card = &batch.requests[0].1;
        assert_eq!(card.title, "Engineer");
        assert_eq!(card.skills, ["rust", "sql"]);
        assert_eq!(card.published_at.as_deref(), Some("2026-10-20"));
        assert!(!batch.payload().to_string().contains("private"));
    }

    #[test]
    fn identity_conflicts_skip_one_event_but_sqlite_failures_preserve_the_cursor() {
        let (mut conn, current, mut progress) = setup();
        let origin = "http://127.0.0.1:8080";
        add(&mut conn, 1);
        add(&mut conn, 2);
        conn.execute_batch(
            "INSERT INTO catalog_vacancy(site,remote_id,vacancy_id,description,url)
            VALUES ('http://127.0.0.1:8080',1,1,'','https://hh.ru/vacancy/1');
            INSERT INTO vacancy_exchange_key(kind,value,vacancy_id)
            VALUES ('url','https://hh.ru/vacancy/88',1), ('url','https://hh.ru/vacancy/88',2);
            CREATE TEMP TRIGGER storage_error BEFORE INSERT ON vacancy
            BEGIN SELECT RAISE(ABORT, 'write unavailable'); END;",
        )
        .unwrap();
        let event = |id, posting| {
            json!({"type":"upsert","vacancy":{
            "id":id,"url":format!("https://hh.ru/vacancy/{posting}"),"source":"hh",
            "title":"Engineer","company":"Example","description":"Public data","skills":[]}})
        };
        let page = || {
            serde_json::from_value::<Delta>(json!({
                "events":[event(1,10),event(2,88),event(3,99)],
                "nextCursor":"c.3","hasMore":false
            }))
            .unwrap()
        };
        assert_eq!(
            receive(
                &mut conn,
                origin,
                &current.collection,
                &mut progress,
                page(),
                &mut Stats::default()
            ),
            Err("import_failed")
        );
        assert_eq!(progress.cursor, "c.0");
        conn.execute_batch("DROP TRIGGER storage_error").unwrap();
        let mut stats = Stats::default();
        receive(
            &mut conn,
            origin,
            &current.collection,
            &mut progress,
            page(),
            &mut stats,
        )
        .unwrap();
        assert_eq!((stats.skipped, stats.imported), (2, 1));
        assert_eq!(progress.cursor, "c.3");
        assert_eq!(store::vacancy_choices(&conn).unwrap().len(), 3);
    }

    #[test]
    fn retry_before_checkpoint_and_resume_after_a_full_batch() {
        let (mut conn, current, mut progress) = setup();
        for n in 1..=11 {
            add(&mut conn, n);
        }
        let batch = outbox(&mut conn, &current, &progress).unwrap();
        assert!(batch.more);
        assert_eq!(batch.requests.len(), OUTGOING);
        let mut stats = Stats::default();
        assert_eq!(
            batch.acknowledge(vec![], &mut progress, &mut stats),
            Err(INVALID)
        );
        assert_eq!(progress.after, 0);
        assert_eq!(
            outbox(&mut conn, &current, &progress).unwrap().payload(),
            batch.payload()
        );
        let receipts = batch
            .requests
            .iter()
            .enumerate()
            .map(|(i, (key, _))| Receipt {
                request_id: key.clone(),
                id: (i > 0).then_some(i as i64),
                status: if i == 0 { "review" } else { "created" }.to_owned(),
            })
            .collect();
        batch
            .acknowledge(receipts, &mut progress, &mut stats)
            .unwrap();
        assert_eq!((stats.published, stats.skipped), (9, 1));
        let next = outbox(&mut conn, &current, &progress).unwrap();
        assert!(!next.more);
        assert_eq!(next.requests[0].1.title, "Engineer 11");
    }

    #[test]
    fn ignore_echo_legacy_and_withdrawals_without_changing_local_cards() {
        let (mut conn, current, mut progress) = setup();
        let card = json!({"id":42,"url":"https://hh.ru/vacancy/42","source":"hh",
            "title":"Engineer","company":"Example","description":"Example posting","skills":["Rust"]});
        let page = |events| {
            serde_json::from_value::<Delta>(
                json!({"events":events,"nextCursor":"c.8","hasMore":false}),
            )
            .unwrap()
        };
        let mut stats = Stats::default();
        let origin = "http://127.0.0.1:8080";
        progress.record(1, 42);
        let events = json!([
            {"type":"upsert","vacancy":card},
            {"type":"upsert","vacancy":{"id":7,"source":"demo"}},
            {"type":"upsert","vacancy":{"id":8,"source":"hh","url":"https://hh.ru/vacancy/8"}},
            {"type":"withdrawn","id":9}
        ]);
        receive(
            &mut conn,
            origin,
            &current.collection,
            &mut progress,
            page(events),
            &mut stats,
        )
        .unwrap();
        assert_eq!(stats.imported, 0);
        let event = page(json!([{"type":"upsert","vacancy":card}]));
        receive(
            &mut conn,
            origin,
            &current.collection,
            &mut progress,
            event,
            &mut stats,
        )
        .unwrap();
        assert_eq!(stats.imported, 1);
        assert_eq!(progress.cursor, "c.8");
        let event = page(json!([{"type":"withdrawn","id":42}]));
        receive(
            &mut conn,
            origin,
            &current.collection,
            &mut progress,
            event,
            &mut stats,
        )
        .unwrap();
        assert_eq!(store::vacancy_choices(&conn).unwrap().len(), 1);
        assert!(
            outbox(&mut conn, &current, &progress)
                .unwrap()
                .requests
                .is_empty()
        );
    }
}
