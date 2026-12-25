use super::{Result, paging};
use rusqlite::{Connection, TransactionBehavior, functions::FunctionFlags, params, types::Value};
use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;

pub(crate) const PAGE_SIZE: usize = 20;

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Kind {
    Vacancy,
    Company,
    Skill,
    Source,
    Workplace,
    Project,
    CaseSkill,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Choice {
    value: String,
    label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    workplace_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    workplace_label: Option<String>,
}

#[derive(Serialize)]
pub(crate) struct Page {
    items: Vec<Choice>,
    more: bool,
    before: Option<String>,
    selected: Option<Choice>,
}

// Keep the SQLite search in sync with vacancySkillKey and vacancySource. SQLite's
// built-in lower() cannot match Cyrillic or compatibility forms such as ＳＱＬ.
pub(crate) fn install(conn: &Connection) -> Result<()> {
    let flags = FunctionFlags::SQLITE_UTF8
        | FunctionFlags::SQLITE_DETERMINISTIC
        | FunctionFlags::SQLITE_DIRECTONLY;
    conn.create_scalar_function("vacancy_key", 1, flags, |ctx| {
        Ok(paging::key(ctx.get_raw(0).as_str()?))
    })?;
    conn.create_scalar_function("vacancy_domain", 1, flags, |ctx| {
        Ok(super::source_domain(ctx.get(0)?))
    })?;
    conn.create_scalar_function("vacancy_source_key", 2, flags, |ctx| {
        Ok(paging::source_key(
            ctx.get_raw(0).as_str()?,
            ctx.get_raw(1).as_str()?,
        ))
    })?;
    // caseKey collapses whitespace after compatibility normalization.
    conn.create_scalar_function("case_skill_key", 1, flags, |ctx| {
        let text = ctx
            .get_raw(0)
            .as_str()?
            .trim()
            .nfkc()
            .collect::<String>()
            .to_lowercase();
        Ok(text.split_whitespace().collect::<Vec<_>>().join(" "))
    })?;
    conn.create_scalar_function("resume_title", 1, flags, |ctx| {
        let preview = ctx.get_raw(0).as_str()?;
        Ok(preview.trim().lines().next().unwrap_or_default().to_owned())
    })?;
    conn.create_scalar_function("source_label", 2, flags, |ctx| {
        let en = ctx.get_raw(1).as_str()? == "en";
        Ok(match ctx.get_raw(0).as_str()? {
            "telegram" => "Telegram",
            "hh" => "hh.ru",
            "linkedin" => "LinkedIn",
            "geekjob" => "GeekJob",
            "getmatch" => "getmatch",
            "talanto" => "Talanto",
            "himalayas" => "Himalayas",
            "greenhouse" => "Greenhouse",
            "lever" => "Lever",
            "ashby" => "Ashby",
            "catalog" => {
                if en {
                    "jobAssist catalog"
                } else {
                    "Каталог jobAssist"
                }
            }
            "intake" => {
                if en {
                    "Text or file import"
                } else {
                    "Импорт из текста или файла"
                }
            }
            "manual" => {
                if en {
                    "Local entry"
                } else {
                    "Локальная запись"
                }
            }
            domain => domain.strip_prefix("web:").unwrap_or(domain),
        }
        .to_owned())
    })?;
    Ok(())
}

impl Kind {
    // Only these static fragments are used to build statements. The cursor, language,
    // search text and selected value are always bound parameters.
    fn choices(self) -> &'static str {
        match self {
            Self::Vacancy => "SELECT id AS value, CASE WHEN company='' THEN title ELSE title||' · '||company END AS label
                FROM vacancy WHERE id NOT IN (SELECT vacancy_id FROM application)",
            Self::Company => "SELECT company_key AS value, company AS label, min(v.id)
                FROM vacancy_listing l JOIN vacancy v ON v.id=l.vacancy_id
                WHERE company_key<>'' GROUP BY company_key",
            Self::Skill => "SELECT vacancy_key(name) AS value, name AS label, max(id)
                FROM skill WHERE EXISTS(SELECT 1 FROM vacancy_skill WHERE skill_id=skill.id)
                GROUP BY value",
            Self::Source => "SELECT source_key AS value, source_label(source_key,?1) AS label
                FROM vacancy_listing GROUP BY source_key",
            Self::Workplace => "SELECT id AS value, CASE WHEN company='' THEN title ELSE title||' · '||company END AS label
                FROM experience_entry WHERE kind='workplace'",
            Self::Project => "SELECT p.id AS value,p.title AS label,w.id AS workplace_id,
                CASE WHEN w.company='' THEN w.title ELSE w.title||' · '||w.company END AS workplace_label
                FROM experience_entry p LEFT JOIN experience_entry w ON w.id=p.workplace_id AND w.kind='workplace'
                WHERE p.kind='project'",
            Self::CaseSkill => "SELECT case_skill_key(name) AS value,name AS label,max(id)
                FROM skill WHERE EXISTS(SELECT 1 FROM story_skill WHERE skill_id=skill.id)
                GROUP BY value",
        }
    }

    fn numeric(self) -> bool {
        matches!(self, Self::Vacancy | Self::Workplace | Self::Project)
    }

    fn read(self, row: &rusqlite::Row<'_>) -> rusqlite::Result<Choice> {
        let value = if self.numeric() {
            row.get::<_, i64>(1)?.to_string()
        } else {
            row.get(1)?
        };
        let mut label: String = row.get(2)?;
        if matches!(self, Self::Company) {
            label = label.split_whitespace().collect::<Vec<_>>().join(" ");
        }
        let (workplace_id, workplace_label) = if matches!(self, Self::Project) {
            (row.get(3)?, row.get(4)?)
        } else {
            (None, None)
        };
        Ok(Choice {
            value,
            label,
            workplace_id,
            workplace_label,
        })
    }
}

