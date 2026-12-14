use crate::{Db, store, with_db};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Gaps {
    vacancy_count: usize,
    vacancies_without_requirements: usize,
    skills: Vec<SkillGap>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SkillGap {
    skill: String,
    vacancy_count: usize,
    declared: bool,
    cases: Vec<Case>,
    experience: Vec<Experience>,
}

#[derive(Deserialize, Serialize)]
struct Case {
    id: i64,
    title: String,
}

#[derive(Deserialize, Serialize)]
struct Experience {
    id: i64,
    kind: ExperienceKind,
    title: String,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum ExperienceKind {
    Project,
    Workplace,
}

#[tauri::command]
pub(crate) fn experience_gaps_report(db: Db<'_>, ids: Vec<i64>) -> Result<Gaps, String> {
    with_db(db, |conn| report(conn, &ids))
}

fn report(conn: &mut Connection, ids: &[i64]) -> store::Result<Gaps> {
    let ids = serde_json::to_string(ids)?;
    let tx = conn.transaction()?;
    // Count vacancies independently from the number of skills or examples joined to them.
    let (vacancy_count, vacancies_without_requirements) = tx.query_row(
        "SELECT COUNT(*), COUNT(*) FILTER (WHERE NOT EXISTS
             (SELECT 1 FROM vacancy_skill vs WHERE vs.vacancy_id=v.id))
         FROM vacancy v WHERE v.id IN (SELECT value FROM json_each(?1))",
        [&ids],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let skills = collect_skills(&tx, &ids)?;
    tx.commit()?;
    Ok(Gaps {
        vacancy_count,
        vacancies_without_requirements,
        skills,
    })
}

fn collect_skills(conn: &Connection, ids: &str) -> store::Result<Vec<SkillGap>> {
    // As in the vacancy report, profile skills are declarations. Only directly
    // tagged cases count as case examples, and workplace/project evidence is separate.
    let mut stmt = conn.prepare(
        "WITH demand AS (
             SELECT vs.skill_id, COUNT(*) AS vacancies FROM vacancy_skill vs
             WHERE vs.vacancy_id IN (SELECT value FROM json_each(?1))
             GROUP BY vs.skill_id
         )
         SELECT sk.name, demand.vacancies,
                EXISTS (SELECT 1 FROM profile_skill ps WHERE ps.skill_id=sk.id),
                (SELECT json_group_array(json_object('id', s.id, 'title', s.title) ORDER BY s.id DESC)
                 FROM story_skill ss JOIN story s ON s.id=ss.story_id WHERE ss.skill_id=sk.id),
                (SELECT json_group_array(
                     json_object('id', e.id, 'kind', e.kind, 'title', e.title) ORDER BY e.id DESC)
                 FROM experience_skill es JOIN experience_entry e ON e.id=es.entry_id
                 WHERE es.skill_id=sk.id AND e.kind IN ('workplace','project'))
         FROM demand JOIN skill sk ON sk.id=demand.skill_id
         ORDER BY demand.vacancies DESC, sk.normalized",
    )?;
    let mut rows = stmt.query([ids])?;
    let mut skills = Vec::new();
    while let Some(row) = rows.next()? {
        skills.push(SkillGap {
            skill: row.get(0)?,
            vacancy_count: row.get(1)?,
            declared: row.get(2)?,
            cases: serde_json::from_str(&row.get::<_, String>(3)?)?,
            experience: serde_json::from_str(&row.get::<_, String>(4)?)?,
        });
    }
    // Stable sort keeps demand and alphabetical order among equally supported skills.
    skills.sort_by_key(|skill| (skill.cases.len().min(2), !skill.experience.is_empty()));
    Ok(skills)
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

        let outcome = serde_json::to_value(report(&mut db, &[1, 2, 2, 4, 400]).unwrap()).unwrap();
        assert_eq!(outcome["vacancyCount"], 3);
        assert_eq!(outcome["vacanciesWithoutRequirements"], 1);
        assert_eq!(
            outcome["skills"],
            serde_json::json!([
                {"skill":"Go","vacancyCount":1,"declared":true,"cases":[],"experience":[]},
                {"skill":"Rust","vacancyCount":1,"declared":false,"cases":[],
                 "experience":[{"id":9,"kind":"project","title":"Gateway"}]},
                {"skill":"CI/CD","vacancyCount":2,"declared":false,"cases":[{"id":8,"title":"Rollout"}],
                 "experience":[{"id":8,"kind":"workplace","title":"Team"}]},
            ])
        );
        let empty = report(&mut db, &[]).unwrap();
        assert_eq!(empty.vacancy_count, 0);
        assert!(empty.skills.is_empty());
    }
}
