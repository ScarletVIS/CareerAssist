use super::Result;
pub(crate) use careerassist::fit::Conditions;
use careerassist::fit::{Assessment, Language, RemoteScope, assess};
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
    #[serde(default, skip_serializing_if = "String::is_empty")]
    description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    employment_type: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct VacancyDetails {
    pub description: String,
    pub location: String,
    pub work_format: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote_scope: Option<RemoteScope>,
    pub employment_type: Option<String>,
    pub salary_min: Option<u32>,
    pub salary: Option<u32>,
    pub currency: String,
    pub period: String,
    pub salary_net: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub salary_basis_unknown: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Requirements {
    pub months: Option<u32>,
    pub languages: Vec<Language>,
    pub seniority: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Report {
    profile: Conditions,
    vacancy: Conditions,
    description: String,
    covered_skills: u32,
    required_skills: u32,
    assessment: Assessment,
}

fn decode(data: Option<String>) -> Result<Conditions> {
    Ok(match data {
        Some(json) => serde_json::from_str(&json)?,
        None => Conditions::default(),
    })
}

pub(crate) fn profile_conditions(conn: &Connection) -> Result<Conditions> {
    decode(
        conn.query_row("SELECT conditions FROM fit_profile WHERE id=1", [], |row| {
            row.get(0)
        })
        .optional()?,
    )
}

pub(super) fn assessment_profile(conn: &Connection) -> Result<Conditions> {
    let mut profile = profile_conditions(conn)?;
    (profile.location, profile.work_format, profile.country) = conn.query_row(
        "SELECT location, work_format, COALESCE(json_extract(details, '$.country'), '')
         FROM profile WHERE id=1",
        [],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    Ok(profile)
}

pub(super) struct VacancyInput {
    pub id: i64,
    pub conditions: Conditions,
    pub description: String,
    pub employment_type: Option<String>,
    pub matched_skills: Vec<String>,
    pub covered_skills: u32,
    pub required_skills: u32,
}

pub(super) fn vacancy_inputs(conn: &Connection, id: Option<i64>) -> Result<Vec<VacancyInput>> {
    let mut stmt = conn.prepare_cached(
        "SELECT v.id, f.conditions, COALESCE(f.description, ''), f.employment_type,
         json_group_array(skill.name ORDER BY skill.normalized) FILTER (WHERE
         EXISTS (SELECT 1 FROM profile_skill p WHERE p.skill_id=vs.skill_id)
         OR EXISTS (SELECT 1 FROM story_skill s WHERE s.skill_id=vs.skill_id)
         OR EXISTS (SELECT 1 FROM experience_skill es JOIN experience_entry e ON e.id=es.entry_id
                    WHERE es.skill_id=vs.skill_id AND e.kind IN ('workplace','project'))), COUNT(vs.skill_id)
         FROM vacancy v
         LEFT JOIN vacancy_skill vs ON v.id=vs.vacancy_id
         LEFT JOIN skill ON skill.id=vs.skill_id
         LEFT JOIN fit_vacancy f ON v.id=f.vacancy_id
         WHERE v.id BETWEEN ?1 AND ?2 GROUP BY v.id"
    )?;
    let mut rows = stmt.query(params![id.unwrap_or(i64::MIN), id.unwrap_or(i64::MAX)])?;
    let mut inputs = Vec::new();
    while let Some(row) = rows.next()? {
        let matched_skills: Vec<String> = serde_json::from_str(&row.get::<_, String>(4)?)?;
        inputs.push(VacancyInput {
            id: row.get(0)?,
            conditions: decode(row.get(1)?)?,
            description: row.get(2)?,
            employment_type: row.get(3)?,
            covered_skills: u32::try_from(matched_skills.len())?,
            matched_skills,
            required_skills: row.get(5)?,
        });
    }
    Ok(inputs)
}

pub(crate) fn get(conn: &mut Connection, id: i64) -> Result<Report> {
    let tx = conn.transaction()?;
    let profile = assessment_profile(&tx)?;
    let VacancyInput {
        conditions: vacancy,
        description,
        covered_skills,
        required_skills,
        ..
    } = vacancy_inputs(&tx, Some(id))?
        .pop()
        .ok_or(rusqlite::Error::QueryReturnedNoRows)?;
    let assessment = assess(&profile, &vacancy, covered_skills, required_skills);
    tx.commit()?;
    Ok(Report {
        profile,
        vacancy,
        description,
        covered_skills,
        required_skills,
        assessment,
    })
}

fn validate_conditions(id: Option<i64>, item: &Conditions) -> Result<()> {
    item.validate()?;
    if !item.country.is_empty()
        || (id.is_none() && (!item.location.is_empty() || !item.work_format.is_empty()))
    {
        return Err("Страна, город и формат работы изменяются в профиле.".into());
    }
    if id.is_none() && item.remote_scope.is_some() {
        return Err("География удалённой работы задаётся в вакансии. / Set eligible remote work locations on the vacancy.".into());
    }
    if id.is_none() && item.salary_min.is_some() {
        return Err(
            "В профиле укажите минимальную оплату. / Enter your minimum pay in your profile."
                .into(),
        );
    }
    if id.is_some()
        && (!matches!(
            item.work_format.as_str(),
            "" | "remote" | "office" | "hybrid"
        ) || item.relocation)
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

fn validate_card_fields(description: &str, employment_type: Option<&str>) -> Result<()> {
    if description.chars().count() > 2000 {
        return Err(
            "Сократите описание до 2000 символов. / Shorten the description to 2,000 characters."
                .into(),
        );
    }
    if !matches!(
        employment_type,
        None | Some("fullTime" | "partTime" | "internship")
    ) {
        return Err("Выберите тип занятости. / Choose an employment type.".into());
    }
    Ok(())
}

fn write_card_fields(
    conn: &Connection,
    id: i64,
    description: &str,
    employment_type: Option<&str>,
) -> Result<()> {
    validate_card_fields(description, employment_type)?;
    conn.execute(
        "UPDATE fit_vacancy SET description=?2, employment_type=?3 WHERE vacancy_id=?1",
        params![id, description.trim(), employment_type],
    )?;
    Ok(())
}

fn vacancy_conditions(conn: &Connection, id: i64) -> Result<Conditions> {
    decode(
        conn.query_row(
            "SELECT conditions FROM fit_vacancy WHERE vacancy_id=?1",
            [id],
            |row| row.get(0),
        )
        .optional()?,
    )
}

pub(super) fn fill_vacancy_location(
    conn: &Connection,
    id: i64,
    details: &VacancyDetails,
) -> Result<()> {
    let mut conditions = vacancy_conditions(conn, id)?;
    if conditions.location.is_empty() {
        conditions.location = details.location.trim().to_owned();
    }
    if conditions.work_format.is_empty() {
        conditions.work_format = details.work_format.trim().to_owned();
    }
    if conditions.remote_scope.is_none() {
        conditions.remote_scope.clone_from(&details.remote_scope);
    }
    save(conn, Some(id), &conditions)
}

pub(super) fn save_vacancy_details(
    conn: &Connection,
    id: i64,
    details: &VacancyDetails,
    requirements: Option<&Requirements>,
) -> Result<()> {
    let mut conditions = vacancy_conditions(conn, id)?;
    conditions.location = details.location.trim().to_owned();
    conditions.work_format = details.work_format.trim().to_owned();
    conditions.remote_scope.clone_from(&details.remote_scope);
    conditions.salary_min = details.salary_min;
    conditions.salary = details.salary;
    conditions.currency = details.currency.trim().to_ascii_uppercase();
    conditions.period = details.period.trim().to_owned();
    conditions.salary_net = details.salary_net;
    conditions.salary_basis_unknown = details.salary_basis_unknown;
    if let Some(requirements) = requirements {
        conditions.months = requirements.months;
        conditions.languages.clone_from(&requirements.languages);
        conditions.seniority.clone_from(&requirements.seniority);
    }
    save(conn, Some(id), &conditions)?;
    write_card_fields(
        conn,
        id,
        &details.description,
        details.employment_type.as_deref(),
    )
}

pub(crate) fn snapshot(conn: &Connection) -> Result<BackupFit> {
    let mut stmt = conn
        .prepare("SELECT vacancy_id,conditions,description,employment_type FROM fit_vacancy ORDER BY vacancy_id")?;
    let mut rows = stmt.query([])?;
    let mut vacancies = Vec::new();
    while let Some(row) = rows.next()? {
        let json: String = row.get(1)?;
        vacancies.push(VacancyConditions {
            vacancy_id: row.get(0)?,
            conditions: serde_json::from_str(&json)?,
            description: row.get(2)?,
            employment_type: row.get(3)?,
        });
    }
    Ok(BackupFit {
        profile: profile_conditions(conn)?,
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
        validate_card_fields(&vacancy.description, vacancy.employment_type.as_deref())?;
    }
    Ok(())
}

/// Called inside the transaction that restores the complete backup.
pub(crate) fn restore(conn: &Connection, backup: &BackupFit) -> Result<()> {
    conn.execute("DELETE FROM fit_vacancy", [])?;
    save(conn, None, &backup.profile)?;
    for vacancy in &backup.vacancies {
        save(conn, Some(vacancy.vacancy_id), &vacancy.conditions)?;
        write_card_fields(
            conn,
            vacancy.vacancy_id,
            &vacancy.description,
            vacancy.employment_type.as_deref(),
        )?;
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
            remote_scope: Some(RemoteScope::Worldwide),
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