#[derive(Serialize)]
pub(crate) struct Window<T> {
    pub(crate) items: Vec<T>,
    pub(crate) more: bool,
    pub(crate) selected: Option<T>,
}

pub(crate) struct WindowQuery<'a> {
    pub(crate) choices: &'static str,
    pub(crate) search: &'static str,
    pub(crate) descending: bool,
    pub(crate) lang: &'a str,
    pub(crate) query: &'a str,
    pub(crate) cursor: Value,
    pub(crate) selected: Value,
}

impl WindowQuery<'_> {
    // Reserve a slot in SQL only when the selected row exists outside the ordered
    // batch. The result contains at most 20 rows, even with a pinned selection.
    pub(crate) fn read<T>(
        self,
        conn: &Connection,
        read: impl Fn(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
    ) -> Result<Window<T>> {
        let (op, order) = if self.descending {
            ("<", "DESC")
        } else {
            (">", "ASC")
        };
        let filter = format!(
            "value {op} ?3 AND (?2='' OR instr(vacancy_key({}),?2)>0)",
            self.search
        );
        let relation = self.choices;
        let batch =
            format!("SELECT * FROM ({relation}) WHERE {filter} ORDER BY value {order} LIMIT ?4");
        // Do not materialize the entire catalog. Only the limited batch is reused.
        let sql = format!(
            "WITH batch AS MATERIALIZED ({batch})
            SELECT 1 AS pinned,* FROM ({relation})
            WHERE ?5 IS NOT NULL AND value=?5 AND NOT EXISTS(SELECT 1 FROM batch WHERE value=?5)
            UNION ALL SELECT 0 AS pinned,* FROM batch
            ORDER BY pinned DESC,value {order} LIMIT ?4"
        );
        let query = paging::key(self.query);
        let mut stmt = conn.prepare_cached(&sql)?;
        let mut rows = stmt.query(params![
            self.lang,
            query,
            self.cursor,
            PAGE_SIZE,
            self.selected
        ])?;
        let mut items = Vec::new();
        let mut selected = None;
        let mut more = false;
        while let Some(row) = rows.next()? {
            if row.get::<_, bool>(0)? {
                selected = Some(read(row)?);
            } else {
                items.push(read(row)?);
                if items.len() + usize::from(selected.is_some()) == PAGE_SIZE {
                    // Continue from the last returned key. No extra option crosses
                    // the SQLite boundary, even for an exactly full final page.
                    more = conn
                        .prepare_cached(&format!(
                            "SELECT EXISTS(SELECT 1 FROM ({relation}) WHERE {filter})"
                        ))?
                        .query_row(params![self.lang, query, row.get::<_, Value>(1)?], |r| {
                            r.get(0)
                        })?;
                }
            }
        }
        Ok(Window {
            items,
            more,
            selected,
        })
    }
}

