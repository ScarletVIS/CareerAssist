use super::{Card, Result, WorkLocation, assess, fit, page_cards, source_domain};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;

const SIZE: usize = 20;

// Keep invalidations in the same transaction as writes, including bulk imports,
// rollback, restore and the scheduler's separate database connections.
pub(crate) fn install_invalidation(conn: &Connection) -> Result<()> {
    for table in [
        "vacancy",
        "vacancy_skill",
        "fit_vacancy",
        "vacancy_intake",
        "catalog_vacancy",
        "profile",
        "fit_profile",
        "profile_skill",
        "story_skill",
        "experience_skill",
        "experience_entry",
        "skill",
    ] {
        for event in ["INSERT", "UPDATE", "DELETE"] {
            let row = if event == "DELETE" { "OLD" } else { "NEW" };
            let sql = match table {
                "vacancy" if event == "UPDATE" => "DELETE FROM vacancy_listing WHERE vacancy_id=NEW.id;".to_owned(),
                "vacancy" => continue, // foreign keys cascade deletes
                "vacancy_intake" | "catalog_vacancy" => format!("DELETE FROM vacancy_listing WHERE vacancy_id={row}.vacancy_id;"),
                "vacancy_skill" | "fit_vacancy" => format!("DELETE FROM vacancy_listing WHERE vacancy_id={row}.vacancy_id;
                    DELETE FROM vacancy_rating WHERE vacancy_id={row}.vacancy_id;"),
                "skill" if event == "UPDATE" => "DELETE FROM vacancy_listing WHERE vacancy_id IN (SELECT vacancy_id FROM vacancy_skill WHERE skill_id=NEW.id);".to_owned(),
                "skill" => continue,
                _ => "DELETE FROM vacancy_rating;".to_owned(),
            };
            conn.execute_batch(&format!("CREATE TRIGGER invalidate_listing_{table}_{event} AFTER {event} ON {table} BEGIN {sql} END;"))?;
        }
    }
    Ok(())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ApplicationJob {
    id: i64,
    title: String,
    company: String,
    source: String,
    source_kind: String,
}

pub(crate) fn application_jobs(conn: &Connection) -> Result<Vec<ApplicationJob>> {
    Ok(conn
        .prepare(
            "SELECT id,title,company,url,kind FROM vacancy_origin
         WHERE id IN (SELECT vacancy_id FROM application)",
        )?
        .query_map([], |row| {
            Ok(ApplicationJob {
                id: row.get(0)?,
                title: row.get(1)?,
                company: row.get(2)?,
                source: source_domain(row.get(3)?),
                source_kind: row.get(4)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

pub(super) fn rating(
    conn: &Connection,
    id: i64,
    profile: &fit::Conditions,
    conditions: &fit::Conditions,
    covered: u32,
    required: u32,
) -> Result<(Option<u32>, WorkLocation)> {
    let cached = conn
        .prepare_cached("SELECT score,work_location FROM vacancy_rating WHERE vacancy_id=?1")?
        .query_row([id], |r| Ok((r.get(0)?, r.get::<_, String>(1)?)))
        .optional()?;
    if let Some((score, location)) = cached {
        return Ok((
            score,
            match location.as_str() {
                "currentLocation" => WorkLocation::CurrentLocation,
                "relocationRequired" => WorkLocation::RelocationRequired,
                _ => WorkLocation::Unknown,
            },
        ));
    }
    let result = assess(profile, conditions, covered, required);
    let location = match result.work_location {
        WorkLocation::CurrentLocation => "currentLocation",
        WorkLocation::RelocationRequired => "relocationRequired",
        WorkLocation::Unknown => "unknown",
    };
    conn.prepare_cached("INSERT INTO vacancy_rating VALUES (?1,?2,?3,?4)")?
        .execute(params![id, result.overall, covered, location])?;
    Ok((result.overall, result.work_location))
}

// Only sorting/filtering by fit requires assessments beyond the visible page.
// Stream missing entries without loading any descriptions into memory.
fn fill_ratings(conn: &Connection) -> Result<()> {
    if conn.query_row(
        "SELECT (SELECT count(*) FROM vacancy_rating) = (SELECT count(*) FROM vacancy)",
        [],
        |r| r.get::<_, bool>(0),
    )? {
        return Ok(());
    }
    let profile = fit::assessment_profile(conn)?;
    let mut stmt = conn.prepare(
        "WITH evidence(skill_id) AS (
            SELECT skill_id FROM profile_skill UNION SELECT skill_id FROM story_skill
            UNION SELECT skill_id FROM experience_skill es JOIN experience_entry e ON e.id=es.entry_id
                WHERE e.kind IN ('workplace','project')
        )
        SELECT v.id,f.conditions,count(e.skill_id),count(s.skill_id)
        FROM vacancy v LEFT JOIN fit_vacancy f ON v.id=f.vacancy_id
        LEFT JOIN vacancy_skill s ON s.vacancy_id=v.id LEFT JOIN evidence e ON e.skill_id=s.skill_id
        WHERE v.id NOT IN (SELECT vacancy_id FROM vacancy_rating)
        GROUP BY v.id")?;
    let mut rows = stmt.query([])?;
    while let Some(r) = rows.next()? {
        let raw: Option<String> = r.get(1)?;
        let conditions = raw
            .as_deref()
            .map(serde_json::from_str)
            .transpose()?
            .unwrap_or_default();
        rating(conn, r.get(0)?, &profile, &conditions, r.get(2)?, r.get(3)?)?;
    }
    Ok(())
}

fn key(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .nfkc()
        .collect::<String>()
        .to_lowercase()
}

fn fill_listing(conn: &Connection) -> Result<()> {
    // Each cache has at most one row per vacancy and cascades on deletion.
    if conn.query_row(
        "SELECT (SELECT count(*) FROM vacancy_listing) = (SELECT count(*) FROM vacancy)",
        [],
        |r| r.get::<_, bool>(0),
    )? {
        return Ok(());
    }
    let mut query = conn.prepare(
        "SELECT v.id,v.title,v.company,json_extract(f.conditions,'$.location'),json_extract(f.conditions,'$.workFormat'),
            (SELECT group_concat(s.name,' ') FROM vacancy_skill vs JOIN skill s ON s.id=vs.skill_id WHERE vs.vacancy_id=v.id),v.url,v.kind
         FROM vacancy_origin v LEFT JOIN fit_vacancy f ON f.vacancy_id=v.id
         WHERE v.id NOT IN (SELECT vacancy_id FROM vacancy_listing)")?;
    let mut insert = conn.prepare("INSERT INTO vacancy_listing VALUES(?1,?2,?3,?4,?5,?6,?7)")?;
    let mut rows = query.query([])?;
    while let Some(r) = rows.next()? {
        let id: i64 = r.get(0)?;
        let domain = source_domain(r.get(6)?);
        let kind = r.get_ref(7)?.as_str()?;
        let field = |i: usize| {
            r.get_ref(i)?
                .as_str_or_null()
                .map(|v| v.unwrap_or_default())
                .map_err(rusqlite::Error::from)
        };
        let search = key(&[field(1)?, field(2)?, field(3)?, field(5)?].join(" "));
        insert.execute(params![
            id,
            key(field(2)?),
            search,
            field(4)?,
            domain,
            kind,
            source_key(&domain, kind)
        ])?;
    }
    Ok(())
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
struct Filters {
    query: String,
    company: String,
    source: String,
    format: String,
    work_location: String,
    skill: String,
    score_above: String,
    archive: String,
}
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct PageRequest {
    start: usize,
    focus_id: Option<i64>,
    include_options: bool,
    filters: Filters,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Source {
    source: String,
    source_kind: String,
}
#[derive(Serialize)]
struct Options {
    companies: Vec<String>,
    formats: Vec<String>,
    skills: Vec<String>,
    sources: Vec<Source>,
}
#[derive(Serialize)]
pub(crate) struct Page {
    items: Vec<Card>,
    total: usize,
    filtered: usize,
    start: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    options: Option<Options>,
}

fn options(conn: &Connection) -> Result<Options> {
    let strings = |sql: &str| {
        conn.prepare(sql)?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<_>>>()
    };
    Ok(Options {
        companies: strings("SELECT DISTINCT company FROM vacancy WHERE company<>''")?,
        skills: strings(
            "SELECT name FROM skill WHERE EXISTS(SELECT 1 FROM vacancy_skill WHERE skill_id=skill.id)",
        )?,
        formats: strings("SELECT DISTINCT format FROM vacancy_listing WHERE format<>''")?,
        sources: conn
            .prepare("SELECT DISTINCT source,kind FROM vacancy_listing")?
            .query_map([], |r| {
                Ok(Source {
                    source: r.get(0)?,
                    source_kind: r.get(1)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?,
    })
}

// Match the grouped domains displayed by vacancySource, including regional subdomains.
fn source_key(domain: &str, kind: &str) -> String {
    for (host, name) in [
        ("t.me", "telegram"),
        ("telegram.me", "telegram"),
        ("telegram.org", "telegram"),
        ("hh.ru", "hh"),
        ("linkedin.com", "linkedin"),
        ("geekjob.ru", "geekjob"),
        ("getmatch.ru", "getmatch"),
        ("talanto.work", "talanto"),
        ("himalayas.app", "himalayas"),
        ("boards.greenhouse.io", "greenhouse"),
        ("job-boards.greenhouse.io", "greenhouse"),
        ("jobs.lever.co", "lever"),
        ("jobs.eu.lever.co", "lever"),
        ("jobs.ashbyhq.com", "ashby"),
    ] {
        if domain == host
            || domain
                .strip_suffix(host)
                .is_some_and(|prefix| prefix.ends_with('.'))
        {
            return name.into();
        }
    }
    if kind == "catalog" || domain.is_empty() {
        kind.into()
    } else {
        format!("web:{domain}")
    }
}

pub(crate) fn page(conn: &mut Connection, request: PageRequest) -> Result<Page> {
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let f = request.filters;
    let lookup = !f.company.is_empty()
        || !f.source.is_empty()
        || !f.format.is_empty()
        || !f.query.is_empty();
    if lookup || request.include_options {
        fill_listing(&tx)?;
    }
    let options = request.include_options.then(|| options(&tx)).transpose()?;
    let total = tx.query_row("SELECT count(*) FROM vacancy", [], |r| r.get(0))?;
    let mut from = String::from(" FROM vacancy v");
    let mut predicates = Vec::new();
    let mut values = Vec::<String>::new();
    if lookup {
        from.push_str(" JOIN vacancy_listing l ON l.vacancy_id=v.id");
        for (sql, value) in [
            ("l.company_key=?", f.company),
            ("l.source_key=?", f.source),
            ("l.format=?", f.format),
        ] {
            if !value.is_empty() {
                predicates.push(sql);
                values.push(value);
            }
        }
        if !f.query.is_empty() {
            // A single JSON parameter also supports long input without constructing SQL from user text.
            predicates
                .push("NOT EXISTS (SELECT 1 FROM json_each(?) WHERE instr(l.searchable,value)=0)");
            values.push(serde_json::to_string(
                &key(&f.query).split_whitespace().collect::<Vec<_>>(),
            )?);
        }
    }
    if !f.skill.is_empty() {
        let mut skills = tx.prepare("SELECT id,name FROM skill")?;
        let mut ids = Vec::new();
        let mut rows = skills.query([])?;
        while let Some(row) = rows.next()? {
            if key(row.get_ref(1)?.as_str()?) == f.skill {
                ids.push(row.get::<_, i64>(0)?);
            }
        }
        predicates.push("v.id IN (SELECT vacancy_id FROM vacancy_skill WHERE skill_id IN (SELECT value FROM json_each(?)))");
        values.push(serde_json::to_string(&ids)?);
    }
    if !f.score_above.is_empty() || !f.work_location.is_empty() {
        fill_ratings(&tx)?;
        from.push_str(" JOIN vacancy_rating r ON r.vacancy_id=v.id");
        if !f.score_above.is_empty() {
            predicates.push("r.score>CAST(? AS INTEGER)");
            values.push(f.score_above.parse::<u32>()?.to_string());
        }
        if !f.work_location.is_empty() {
            predicates.push("r.work_location=?");
            values.push(f.work_location);
        }
    }
    match f.archive.as_str() {
        "" => {
            if tx.query_row("SELECT EXISTS(SELECT 1 FROM archived_vacancy)", [], |r| {
                r.get::<_, bool>(0)
            })? {
                predicates.push("v.id NOT IN (SELECT vacancy_id FROM archived_vacancy)");
            }
        }
        "archived" => predicates.push("v.id IN (SELECT vacancy_id FROM archived_vacancy)"),
        "all" => (),
        _ => return Err("Invalid archive filter".into()),
    }
    if !predicates.is_empty() {
        from.push_str(" WHERE ");
        from.push_str(&predicates.join(" AND "));
    }
    let bind = || rusqlite::params_from_iter(values.iter());
    let (filtered, preferred): (usize, usize) = if let Some(id) = request.focus_id {
        // id is a parsed integer; the original search text only ever travels as a bound parameter.
        tx.query_row(
            &format!(
                "SELECT count(*),CASE WHEN count(*) FILTER(WHERE v.id={id})=1
            THEN count(*) FILTER(WHERE v.id>{id}) ELSE {} END{from}",
                request.start.min(total)
            ),
            bind(),
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?
    } else {
        (
            tx.query_row(&format!("SELECT count(*){from}"), bind(), |r| r.get(0))?,
            request.start,
        )
    };
    let start = preferred.min(filtered.saturating_sub(1)) / SIZE * SIZE;
    let ids = tx
        .prepare(&format!(
            "SELECT v.id{from} ORDER BY v.id DESC LIMIT {SIZE} OFFSET {start}"
        ))?
        .query_map(bind(), |r| r.get(0))?
        .collect::<rusqlite::Result<Vec<i64>>>()?;
    let items = page_cards(&tx, &ids)?;
    tx.commit()?;
    Ok(Page {
        items,
        total,
        filtered,
        start,
        options,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store;
    use std::path::Path;

    fn seed(count: i64) -> Connection {
        let db = store::open(Path::new(":memory:")).unwrap();
        db.execute_batch("INSERT INTO skill VALUES(1,'Rust','rust'),(2,'SQL','sql');")
            .unwrap();
        db.execute("WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<?1)
             INSERT INTO vacancy SELECT i,'Engineer '||i,CASE WHEN i%2=0 THEN 'Тест   Ａ' ELSE 'Beta' END FROM n",[count]).unwrap();
        db.execute_batch(
            "INSERT INTO vacancy_skill SELECT id,1 FROM vacancy;
            INSERT INTO vacancy_skill SELECT id,2 FROM vacancy WHERE id%2=0;
            INSERT INTO profile_skill VALUES(1,1);",
        )
        .unwrap();
        db
    }

    #[test]
    fn bounded_results_filter_before_paging_and_retain_focus() {
        let mut db = seed(83);
        db.execute_batch("INSERT INTO fit_vacancy(vacancy_id,conditions)
            SELECT id,'{\"location\":\"Томск\",\"workFormat\":\"remote\"}' FROM vacancy WHERE id%2=0;
            INSERT INTO vacancy_intake(vacancy_id,title,company,skills,url,description)
            SELECT id,title,company,'[]','https://spb.hh.ru/vacancy/'||id,'Posting' FROM vacancy;").unwrap();
        let library = store::window_library(&mut db).unwrap();
        assert_eq!((library.vacancy_count, library.vacancies.len()), (83, 1));
        let first = page(
            &mut db,
            PageRequest {
                include_options: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(
            (first.filtered, first.items.len(), first.items[0].id),
            (83, 20, 83)
        );
        assert_eq!(first.options.unwrap().skills.len(), 2);
        let filters = Filters {
            query: "тОМСК sql".into(),
            company: "тест a".into(),
            skill: "sql".into(),
            source: "hh".into(),
            format: "remote".into(),
            ..Default::default()
        };
        let last = page(
            &mut db,
            PageRequest {
                filters,
                focus_id: Some(2),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(
            (
                last.filtered,
                last.start,
                last.items.len(),
                last.items[0].id
            ),
            (41, 40, 1, 2)
        );
        let strict = page(
            &mut db,
            PageRequest {
                filters: Filters {
                    score_above: "50".into(),
                    ..Default::default()
                },
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(strict.filtered, 42);
        assert!(strict.items.iter().all(|c| c.score == Some(100)));
        let empty = page(
            &mut db,
            PageRequest {
                start: 100,
                filters: Filters {
                    query: "%_' OR 1=1".into(),
                    ..Default::default()
                },
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!((empty.filtered, empty.start, empty.items.len()), (0, 0, 0));
    }

    #[test]
    fn invalidation_is_transactional_and_respects_profile_and_vacancy_changes() {
        let mut db = seed(2);
        let request = || PageRequest {
            include_options: true,
            ..Default::default()
        };
        let cached = |db: &Connection| {
            db.query_row("SELECT count(*) FROM vacancy_rating", [], |r| {
                r.get::<_, usize>(0)
            })
            .unwrap()
        };
        assert_eq!(page(&mut db, request()).unwrap().items[0].score, Some(50));
        assert_eq!(cached(&db), 2);
        db.execute_batch("BEGIN; DELETE FROM vacancy_skill WHERE vacancy_id=2; ROLLBACK;")
            .unwrap();
        assert_eq!(cached(&db), 2);
        db.execute_batch("INSERT INTO story VALUES(1,'Case','Action','Result'); INSERT INTO story_skill VALUES(1,2)").unwrap();
        assert_eq!(cached(&db), 0);
        assert_eq!(page(&mut db, request()).unwrap().items[0].score, Some(100));
        db.execute_batch("DELETE FROM story_skill; INSERT INTO profile_skill VALUES(1,2);")
            .unwrap();
        assert_eq!(cached(&db), 0);
        assert_eq!(page(&mut db, request()).unwrap().items[0].score, Some(100));
        db.execute_batch(
            "INSERT INTO fit_vacancy(vacancy_id,conditions) VALUES(2,'{\"location\":\"Тула\",\"workFormat\":\"office\"}');",
        )
        .unwrap();
        assert_eq!(cached(&db), 1);
        let result = page(
            &mut db,
            PageRequest {
                filters: Filters {
                    query: "тула".into(),
                    ..Default::default()
                },
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!((result.filtered, result.items[0].id), (1, 2));
        db.execute_batch("UPDATE profile SET location='Тула';")
            .unwrap();
        assert_eq!(cached(&db), 0);
        let via_filter = page(
            &mut db,
            PageRequest {
                filters: Filters {
                    work_location: "currentLocation".into(),
                    ..Default::default()
                },
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(via_filter.items[0].id, 2);
        let report = serde_json::to_value(fit::get(&mut db, 2).unwrap()).unwrap();
        assert_eq!(
            report["assessment"]["overall"],
            via_filter.items[0].score.unwrap()
        );
    }

    #[test]
    fn archive_preserves_favorites_applications_and_backup_age() {
        let mut db = seed(5);
        db.execute_batch("UPDATE vacancy_age SET added_at=unixepoch()-30*86400 WHERE vacancy_id<>5;
            INSERT INTO application VALUES(2,'closed','');
            INSERT INTO vacancy_inbox VALUES(3,'hh','favorite');
            INSERT INTO document_version(id,vacancy_id,kind,body,sent_at) VALUES(1,4,'resume','Example',1);").unwrap();
        assert_eq!(application_jobs(&db).unwrap().len(), 1);
        let archive = || PageRequest {
            filters: Filters {
                archive: "archived".into(),
                ..Default::default()
            },
            ..Default::default()
        };
        let active = page(&mut db, PageRequest::default()).unwrap();
        assert_eq!((active.total, active.filtered), (5, 4));
        assert_eq!(page(&mut db, archive()).unwrap().items[0].id, 1);
        // A sent document without a tracker is protected above, but is not a valid export.
        db.execute_batch("INSERT INTO application VALUES(4,'applied','')")
            .unwrap();
        let copy = store::backup::export(&mut db).unwrap();
        let mut restored = seed(1);
        store::backup::restore(&mut restored, &copy).unwrap();
        assert_eq!(page(&mut restored, archive()).unwrap().items[0].id, 1);
        let all = PageRequest {
            filters: Filters {
                archive: "all".into(),
                ..Default::default()
            },
            ..Default::default()
        };
        assert_eq!(page(&mut restored, all).unwrap().filtered, 5);
        let mut legacy: serde_json::Value = serde_json::from_str(&copy).unwrap();
        legacy["version"] = 14.into();
        for job in legacy["vacancies"].as_array_mut().unwrap() {
            job.as_object_mut().unwrap().remove("addedAt");
        }
        store::backup::restore(&mut restored, &legacy.to_string()).unwrap();
        assert_eq!(page(&mut restored, archive()).unwrap().filtered, 0);
    }

    #[test]
    fn v28_records_get_a_grace_period_and_keep_reports_on_reopen() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("old.sqlite3");
        let mut db = store::open(&path).unwrap();
        store::drop_v29_tables(&db);
        db.execute_batch(
            "PRAGMA user_version=28;
            INSERT INTO vacancy VALUES(42,'Engineer','Example');
            INSERT INTO skill VALUES(1,'SQL','sql');
            INSERT INTO vacancy_skill VALUES(42,1);
            INSERT INTO story VALUES(1,'Case','Action','Result');
            INSERT INTO story_skill VALUES(1,1);",
        )
        .unwrap();
        let before = store::report(&mut db, 42).unwrap();
        drop(db);
        for _ in 0..2 {
            let mut reopened = store::open(&path).unwrap();
            assert_eq!(store::report(&mut reopened, 42).unwrap(), before);
            assert_eq!(
                page(&mut reopened, PageRequest::default())
                    .unwrap()
                    .filtered,
                1
            );
        }
    }
}
