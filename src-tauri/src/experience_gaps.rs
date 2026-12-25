use crate::{Db, recommendations, store, store::vacancy_cards::dropdown::PAGE_SIZE, with_db};
use rusqlite::{Connection, Row, params};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Filter {
    All,
    Missing,
    Examples,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Gaps {
    vacancy_count: usize,
    vacancies_without_requirements: usize,
    skill_count: usize,
    supported_count: usize,
    priority: Option<SkillGap>,
    filter: Filter,
    start: usize,
    skills: Vec<SkillGap>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SkillGap {
    id: i64,
    skill: String,
    vacancy_count: usize,
    declared: bool,
    case_count: usize,
    experience_count: usize,
    cases: Vec<Evidence>,
    experience: Vec<Evidence>,
}

#[derive(Deserialize, Serialize)]
struct Evidence {
    id: i64,
    title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    kind: Option<String>,
}

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub(crate) enum EvidenceKind {
    Cases,
    Experience,
}

#[derive(Serialize)]
pub(crate) struct EvidencePage {
    items: Vec<Evidence>,
    total: usize,
    start: usize,
}

#[tauri::command]
pub(crate) async fn experience_gaps_report(
    db: Db<'_>,
    filter: Filter,
    start: usize,
) -> Result<Gaps, String> {
    with_db(db, |conn| report(conn, filter, start))
}

#[tauri::command]
pub(crate) async fn experience_gaps_evidence(
    db: Db<'_>,
    id: i64,
    kind: EvidenceKind,
    start: usize,
) -> Result<EvidencePage, String> {
    with_db(db, |conn| evidence(conn, id, kind, start))
}

fn evidence(
    conn: &mut Connection,
    id: i64,
    kind: EvidenceKind,
    start: usize,
) -> store::Result<EvidencePage> {
    let tx = conn.transaction()?;
    let source = match kind {
        EvidenceKind::Cases => {
            "SELECT s.id,s.title,NULL FROM story_skill ss
            JOIN story s ON s.id=ss.story_id WHERE ss.skill_id=?1"
        }
        EvidenceKind::Experience => {
            "SELECT e.id,e.title,e.kind FROM experience_skill es
            JOIN experience_entry e ON e.id=es.entry_id
            WHERE es.skill_id=?1 AND e.kind IN ('workplace','project')"
        }
    };
    let total: usize = tx.query_row(&format!("SELECT count(*) FROM ({source})"), [id], |row| {
        row.get(0)
    })?;
    let start = start.min(total.saturating_sub(1)) / PAGE_SIZE * PAGE_SIZE;
    let items = tx
        .prepare_cached(&format!("{source} ORDER BY 1 DESC LIMIT ?2 OFFSET ?3"))?
        .query_map(params![id, PAGE_SIZE, start], |row| {
            Ok(Evidence {
                id: row.get(0)?,
                title: row.get(1)?,
                kind: row.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    tx.commit()?;
    Ok(EvidencePage {
        items,
        total,
        start,
    })
}

fn report(conn: &mut Connection, filter: Filter, start: usize) -> store::Result<Gaps> {
    let tx = conn.transaction()?;
    let selected = recommendations::selected(&tx)?;
    let (vacancy_count, vacancies_without_requirements, all_selected) = tx.query_row(
        &format!(
            "WITH selected AS ({selected})
         SELECT COUNT(*), COUNT(*) FILTER (WHERE NOT EXISTS
             (SELECT 1 FROM vacancy_skill vs WHERE vs.vacancy_id=v.id)),
             COUNT(*) = (SELECT count(*) FROM vacancy)
         FROM selected v"
        ),
        [],
        |row| Ok((row.get(0)?, row.get(1)?, row.get::<_, bool>(2)?)),
    )?;
    let mut gaps = Gaps {
        vacancy_count,
        vacancies_without_requirements,
        skill_count: 0,
        supported_count: 0,
        priority: None,
        filter: Filter::All,
        start: 0,
        skills: Vec::new(),
    };
    if vacancy_count > vacancies_without_requirements {
        // With every vacancy selected the skill-first index already groups
        // requirements. For a subset, start from selected IDs so SQLite probes
        // only their (vacancy_id, skill_id) ranges instead of scanning all skills.
        let source = if all_selected {
            "vacancy_skill vs".to_owned()
        } else {
            format!("({selected}) v CROSS JOIN vacancy_skill vs ON vs.vacancy_id=v.id")
        };
        collect_skills(&tx, &source, filter, start, &mut gaps)?;
    }
    tx.commit()?;
    Ok(gaps)
}

// Rank the complete selection once. Only the page and the first skill need
// profile declarations and example titles. Achievements are not case evidence.
fn collect_skills(
    conn: &Connection,
    source: &str,
    filter: Filter,
    start: usize,
    result: &mut Gaps,
) -> store::Result<()> {
    let supported = match filter {
        Filter::All => None,
        Filter::Missing => Some(false),
        Filter::Examples => Some(true),
    };
    let mut stmt = conn.prepare_cached(&format!(
        "WITH demand AS (
            SELECT vs.skill_id, COUNT(*) AS vacancies FROM {source} GROUP BY vs.skill_id
         ), counts AS MATERIALIZED (
            SELECT sk.id,sk.normalized,d.vacancies,
                (SELECT COUNT(*) FROM story_skill WHERE skill_id=sk.id) AS cases,
                (SELECT COUNT(*) FROM experience_skill es JOIN experience_entry e ON e.id=es.entry_id
                 WHERE es.skill_id=sk.id AND e.kind IN ('workplace','project')) AS experience
            FROM demand d JOIN skill sk ON sk.id=d.skill_id
         ), ranked AS MATERIALIZED (
            SELECT id,vacancies,cases,experience,
                row_number() OVER (ORDER BY min(cases,2),experience>0,vacancies DESC,normalized) AS pos
            FROM counts
         ), totals AS (
            SELECT COUNT(*) AS skills, COUNT(*) FILTER (WHERE cases>0) AS supported,
                COUNT(*) FILTER (WHERE ?1 IS NULL OR (cases>0)=?1) AS matching FROM ranked
         ), bounds AS (
            SELECT *, min(?2,max(0,coalesce(nullif(matching,0),skills)-1)) / ?3 * ?3 AS start
            FROM totals
         ), page AS (
            SELECT pos FROM ranked, bounds WHERE matching=0 OR ?1 IS NULL OR (cases>0)=?1
            ORDER BY pos LIMIT ?3 OFFSET (SELECT start FROM bounds)
         ), visible AS MATERIALIZED (
            SELECT r.id,sk.name,r.vacancies,r.cases,r.experience,
                EXISTS (SELECT 1 FROM profile_skill WHERE skill_id=r.id),
                (SELECT json_object('id',s.id,'title',s.title)
                 FROM story_skill ss JOIN story s ON s.id=ss.story_id
                 WHERE ss.skill_id=r.id ORDER BY s.id DESC LIMIT 1),
                (SELECT json_object('id',e.id,'title',e.title,'kind',e.kind)
                 FROM experience_skill es JOIN experience_entry e ON e.id=es.entry_id
                 WHERE es.skill_id=r.id AND e.kind IN ('workplace','project')
                 ORDER BY e.id DESC LIMIT 1),r.pos
            FROM ranked r JOIN skill sk ON sk.id=r.id WHERE r.pos IN page OR r.pos=1
         )
         SELECT b.skills,b.supported,b.matching,b.start,p.*,tip.*
         FROM bounds b CROSS JOIN visible p
         LEFT JOIN visible tip ON tip.pos=1 AND tip.cases<2 AND p.pos=(SELECT min(pos) FROM page)
         WHERE p.pos IN page ORDER BY p.pos LIMIT ?3"
    ))?;
    // Four summary fields, then two identical projections of visible.
    const ITEM: usize = 4;
    const TIP: usize = ITEM + 9;
    let mut rows = stmt.query(params![supported, start.min(i64::MAX as usize), PAGE_SIZE])?;
    while let Some(row) = rows.next()? {
        if result.skills.is_empty() {
            result.skill_count = row.get(0)?;
            result.supported_count = row.get(1)?;
            if row.get::<_, usize>(2)? > 0 {
                result.filter = filter;
            }
            result.start = row.get(3)?;
            if row.get::<_, Option<i64>>(TIP)?.is_some() {
                result.priority = Some(read_skill(row, TIP)?);
            }
        }
        result.skills.push(read_skill(row, ITEM)?);
    }
    Ok(())
}

fn read_skill(row: &Row<'_>, offset: usize) -> store::Result<SkillGap> {
    let example = |column: usize| -> store::Result<Vec<Evidence>> {
        let raw: Option<String> = row.get(column)?;
        Ok(raw
            .as_deref()
            .map(serde_json::from_str)
            .transpose()?
            .into_iter()
            .collect())
    };
    Ok(SkillGap {
        id: row.get(offset)?,
        skill: row.get(offset + 1)?,
        vacancy_count: row.get(offset + 2)?,
        case_count: row.get(offset + 3)?,
        experience_count: row.get(offset + 4)?,
        declared: row.get(offset + 5)?,
        cases: example(offset + 6)?,
        experience: example(offset + 7)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn counts_distinct_selected_vacancies_and_keeps_evidence_types_separate() {
        let mut db = store::open(Path::new(":memory:")).unwrap();
        db.execute_batch(
            "INSERT INTO vacancy(id,title,company) VALUES (1,'Junior','A'), (2,'Senior','B'),
               (3,'Platform engineer','B'), (4,'Incomplete','C');
             INSERT INTO skill(id,name,normalized) VALUES
               (10,'CI/CD','ci/cd'), (11,'Go','go'), (12,'Rust','rust'), (13,'SQL','sql');
             INSERT INTO vacancy_skill VALUES (1,10),(1,11),(2,10),(2,12),(3,10),(3,13);
             INSERT INTO story(id,title,action,result) VALUES (8,'Rollout','Built','Released');
             INSERT INTO story_skill VALUES (8,10);
             INSERT INTO profile_skill VALUES (1,11);
             INSERT INTO experience_entry(id,kind,title,description,company,role,employment,work_format,
                 start_month,end_month,ongoing,workplace_id) VALUES
               (8,'workplace','Team','Built systems','Example','','','','','',0,NULL),
               (9,'project','Gateway','Built APIs','','','','','','',0,8),
               (10,'achievement','Promotion','Improvement','','','','','','',0,NULL);
             INSERT INTO experience_skill VALUES (8,10),(9,12),(10,11);
             INSERT INTO story_detail(story_id,project_id,kind,problem,mistake,lesson)
             VALUES (8,9,'other','','','');",
        )
        .unwrap();
        db.execute_batch(
            "CREATE TEMP TABLE recommendation_selection(id INTEGER PRIMARY KEY);
             INSERT OR IGNORE INTO recommendation_selection VALUES(1),(2),(2),(4),(400);",
        )
        .unwrap();
        let result = report(&mut db, Filter::All, 0).unwrap();
        let outcome = serde_json::to_value(result).unwrap();
        assert_eq!(outcome["vacancyCount"], 3);
        assert_eq!(outcome["vacanciesWithoutRequirements"], 1);
        assert_eq!(outcome["supportedCount"], 1);
        assert_eq!(outcome["skillCount"], 3);
        assert_eq!(outcome["filter"], "all");
        assert_eq!(outcome["priority"], outcome["skills"][0]);
        assert_eq!(
            outcome["skills"],
            serde_json::json!([
                {"id":11,"skill":"Go","vacancyCount":1,"declared":true,"caseCount":0,"experienceCount":0,"cases":[],"experience":[]},
                {"id":12,"skill":"Rust","vacancyCount":1,"declared":false,"caseCount":0,"experienceCount":1,"cases":[],
                 "experience":[{"id":9,"kind":"project","title":"Gateway"}]},
                {"id":10,"skill":"CI/CD","vacancyCount":2,"declared":false,"caseCount":1,"experienceCount":1,"cases":[{"id":8,"title":"Rollout"}],
                 "experience":[{"id":8,"kind":"workplace","title":"Team"}]},
            ])
        );
        db.execute_batch("DELETE FROM recommendation_selection WHERE id IN (1,2)")
            .unwrap();
        let incomplete = report(&mut db, Filter::Missing, 100).unwrap();
        assert_eq!(incomplete.vacancy_count, 1);
        assert_eq!(incomplete.vacancies_without_requirements, 1);
        assert!(incomplete.skills.is_empty());
        assert_eq!(incomplete.filter, Filter::All);
        db.execute_batch("DELETE FROM recommendation_selection")
            .unwrap();
        let empty = report(&mut db, Filter::Examples, 100).unwrap();
        assert_eq!(empty.vacancy_count, 0);
        assert!(empty.skills.is_empty());
        assert!(empty.priority.is_none());
        assert_eq!(empty.start, 0);
    }

    #[test]
    fn favorites_count_only_existing_vacancies_and_fall_back_to_all_after_deletion() {
        let mut db = store::open(Path::new(":memory:")).unwrap();
        db.execute_batch(
            "INSERT INTO vacancy VALUES (1,'Developer','A'),(2,'Analyst','B'),(3,'DevOps','C');
             INSERT INTO skill VALUES (1,'SQL','sql'),(2,'Rust','rust');
             INSERT INTO vacancy_skill VALUES (1,1),(2,2);
             INSERT INTO vacancy_inbox VALUES (2,'hh','favorite'),(3,'hh','favorite');",
        )
        .unwrap();
        let picked = report(&mut db, Filter::All, 0).unwrap();
        assert_eq!(
            (picked.vacancy_count, picked.vacancies_without_requirements),
            (2, 1)
        );
        assert_eq!(picked.skills.len(), 1);
        assert_eq!(picked.skills[0].skill, "Rust");
        store::delete_job(&mut db, 2).unwrap();
        let remaining = report(&mut db, Filter::All, 0).unwrap();
        assert_eq!(remaining.vacancy_count, 1);
        assert!(remaining.skills.is_empty());
        store::delete_job(&mut db, 3).unwrap();
        let all = report(&mut db, Filter::All, 0).unwrap();
        assert_eq!(all.vacancy_count, 1);
        assert_eq!(all.skills[0].skill, "SQL");
    }

    #[test]
    fn filtering_paging_and_priority_are_based_on_the_whole_selection() {
        let mut db = store::open(Path::new(":memory:")).unwrap();
        db.execute_batch(
            "WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<45)
             INSERT INTO vacancy SELECT i, 'Engineer','Lab' FROM n;
             INSERT INTO skill SELECT id,printf('Skill %02d',id),printf('skill %02d',id) FROM vacancy;
             INSERT INTO vacancy_skill SELECT id,id FROM vacancy;
             INSERT INTO vacancy_skill SELECT id,25 FROM vacancy WHERE id<>25;
             INSERT INTO story(id,title,action,result) VALUES (1,'Rollout','',''),(2,'Migration','','');
             INSERT INTO story_skill SELECT 1,id FROM skill WHERE id>23;"
        ).unwrap();

        let first = report(&mut db, Filter::All, 7).unwrap();
        assert_eq!(
            (
                first.vacancy_count,
                first.skill_count,
                first.supported_count
            ),
            (45, 45, 22)
        );
        assert_eq!((first.start, first.skills.len()), (0, 20));
        assert_eq!(first.skills[0].id, 1);
        assert_eq!(first.skills[19].id, 20);
        let last = report(&mut db, Filter::All, usize::MAX).unwrap();
        assert_eq!((last.start, last.skills.len()), (40, 5));
        assert_eq!(last.skills[4].id, 45);
        assert_eq!(last.priority.unwrap().id, 1);
        let missing = report(&mut db, Filter::Missing, 20).unwrap();
        assert_eq!(missing.filter, Filter::Missing);
        assert_eq!((missing.start, missing.skills.len()), (20, 3));
        assert_eq!(missing.skills[2].id, 23);
        let examples = report(&mut db, Filter::Examples, 0).unwrap();
        assert_eq!(examples.filter, Filter::Examples);
        assert_eq!(examples.skills.len(), 20);
        assert_eq!(
            (examples.skills[0].id, examples.skills[0].vacancy_count),
            (25, 45)
        );
        assert_eq!(examples.priority.unwrap().id, 1);
        assert_eq!((examples.skill_count, examples.supported_count), (45, 22));
        let examples = report(&mut db, Filter::Examples, 80).unwrap();
        assert_eq!((examples.start, examples.skills.len()), (20, 2));

        db.execute_batch("INSERT INTO story_skill SELECT 1,id FROM skill WHERE id<=23;")
            .unwrap();
        let fallback = report(&mut db, Filter::Missing, 0).unwrap();
        assert_eq!(fallback.filter, Filter::All);
        let priority = fallback.priority.unwrap();
        assert_eq!(priority.id, 25);
        assert_eq!(priority.cases[0].title, "Rollout");
        db.execute_batch("INSERT INTO story_skill SELECT 2,id FROM skill;")
            .unwrap();
        assert!(report(&mut db, Filter::All, 0).unwrap().priority.is_none());
        db.execute_batch("DELETE FROM story_skill;").unwrap();
        let fallback = report(&mut db, Filter::Examples, 0).unwrap();
        assert_eq!(fallback.filter, Filter::All);
        assert_eq!(fallback.priority.unwrap().id, 25);
        assert_eq!(fallback.skills.len(), 20);
    }

    #[test]
    fn prompt_and_evidence_pages_keep_the_newest_direct_examples_first() {
        let mut db = store::open(Path::new(":memory:")).unwrap();
        db.execute_batch(
            "INSERT INTO vacancy VALUES (1,'Developer','Lab');
             INSERT INTO skill VALUES (7,'SQL','sql'), (8,'Rust','rust');
             INSERT INTO vacancy_skill VALUES (1,7);
             WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<41)
             INSERT INTO story SELECT i,printf('Case %02d',i),'','' FROM n;
             INSERT INTO story_skill SELECT id,7 FROM story;
             INSERT INTO experience_entry(id,kind,title,description,company,role,employment,work_format,
                 start_month,end_month,ongoing)
             SELECT id,CASE WHEN id=41 THEN 'achievement' WHEN id%2=0 THEN 'workplace' ELSE 'project' END,
                printf('Job %02d', id),'','','','','','','',0 FROM story;
             INSERT INTO experience_skill SELECT id,7 FROM experience_entry;"
        ).unwrap();
        let row = report(&mut db, Filter::Examples, 0)
            .unwrap()
            .skills
            .pop()
            .unwrap();
        assert_eq!((row.case_count, row.experience_count), (41, 40));
        assert_eq!((row.cases.len(), row.experience.len()), (1, 1));
        assert_eq!(row.cases[0].id, 41);
        assert_eq!(row.experience[0].id, 40);
        for (kind, total) in [(EvidenceKind::Cases, 41), (EvidenceKind::Experience, 40)] {
            let mut ids = Vec::new();
            for start in (0..total).step_by(PAGE_SIZE) {
                let page = evidence(&mut db, 7, kind, start).unwrap();
                assert_eq!((page.total, page.start), (total, start));
                assert_eq!(page.items.len(), PAGE_SIZE.min(total - start));
                ids.extend(page.items.iter().map(|item| item.id));
            }
            assert_eq!(ids, (1..=total as i64).rev().collect::<Vec<_>>());
            let empty = evidence(&mut db, 8, kind, 20).unwrap();
            assert_eq!((empty.total, empty.start, empty.items.len()), (0, 0, 0));
        }
        db.execute_batch("DELETE FROM story_skill WHERE story_id=41;")
            .unwrap();
        let last = evidence(&mut db, 7, EvidenceKind::Cases, 40).unwrap();
        assert_eq!((last.total, last.start, last.items.len()), (40, 20, 20));
        assert_eq!(
            serde_json::to_value(&last.items[0]).unwrap(),
            serde_json::json!({"id":20,"title":"Case 20"})
        );
        let work = evidence(&mut db, 7, EvidenceKind::Experience, 0).unwrap();
        assert_eq!(
            serde_json::to_value(&work.items[0]).unwrap(),
            serde_json::json!({"id":40,"title":"Job 40","kind":"workplace"})
        );
    }
}