pub(crate) fn options(
    conn: &mut Connection,
    kind: Kind,
    query: &str,
    before: Option<&str>,
    selected: Option<&str>,
    lang: &str,
) -> Result<Page> {
    let uses_listing = matches!(kind, Kind::Company | Kind::Source);
    let tx = conn.transaction_with_behavior(if uses_listing {
        TransactionBehavior::Immediate
    } else {
        TransactionBehavior::Deferred
    })?;
    if uses_listing {
        paging::fill_listing(&tx)?;
    }
    let descending = matches!(kind, Kind::Vacancy);
    let cursor = if kind.numeric() {
        Value::Integer(
            before
                .map(str::parse)
                .transpose()?
                .unwrap_or(if descending { i64::MAX } else { i64::MIN }),
        )
    } else {
        Value::Text(before.unwrap_or_default().to_owned())
    };
    let selected = match selected.filter(|value| !value.is_empty()) {
        Some(value) if kind.numeric() => Value::Integer(value.parse()?),
        Some(value) => Value::Text(value.to_owned()),
        None => Value::Null,
    };
    let Window {
        items,
        more,
        selected,
    } = WindowQuery {
        choices: kind.choices(),
        search: "label",
        descending,
        lang,
        query,
        cursor,
        selected,
    }
    .read(&tx, |row| kind.read(row))?;
    let before = more.then(|| items.last().unwrap().value.clone());
    tx.commit()?;
    Ok(Page {
        items,
        more,
        before,
        selected,
    })
}

#[derive(Serialize)]
struct TrackerJob {
    id: i64,
    title: String,
    company: String,
}

#[derive(Serialize)]
pub(crate) struct TrackerVacancies {
    items: Vec<TrackerJob>,
    available: bool,
}

