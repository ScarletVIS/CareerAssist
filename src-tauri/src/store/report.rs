use super::{Owner, Result};
use careerassist::{
    brief,
    model::{Analysis, Experience, Requirement, Skill, Source, UserSkill, Vacancy},
    render,
};
use rusqlite::{Connection, Transaction};

#[cfg(test)]
pub(crate) fn report(conn: &mut Connection, id: i64) -> Result<String> {
    report_localized(conn, id, false)
}

pub(crate) fn report_localized(conn: &mut Connection, id: i64, english: bool) -> Result<String> {
    let tx = conn.transaction()?;
    let (title, company): (String, String) =
        tx.query_row("SELECT title,company FROM vacancy WHERE id=?1", [id], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?;
    let skills = Owner::Vacancy
        .skills(&tx, id)?
        .into_iter()
        .map(|(skill_id, name)| Requirement {
            skill_id,
            name: Some(name),
            required: true,
            years: None,
            any_of: None,
        })
        .collect();
    let vacancy = Vacancy {
        title,
        company: (!company.is_empty()).then_some(company),
        analysis: Some(Analysis {
            status: "done".into(),
            skills,
        }),
    };
    let cases = tx
        .prepare(
            "SELECT DISTINCT s.id, s.title, s.action, s.result, d.problem
             FROM story s
             LEFT JOIN story_detail d ON d.story_id = s.id
             JOIN story_skill ss ON ss.story_id = s.id
             JOIN vacancy_skill vs ON vs.skill_id = ss.skill_id
             WHERE vs.vacancy_id = ?1
             ORDER BY s.id",
        )?
        .query_map([id], |row| {
            let story_id = row.get(0)?;
            let skills = Owner::Story.skills(&tx, story_id)?;
            Ok(Source {
                id: row.get(0)?,
                title: row.get(1)?,
                action: row.get(2)?,
                result: row.get(3)?,
                description: row.get(4)?,
                solution: None,
                skill_ids: skills.into_iter().map(|(id, _)| id).collect(),
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let profile_skills = Owner::Profile
        .skills(&tx, 1)?
        .into_iter()
        .map(|(id, name)| UserSkill {
            skill: Skill {
                id: Some(id),
                name: Some(name),
            },
            years_of_experience: None,
        })
        .collect();
    let projects = experience_examples(&tx, id, "project")?;
    let work_experiences = experience_examples(&tx, id, "workplace")?;
    tx.commit()?;
    let profile = Experience {
        cases,
        skills: profile_skills,
        projects,
        work_experiences,
    };
    Ok(render::html_localized(
        &brief::build(&profile, &vacancy)?,
        english,
    ))
}

fn experience_examples(
    tx: &Transaction,
    vacancy: i64,
    kind: &str,
) -> rusqlite::Result<Vec<Source>> {
    tx.prepare(
        "SELECT e.id, e.title, e.company, e.description FROM experience_entry e
         WHERE e.kind=?2 AND EXISTS (
           SELECT 1 FROM experience_skill es JOIN vacancy_skill vs USING(skill_id)
           WHERE es.entry_id=e.id AND vs.vacancy_id=?1
         ) ORDER BY e.id",
    )?
    .query_map(rusqlite::params![vacancy, kind], |row| {
        let id = row.get(0)?;
        let title: String = row.get(1)?;
        let company: String = row.get(2)?;
        Ok(Source {
            id: row.get(0)?,
            title: if company.is_empty() {
                title
            } else {
                format!("{title} — {company}")
            },
            description: row.get(3)?,
            action: None,
            solution: None,
            result: None,
            skill_ids: Owner::Experience
                .skills(tx, id)?
                .into_iter()
                .map(|(id, _)| id)
                .collect(),
        })
    })?
    .collect()
}
