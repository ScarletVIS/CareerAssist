//! The directory and the vacancies of one employer each have a separate filter
//! and a focus target. Only the requested page leaves SQLite.
use crate::{Db, store::Result, with_db};
use rusqlite::{Connection, functions::FunctionFlags, params, types::Value};
use serde::{Deserialize, Serialize};
use unicode_normalization::{
    UnicodeNormalization,
    char::{decompose_canonical, is_combining_mark},
};

const PAGE_SIZE: usize = 20;

fn clean(value: &str) -> String {
    // Match the whitespace in JavaScript's trim() and /\s+/gu.
    value
        .split(|c: char| c == '\u{feff}' || (c != '\u{85}' && c.is_whitespace()))
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn key(value: &str) -> String {
    clean(&value.nfkc().collect::<String>()).to_lowercase()
}

// SQLite compares blobs byte by byte. Prefix each run of digits with its
// significant length so "Studio 2" precedes "Studio 10" even for long IDs.
// Compare base letters before accents (Ёж before Енот, Örsted before Zebra).
// Keep й as a separate letter. This ordering never changes company identity.
fn company_order(mut name: &str, russian: bool) -> Vec<u8> {
    let original = name;
    let mut accented = false;
    let mut order = Vec::with_capacity(name.len());
    while let Some(ch) = name.chars().next() {
        if ch.is_ascii_digit() {
            let end = name
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(name.len());
            let number = name[..end].trim_start_matches('0');
            order.push(b'0');
            order.extend_from_slice(&(number.len() as u64).to_be_bytes());
            order.extend_from_slice(number.as_bytes());
            name = &name[end..];
        } else {
            let mut letter = |c: char| {
                if is_combining_mark(c) {
                    accented = true;
                } else if ('а'..='я').contains(&c) {
                    order.push(if russian { b'@' } else { 0xd0 });
                    order.push((c as u32 - 'а' as u32) as u8);
                } else {
                    order.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
                }
            };
            if ch == 'й' || ch.is_ascii() {
                letter(ch);
            } else {
                decompose_canonical(ch, letter);
            }
            name = &name[ch.len_utf8()..];
        }
    }
    if accented {
        order.push(0);
        order.extend_from_slice(original.as_bytes());
    }
    order
}

pub(crate) fn install(conn: &Connection) -> Result<()> {
    let flags = FunctionFlags::SQLITE_UTF8
        | FunctionFlags::SQLITE_DETERMINISTIC
        | FunctionFlags::SQLITE_DIRECTONLY;
    conn.create_scalar_function("company_key", 1, flags, |ctx| {
        Ok(key(ctx.get_raw(0).as_str()?))
    })?;
    conn.create_scalar_function("company_order", 2, flags, |ctx| {
        Ok(company_order(
            ctx.get_raw(0).as_str()?,
            ctx.get_raw(1).as_str()? == "ru",
        ))
    })?;
    Ok(())
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub(crate) enum Target {
    Company(String),
    Vacancy(i64),
}

#[derive(Serialize)]
struct Item {
    id: Target,
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    count: Option<usize>,
}

#[derive(Default, Serialize)]
pub(crate) struct Page {
    items: Vec<Item>,
    total: usize,
    filtered: usize,
    start: usize,
}

#[tauri::command]
pub(crate) async fn companies_page(
    db: Db<'_>,
    company: Option<String>,
    query: String,
    start: usize,
    focus: Option<Target>,
    lang: String,
) -> std::result::Result<Page, String> {
    with_db(db, |conn| {
        page(conn, company.as_deref(), &query, start, focus, &lang)
    })
}

fn page(
    conn: &Connection,
    company: Option<&str>,
    query: &str,
    start: usize,
    focus: Option<Target>,
    lang: &str,
) -> Result<Page> {
    let company = company.map(key).filter(|s| !s.is_empty());
    let start = start.min(i64::MAX as usize);
    let focus = match focus {
        Some(Target::Company(name)) => Value::Text(name),
        Some(Target::Vacancy(id)) => Value::Integer(id),
        None => Value::Null,
    };
    // Only fixed fragments vary. Keep the same order when resolving focus and
    // paging, including tied numeric labels, additions and deleted last pages.
    let (records, search, order, display) = if company.is_some() {
        (
            "SELECT id AS target, id AS latest, NULL AS quantity, title
             FROM vacancy WHERE company_key(company)=?2",
            "company_key(title)",
            "latest DESC",
            "v.title",
        )
    } else {
        (
            "SELECT company_key(company) AS target, max(id) AS latest, count(*) AS quantity
             FROM vacancy WHERE company<>'' GROUP BY target HAVING target<>''",
            "target",
            "company_order(target,?1), latest DESC",
            "v.company",
        )
    };
    let sql = format!(
        "WITH records AS MATERIALIZED ({records}),
         ranked AS MATERIALIZED (
            SELECT target, latest, quantity, row_number() OVER (ORDER BY {order}) - 1 AS pos
            FROM records WHERE ?3='' OR instr({search},?3)>0
         ), stats AS (
            SELECT (SELECT count(*) FROM records) AS total, count(*) AS filtered,
                coalesce(max(pos) FILTER (WHERE target=?4), min(?5,max(0,count(*)-1))) / ?6 * ?6 AS start
            FROM ranked
         )
         SELECT total,filtered,start,r.target,{display},r.quantity
         FROM stats LEFT JOIN ranked r ON r.pos>=start AND r.pos<start+?6
         LEFT JOIN vacancy v ON v.id=r.latest
         ORDER BY r.pos LIMIT ?6"
    );
    let mut statement = conn.prepare_cached(&sql)?;
    let mut rows = statement.query(params![lang, company, key(query), focus, start, PAGE_SIZE])?;
    let mut page = Page::default();
    while let Some(row) = rows.next()? {
        if page.items.is_empty() {
            page.total = row.get(0)?;
            page.filtered = row.get(1)?;
            page.start = row.get(2)?;
            if page.filtered == 0 {
                break;
            }
        }
        let (id, name) = if company.is_some() {
            (Target::Vacancy(row.get(3)?), row.get(4)?)
        } else {
            (
                Target::Company(row.get(3)?),
                clean(row.get_ref(4)?.as_str()?),
            )
        };
        page.items.push(Item {
            id,
            name,
            count: row.get(5)?,
        });
    }
    Ok(page)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn database() -> Connection {
        crate::store::open(std::path::Path::new(":memory:")).unwrap()
    }

    #[test]
    fn groups_latest_spelling_including_archived_roles_and_searches_normalized_text() {
        let db = database();
        db.execute_batch(
            "INSERT INTO vacancy VALUES
                (1,'Dev',''), (2,'Dev','   '),
                (3,'Tech    Lead','ＡＣＭＥ Studio'), (4,'Operations','  Acme   Studio  '),
                (5,'Designer','Acme'), (6,'Analyst','100%_'),
                (7,'Editor','Ёлка'), (8,'Analyst','Журнал'), (9,'Sales','Ель');
             UPDATE vacancy_age SET added_at=1 WHERE vacancy_id=3;",
        )
        .unwrap();
        assert!(
            db.query_row(
                "SELECT EXISTS(SELECT 1 FROM archived_vacancy WHERE vacancy_id=3)",
                [],
                |r| r.get::<_, bool>(0)
            )
            .unwrap()
        );
        let groups = page(&db, None, "", 0, None, "ru").unwrap();
        assert_eq!((groups.total, groups.filtered, groups.start), (6, 6, 0));
        assert_eq!(
            groups
                .items
                .iter()
                .map(|r| r.name.as_str())
                .collect::<Vec<_>>(),
            ["100%_", "Ёлка", "Ель", "Журнал", "Acme", "Acme Studio"]
        );
        let one = page(&db, None, "  aСme    st ", 0, None, "en").unwrap();
        assert_eq!(one.filtered, 0); // Cyrillic С and Latin C remain distinct.
        let one = page(&db, None, " Ａcme   st ", 0, None, "en").unwrap();
        assert_eq!((one.total, one.filtered), (6, 1));
        assert_eq!(
            serde_json::to_value(&one.items).unwrap(),
            serde_json::json!([
                {"id":"acme studio","name":"Acme Studio","count":2}
            ])
        );
        let literal = page(&db, None, "%_", 0, None, "en").unwrap();
        assert_eq!(literal.filtered, 1);
        let roles = page(&db, Some("  ACME studio "), "tECh  ｌ", 0, None, "en").unwrap();
        assert_eq!((roles.total, roles.filtered), (2, 1));
        assert_eq!(
            serde_json::to_value(roles.items).unwrap(),
            serde_json::json!([
                {"id":3,"name":"Tech    Lead"}
            ])
        );
        let empty = page(&db, Some("Acme"), "no matches", 99, None, "ru").unwrap();
        assert_eq!((empty.total, empty.filtered, empty.start), (1, 0, 0));
        assert!(empty.items.is_empty());
        let gone = page(&db, Some("Gone"), "", usize::MAX, None, "ru").unwrap();
        assert_eq!((gone.total, gone.filtered, gone.start), (0, 0, 0));
        assert!(gone.items.is_empty());
    }

    #[test]
    fn accents_break_ties_without_merging_distinct_companies_or_folding_short_i() {
        let db = database();
        db.execute_batch(
            "INSERT INTO vacancy VALUES (1,'Job','Ёж'),(2,'Job','Енот'),(3,'Job','Еж'),
             (4,'Job','Йога'),(5,'Job','Ирина'),(6,'Job','Örsted'),(7,'Job','Zebra'),
             (8,'Job','Orsted'),(9,'Job','Éclair');",
        )
        .unwrap();
        for (lang, expected) in [
            (
                "ru",
                [
                    "Еж",
                    "Ёж",
                    "Енот",
                    "Ирина",
                    "Йога",
                    "Éclair",
                    "Orsted",
                    "Örsted",
                    "Zebra",
                ],
            ),
            (
                "en",
                [
                    "Éclair",
                    "Orsted",
                    "Örsted",
                    "Zebra",
                    "Еж",
                    "Ёж",
                    "Енот",
                    "Ирина",
                    "Йога",
                ],
            ),
        ] {
            let groups = page(&db, None, "", 0, None, lang).unwrap();
            assert_eq!(groups.total, expected.len());
            assert_eq!(
                groups
                    .items
                    .iter()
                    .map(|r| r.name.as_str())
                    .collect::<Vec<_>>(),
                expected
            );
        }
        assert_eq!(page(&db, None, "ёж", 0, None, "ru").unwrap().filtered, 1);
    }

    #[test]
    fn twenty_per_page_natural_numbers_and_focus_after_insertions_in_both_lists() {
        let db = database();
        db.execute_batch(
            "WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<43)
             INSERT INTO vacancy SELECT i,'Role '||i,'Studio '||i FROM n;
             INSERT INTO vacancy SELECT id+100,'Engineer '||id,'Studio 2' FROM vacancy;",
        )
        .unwrap();
        for start in [0, 20, 40] {
            let groups = page(&db, None, "", start, None, "en").unwrap();
            assert_eq!(
                (groups.total, groups.filtered, groups.start),
                (43, 43, start)
            );
            assert_eq!(groups.items.len(), 20.min(43 - start));
            for (offset, item) in groups.items.iter().enumerate() {
                assert_eq!(item.name, format!("Studio {}", start + offset + 1));
            }
            let roles = page(&db, Some("STUDIO 2"), "engineer", start, None, "en").unwrap();
            assert_eq!((roles.total, roles.filtered, roles.start), (44, 43, start));
            assert_eq!(roles.items.len(), 20.min(43 - start));
            for (offset, item) in roles.items.iter().enumerate() {
                assert_eq!(item.id, Target::Vacancy((143 - start - offset) as i64));
            }
        }
        db.execute_batch(
            "INSERT INTO vacancy VALUES(201,'Job','Alpha'),(202,'Engineer','Studio 2')",
        )
        .unwrap();
        let group = page(
            &db,
            None,
            "",
            20,
            Some(Target::Company("studio 40".into())),
            "en",
        )
        .unwrap();
        assert_eq!(group.start, 40);
        assert_eq!(group.items[0].name, "Studio 40");
        let role = page(
            &db,
            Some("Studio 2"),
            "engineer",
            20,
            Some(Target::Vacancy(104)),
            "en",
        )
        .unwrap();
        assert_eq!(role.start, 40);
        assert_eq!(role.items[0].id, Target::Vacancy(104));
        db.execute_batch("DELETE FROM vacancy WHERE id>=104 AND id<>202")
            .unwrap();
        let remaining = page(
            &db,
            Some("Studio 2"),
            "engineer",
            40,
            Some(Target::Vacancy(104)),
            "en",
        )
        .unwrap();
        assert_eq!((remaining.start, remaining.filtered), (0, 4));
    }
}
