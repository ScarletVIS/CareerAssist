use super::{Job, Result, Story, read_library, write_job, write_story};
use careerassist::model::{self, Experience, Requirement, Vacancy};
use rusqlite::{Connection, TransactionBehavior};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Kind {
    Vacancy,
    Experience,
}

#[derive(Serialize, Deserialize, Default)]
pub(crate) struct Draft {
    #[serde(rename = "profileSkills")]
    profile_skills: Vec<String>,
    vacancies: Vec<Job>,
    cases: Vec<Story>,
    // Facts from the export that require a manual decision in this desktop version.
    #[serde(skip_deserializing)]
    manual: Vec<Requirement>,
    #[serde(rename = "unknownSkillIds", skip_deserializing)]
    unknown_skill_ids: Vec<u64>,
}

pub(crate) fn preview(kind: Kind, json: &str) -> Result<Draft> {
    let mut draft = Draft::default();
    match kind {
        Kind::Vacancy => {
            let job: Vacancy = model::parse(json.as_bytes())?;
            let analysis = job
                .analysis
                .filter(|a| a.status == "done")
                .ok_or("Нужен завершённый анализ / A completed analysis is required")?;
            let mut skills = Vec::new();
            for req in analysis.skills {
                let name = req.name.as_deref().filter(|n| !n.trim().is_empty());
                if let Some(name) = name
                    && req.required
                    && req.any_of.is_none()
                {
                    skills.push(name.to_owned());
                    if req.years.is_none() {
                        continue;
                    }
                }
                draft.manual.push(req);
            }
            draft.vacancies.push(Job {
                id: None,
                title: job.title,
                company: job.company.unwrap_or_default(),
                skills,
            });
        }
        Kind::Experience => {
            let graph: Experience = model::parse(json.as_bytes())?;
            let catalog: HashMap<_, _> = graph
                .skills
                .into_iter()
                .filter_map(|s| Some((s.skill.id?, s.skill.name?)))
                .collect();
            draft.profile_skills = catalog
                .values()
                .filter(|s| !s.trim().is_empty())
                .cloned()
                .collect();
            draft.profile_skills.sort();
            for source in graph
                .cases
                .into_iter()
                .chain(graph.projects)
                .chain(graph.work_experiences)
            {
                let mut skills = Vec::new();
                for id in source.skill_ids {
                    match catalog.get(&id) {
                        Some(name) if !name.trim().is_empty() => skills.push(name.clone()),
                        _ => draft.unknown_skill_ids.push(id),
                    }
                }
                let action = [source.description, source.action, source.solution]
                    .into_iter()
                    .flatten()
                    .filter(|s| !s.trim().is_empty())
                    .collect::<Vec<_>>()
                    .join("\n");
                draft.cases.push(Story {
                    id: None,
                    title: source.title,
                    action,
                    result: source.result.unwrap_or_default(),
                    skills,
                });
            }
        }
    }
    Ok(draft)
}

pub(super) fn keys(names: &[String]) -> BTreeSet<String> {
    names
        .iter()
        .map(|n| {
            n.split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .to_lowercase()
        })
        .collect()
}

#[derive(Serialize)]
pub(crate) struct Imported {
    added: usize,
    existing: usize,
}

pub(crate) fn apply(conn: &mut Connection, draft: Draft) -> Result<Imported> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if !draft.profile_skills.is_empty() {
        let mut profile = super::workspace::get_profile(&tx)?;
        profile.skills.extend(draft.profile_skills);
        super::workspace::write_profile(&tx, &profile)?;
    }
    let current = read_library(&tx)?;
    let mut jobs: BTreeSet<_> = current
        .vacancies
        .iter()
        .map(|j| (j.title.clone(), j.company.clone(), keys(&j.skills)))
        .collect();
    let mut stories: BTreeSet<_> = current
        .cases
        .iter()
        .map(|s| {
            (
                s.title.clone(),
                s.action.clone(),
                s.result.clone(),
                keys(&s.skills),
            )
        })
        .collect();
    let total = draft.vacancies.len() + draft.cases.len();
    let mut added = 0;
    for mut j in draft.vacancies {
        j.id = None;
        if jobs.insert((
            j.title.trim().to_owned(),
            j.company.trim().to_owned(),
            keys(&j.skills),
        )) {
            write_job(&tx, &j, false)?;
            added += 1;
        }
    }
    for mut s in draft.cases {
        s.id = None;
        if stories.insert((
            s.title.trim().to_owned(),
            s.action.trim().to_owned(),
            s.result.trim().to_owned(),
            keys(&s.skills),
        )) {
            write_story(&tx, &s, false)?;
            added += 1;
        }
    }
    tx.commit()?;
    Ok(Imported {
        added,
        existing: total - added,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    const EXPERIENCE: &str = include_str!("../../../examples/experience.json");
    const VACANCY: &str = include_str!("../../../examples/vacancy.json");
    #[test]
    fn importing_twice_preserves_cases_and_reports_omitted_conditions() {
        let mut db = crate::store::open(Path::new(":memory:")).unwrap();
        let vacancy = preview(Kind::Vacancy, VACANCY).unwrap();
        assert_eq!(vacancy.manual.len(), 4);
        assert_eq!(apply(&mut db, vacancy).unwrap().added, 1);
        assert_eq!(
            apply(&mut db, preview(Kind::Experience, EXPERIENCE).unwrap())
                .unwrap()
                .added,
            2
        );
        assert_eq!(
            apply(&mut db, preview(Kind::Experience, EXPERIENCE).unwrap())
                .unwrap()
                .existing,
            2
        );
        let html = crate::store::report(&mut db, 1).unwrap();
        assert!(html.contains("1 из 2"));
        assert!(html.contains("Указано в профиле"));
        let profile = super::super::workspace::get_profile(&db).unwrap();
        assert!(profile.skills.iter().any(|name| name == "Kafka"));
    }
    #[test]
    fn failed_batch_leaves_workspace_untouched() {
        let mut db = crate::store::open(Path::new(":memory:")).unwrap();
        let mut draft = preview(Kind::Experience, EXPERIENCE).unwrap();
        draft.cases[1].skills.clear();
        assert!(apply(&mut db, draft).is_err());
        assert!(crate::store::library(&mut db).unwrap().cases.is_empty());
        assert!(
            super::super::workspace::get_profile(&db)
                .unwrap()
                .skills
                .is_empty()
        );
    }
}