pub(crate) fn tracker_vacancies(
    conn: &mut Connection,
    id: Option<i64>,
) -> Result<TrackerVacancies> {
    let tx = conn.transaction()?;
    let items = tx
        .prepare(
            "SELECT id,title,company FROM vacancy WHERE id IN (
            SELECT vacancy_id FROM application
            UNION SELECT vacancy_id FROM hh_thread WHERE vacancy_id IS NOT NULL
            UNION SELECT ?1
        ) ORDER BY id DESC",
        )?
        .query_map([id], |row| {
            Ok(TrackerJob {
                id: row.get(0)?,
                title: row.get(1)?,
                company: row.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let available = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM vacancy WHERE id NOT IN (SELECT vacancy_id FROM application))",
        [],
        |row| row.get(0),
    )?;
    tx.commit()?;
    Ok(TrackerVacancies { items, available })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store;
    use std::path::Path;

    fn seed() -> Connection {
        let db = store::open(Path::new(":memory:")).unwrap();
        db.execute_batch(
            "WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<45)
             INSERT INTO vacancy SELECT i,'Инженер '||i,printf('Компания %02d', i) FROM n;
             INSERT INTO skill SELECT id,printf('Навык %02d',id),printf('навык %02d',id) FROM vacancy;
             INSERT INTO vacancy_skill SELECT id,id FROM vacancy;
             INSERT INTO experience_entry(id,kind,title,company,description,role,employment,work_format,start_month,end_month,ongoing)
                SELECT id,'workplace',title,company,'','','','','','',0 FROM vacancy;
             INSERT INTO experience_entry(id,kind,title,company,description,role,employment,work_format,start_month,end_month,ongoing,workplace_id)
                SELECT id+100,'project',printf('Проект %02d',id),'','','','','','','',0,CASE WHEN id <> 1 THEN id END FROM vacancy;
             INSERT INTO story(id,title,action,result) VALUES(1,'Кейс','Действие','Итог');
             INSERT INTO story_skill(story_id,skill_id) SELECT 1,id FROM skill WHERE id<>1;
             INSERT INTO vacancy_intake(vacancy_id,title,company,skills,url,description)
                SELECT id,title,company,'[]',printf('https://www.site%02d.example.org/a',id),'Job' FROM vacancy;
             INSERT INTO application VALUES(45,'closed','');
             INSERT INTO hh_thread(external_id,hh_vacancy_id,vacancy_id,title,company,status)
                VALUES ('chat','44',44,'Job','Company','Read'),('orphan','54',NULL,'Role','Company','Read');"
        ).unwrap();
        db
    }

    #[test]
    fn all_kinds_search_beyond_the_first_page_and_bound_the_selected_label() {
        let mut db = seed();
        for (kind, query, value, label, count) in [
            (
                Kind::Vacancy,
                "КОмпания   02",
                "2",
                "Инженер 2 · Компания 02",
                44,
            ),
            (
                Kind::Company,
                "КОмпания  ４４",
                "компания 44",
                "Компания 44",
                45,
            ),
            (Kind::Skill, "НаВыК   44", "навык 44", "Навык 44", 45),
            (
                Kind::Workplace,
                "кОМПАНИЯ ４４",
                "44",
                "Инженер 44 · Компания 44",
                45,
            ),
            (Kind::Project, "проЕКТ 44", "144", "Проект 44", 45),
            (Kind::CaseSkill, "нАВыК 44", "навык 44", "Навык 44", 44),
            (
                Kind::Source,
                "SiTe44",
                "web:site44.example.org",
                "site44.example.org",
                45,
            ),
        ] {
            let mut page = options(&mut db, kind, "", None, Some(value), "ru").unwrap();
            assert!(page.more);
            assert_eq!(page.items.len(), 19);
            assert_eq!(page.selected.as_ref().unwrap().label, label);
            let mut values = Vec::new();
            loop {
                assert!(page.items.len() <= 20);
                values.extend(page.items.into_iter().map(|choice| choice.value));
                if !page.more {
                    assert!(page.before.is_none());
                    break;
                }
                assert!(page.before.is_some());
                page = options(&mut db, kind, "", page.before.as_deref(), None, "ru").unwrap();
            }
            assert_eq!(values.len(), count);
            values.sort();
            values.dedup();
            assert_eq!(values.len(), count);
            let page = options(&mut db, kind, query, None, Some(value), "ru").unwrap();
            assert!(!page.more && page.selected.is_none());
            assert_eq!(page.items.len(), 1);
            assert_eq!(page.items[0].value, value);
            assert_eq!(page.items[0].label, label);
            let empty = options(&mut db, kind, "%_' OR 1=1", None, Some(value), "ru").unwrap();
            assert!(empty.items.is_empty());
            assert_eq!(empty.selected.unwrap().label, label);
        }
    }

    #[test]
    fn project_choices_include_only_linked_workplaces_and_skills_come_from_stories() {
        let mut db = seed();
        let project: Kind = serde_json::from_str(r#""project""#).unwrap();
        let page = options(&mut db, project, "", None, Some("144"), "ru").unwrap();
        let linked = serde_json::json!({
            "value":"144", "label":"Проект 44",
            "workplaceId":44, "workplaceLabel":"Инженер 44 · Компания 44"
        });
        assert_eq!(serde_json::to_value(page.selected).unwrap(), linked);
        assert_eq!(
            serde_json::to_value(&page.items[0]).unwrap(),
            serde_json::json!({"value":"101","label":"Проект 01"})
        );
        let page = options(&mut db, project, "44", None, None, "ru").unwrap();
        assert_eq!(serde_json::to_value(&page.items[0]).unwrap(), linked);

        db.execute_batch(
            "INSERT INTO skill VALUES(90,'Ｃ＃','ｃ＃');
             INSERT INTO story_skill(story_id,skill_id) VALUES(1,90);",
        )
        .unwrap();
        let skill: Kind = serde_json::from_str(r#""caseskill""#).unwrap();
        let page = options(&mut db, skill, "C#", None, Some("навык 01"), "ru").unwrap();
        assert_eq!(page.items.len(), 1);
        assert_eq!(page.items[0].value, "c#");
        assert_eq!(page.items[0].label, "Ｃ＃");
        assert!(page.selected.is_none());
    }

    #[test]
    fn exact_page_boundaries_with_and_without_a_pinned_row() {
        let mut db = seed();
        let workplace: Kind = serde_json::from_str(r#""workplace""#).unwrap();
        for (after, selected, pinned, more) in [
            ("25", "45", false, false),
            ("25", "999", false, false),
            ("25", "1", true, true),
            ("26", "1", true, false),
        ] {
            let page = options(&mut db, workplace, "", Some(after), Some(selected), "en").unwrap();
            assert_eq!(page.selected.is_some(), pinned);
            assert_eq!(page.items.len() + usize::from(pinned), PAGE_SIZE);
            assert_eq!(page.more, more);
            assert_eq!(page.before.as_deref(), more.then_some("44"));
        }
    }

    #[test]
    fn groups_duplicate_keys_and_uses_the_localized_source_labels() {
        let mut db = seed();
        db.execute_batch(
            "UPDATE vacancy SET company='  Компания   ０１  ' WHERE id=2;
             UPDATE skill SET name='Навык ０１',normalized='навык ０１' WHERE id=2;
             INSERT INTO skill VALUES(80,'Unused','unused');
             DELETE FROM vacancy_intake WHERE vacancy_id=1;
             UPDATE vacancy_intake SET url='' WHERE vacancy_id=2;
             UPDATE vacancy_intake SET url='https://spb.hh.ru/vacancy/'||vacancy_id WHERE vacancy_id IN (3,4);",
        ).unwrap();
        for (kind, query) in [
            (Kind::Company, "компания 01"),
            (Kind::Skill, "Навык 01"),
            (Kind::Source, "hh.ru"),
        ] {
            let result = options(&mut db, kind, query, None, None, "ru").unwrap();
            assert_eq!(result.items.len(), 1);
        }
        for (lang, query, value) in [
            ("ru", "Локальная запись", "manual"),
            ("en", "Local entry", "manual"),
            ("ru", "из текста", "intake"),
            ("en", "file import", "intake"),
        ] {
            let result = options(&mut db, Kind::Source, query, None, None, lang).unwrap();
            assert_eq!(result.items[0].value, value);
        }
        let empty = options(&mut db, Kind::Skill, "unused", None, Some("unused"), "en").unwrap();
        assert!(empty.items.is_empty() && empty.selected.is_none());
    }

    #[test]
    fn tracker_only_reads_the_open_job_and_referenced_rows() {
        let mut db = seed();
        let tracker = tracker_vacancies(&mut db, Some(1)).unwrap();
        assert!(tracker.available);
        assert_eq!(
            tracker.items.iter().map(|job| job.id).collect::<Vec<_>>(),
            [45, 44, 1]
        );
        let page = options(&mut db, Kind::Vacancy, "", None, Some("45"), "ru").unwrap();
        assert!(page.selected.is_none());
        assert_eq!(page.items[0].value, "44");
        db.execute_batch("INSERT INTO vacancy VALUES (46,'New','')")
            .unwrap();
        let next = options(
            &mut db,
            Kind::Vacancy,
            "",
            page.before.as_deref(),
            None,
            "ru",
        )
        .unwrap();
        assert_eq!(next.items[0].value, "24");
        db.execute_batch("INSERT OR IGNORE INTO application SELECT id,'applied','' FROM vacancy")
            .unwrap();
        assert!(!tracker_vacancies(&mut db, None).unwrap().available);
        assert!(
            options(&mut db, Kind::Vacancy, "", None, None, "ru")
                .unwrap()
                .items
                .is_empty()
        );
    }
}
