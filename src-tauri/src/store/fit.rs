use super::Result;
pub(crate) use careerassist::fit::Conditions;
use careerassist::fit::{Assessment, assess};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Default, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct BackupFit {
    profile: Conditions,
    vacancies: Vec<VacancyConditions>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct VacancyConditions {
    vacancy_id: i64,
    conditions: Conditions,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Report {
    profile: Conditions,
    vacancy: Conditions,
    covered_skills: u32,
    required_skills: u32,
    assessment: Assessment,
}

fn load(conn: &Connection, id: Option<i64>) -> Result<Conditions> {
    let data: Option<String> = match id {
        Some(id) => conn
            .query_row(
                "SELECT conditions FROM fit_vacancy WHERE vacancy_id=?1",
                [id],
                |row| row.get(0),
            )
            .optional()?,
        None => conn
            .query_row("SELECT conditions FROM fit_profile WHERE id=1", [], |row| {
                row.get(0)
            })
            .optional()?,
    };
    Ok(match data {
        Some(json) => serde_json::from_str(&json)?,
        None => Conditions::default(),
    })
}

pub(crate) fn profile_conditions(conn: &Connection) -> Result<Conditions> {
    load(conn, None)
}

pub(crate) fn get(conn: &mut Connection, id: i64) -> Result<Report> {
    let tx = conn.transaction()?;
    let mut profile = load(&tx, None)?;
    (profile.location, profile.work_format) = tx.query_row(
        "SELECT location, work_format FROM profile WHERE id=1",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let vacancy = load(&tx, Some(id))?;
    let (covered_skills, required_skills) = tx.query_row(
        "SELECT COUNT(CASE WHEN EXISTS (SELECT 1 FROM profile_skill p WHERE p.skill_id=vs.skill_id) OR EXISTS (SELECT 1 FROM story_skill s WHERE s.skill_id=vs.skill_id)
         OR EXISTS (SELECT 1 FROM experience_skill es JOIN experience_entry e ON e.id=es.entry_id
                    WHERE es.skill_id=vs.skill_id AND e.kind IN ('workplace','project')) THEN 1 END), COUNT(vs.skill_id)
         FROM vacancy v LEFT JOIN vacancy_skill vs ON v.id=vs.vacancy_id WHERE v.id=?1 GROUP BY v.id", [id], |row| Ok((row.get(0)?, row.get(1)?))
    )?;
    let assessment = assess(&profile, &vacancy, covered_skills, required_skills);
    tx.commit()?;
    Ok(Report {
        profile,
        vacancy,
        covered_skills,
        required_skills,
        assessment,
    })
}

fn validate_conditions(id: Option<i64>, item: &Conditions) -> Result<()> {
    item.validate()?;
    if id.is_none() && (!item.location.is_empty() || !item.work_format.is_empty()) {
        return Err("Город и формат работы изменяются в профиле.".into());
    }
    if id.is_some()
        && (!matches!(
            item.work_format.as_str(),
            "" | "remote" | "office" | "hybrid"
        ) || item.relocation
            || item.salary_net)
    {
        return Err("Проверьте формат работы в вакансии.".into());
    }
    Ok(())
}

pub(crate) fn save(conn: &Connection, id: Option<i64>, item: &Conditions) -> Result<()> {
    validate_conditions(id, item)?;
    let json = serde_json::to_string(item)?;
    if let Some(id) = id {
        conn.execute("INSERT INTO fit_vacancy(vacancy_id,conditions) VALUES(?1,?2) ON CONFLICT(vacancy_id) DO UPDATE SET conditions=excluded.conditions", params![id, json])?;
    } else {
        conn.execute("INSERT INTO fit_profile(id,conditions) VALUES(1,?1) ON CONFLICT(id) DO UPDATE SET conditions=excluded.conditions", [json])?;
    }
    Ok(())
}

pub(crate) fn snapshot(conn: &Connection) -> Result<BackupFit> {
    let mut stmt =
        conn.prepare("SELECT vacancy_id,conditions FROM fit_vacancy ORDER BY vacancy_id")?;
    let mut rows = stmt.query([])?;
    let mut vacancies = Vec::new();
    while let Some(row) = rows.next()? {
        let json: String = row.get(1)?;
        vacancies.push(VacancyConditions {
            vacancy_id: row.get(0)?,
            conditions: serde_json::from_str(&json)?,
        });
    }
    Ok(BackupFit {
        profile: load(conn, None)?,
        vacancies,
    })
}

pub(crate) fn validate(backup: &BackupFit, vacancy_ids: &HashSet<i64>) -> Result<()> {
    validate_conditions(None, &backup.profile)?;
    let mut seen = HashSet::new();
    for vacancy in &backup.vacancies {
        if !vacancy_ids.contains(&vacancy.vacancy_id) || !seen.insert(vacancy.vacancy_id) {
            return Err("Условия связаны с неизвестной или повторяющейся вакансией.".into());
        }
        validate_conditions(Some(vacancy.vacancy_id), &vacancy.conditions)?;
    }
    Ok(())
}

/// Called inside the transaction that restores the complete backup.
pub(crate) fn restore(conn: &Connection, backup: &BackupFit) -> Result<()> {
    conn.execute("DELETE FROM fit_vacancy", [])?;
    save(conn, None, &backup.profile)?;
    for vacancy in &backup.vacancies {
        save(conn, Some(vacancy.vacancy_id), &vacancy.conditions)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{
        self, Job, Story,
        workspace::{self, Profile},
    };
    use std::path::Path;

    #[test]
    fn fit_refreshes_from_shared_profile_and_case_evidence_and_roundtrips() {
        let mut db = store::open(Path::new(":memory:")).unwrap();
        let id = store::save_job(
            &mut db,
            Job {
                id: None,
                title: "Rust engineer".into(),
                company: String::new(),
                skills: vec!["Rust".into(), "SQL".into()],
            },
        )
        .unwrap();
        assert_eq!(get(&mut db, id).unwrap().covered_skills, 0);
        store::save_story(
            &mut db,
            Story {
                id: None,
                title: "DB migration".into(),
                action: "Migrated".into(),
                result: "Complete".into(),
                skills: vec!["sql".into()],
            },
        )
        .unwrap();
        workspace::save_profile(
            &mut db,
            Profile {
                skills: vec!["SQL".into(), "Rust".into()],
                work_format: "Remote".into(),
                ..Default::default()
            },
        )
        .unwrap();
        let job = Conditions {
            months: Some(24),
            work_format: "remote".into(),
            ..Default::default()
        };
        save(&db, Some(id), &job).unwrap();
        let candidate = Conditions {
            months: Some(12),
            ..Default::default()
        };
        save(&db, None, &candidate).unwrap();
        let report = get(&mut db, id).unwrap();
        assert_eq!((report.covered_skills, report.required_skills), (2, 2));
        assert_eq!(report.assessment.location, Some(100));
        assert_eq!(report.assessment.experience, Some(50));
        let saved = snapshot(&db).unwrap();
        validate(&saved, &HashSet::from([id])).unwrap();
        assert!(validate(&saved, &HashSet::new()).is_err());
        restore(&db, &BackupFit::default()).unwrap();
        assert!(get(&mut db, id).unwrap().assessment.experience.is_none());
        restore(&db, &saved).unwrap();
        assert_eq!(get(&mut db, id).unwrap().assessment.experience, Some(50));
        assert!(get(&mut db, id + 1).is_err());
        assert!(save(&db, Some(id + 1), &job).is_err());
    }
}
