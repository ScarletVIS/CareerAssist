use super::experience::{self, Entry, Kind, StoryDetails};
use super::workspace::profile_details::{Contact, Education, Position, ProfileDetails};
use super::{Result, Story, fit, import, read_library, workspace, write_story};
use careerassist::fit::Language;
use rusqlite::{Connection, Transaction, TransactionBehavior};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Draft {
    profile: CvProfile,
    workplaces: Vec<CvEntry>,
    projects: Vec<CvEntry>,
    achievements: Vec<CvEntry>,
    cases: Vec<CvCase>,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
struct CvProfile {
    name: String,
    family_name: String,
    role: String,
    location: String,
    summary: String,
    country: String,
    months: Option<u32>,
    contacts: Vec<Contact>,
    education: Vec<Education>,
    languages: Vec<Language>,
    positions: Vec<Position>,
    skills: Vec<String>,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
struct CvEntry {
    key: String,
    title: String,
    company: String,
    description: String,
    role: String,
    employment: String,
    work_format: String,
    start_month: String,
    end_month: String,
    ongoing: bool,
    team_size: Option<u32>,
    workplace_key: String,
    project_key: String,
    skills: Vec<String>,
}

impl CvEntry {
    fn entry(&self, kind: Kind, workplace_id: Option<i64>, project_id: Option<i64>) -> Entry {
        Entry {
            id: None,
            kind,
            title: self.title.trim().into(),
            description: self.description.trim().into(),
            company: self.company.trim().into(),
            role: self.role.trim().into(),
            employment: self.employment.trim().into(),
            work_format: self.work_format.trim().into(),
            start_month: self.start_month.trim().into(),
            end_month: self.end_month.trim().into(),
            ongoing: self.ongoing,
            team_size: self.team_size,
            workplace_id,
            project_id,
            skills: self.skills.clone(),
        }
    }
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
struct CvCase {
    title: String,
    action: String,
    result: String,
    problem: String,
    mistake: String,
    lesson: String,
    workplace_key: String,
    project_key: String,
    skills: Vec<String>,
}

fn validate_skills(skills: &[String]) -> Result<()> {
    if skills.iter().any(|skill| skill.trim().is_empty()) {
        return Err("Укажите название каждого навыка. / Enter a name for every skill.".into());
    }
    Ok(())
}

impl Draft {
    pub(crate) fn clear_profile(&mut self) {
        self.profile = CvProfile::default();
    }

    pub(crate) fn is_empty(&self) -> bool {
        let profile = &self.profile;
        [
            &profile.name,
            &profile.family_name,
            &profile.role,
            &profile.location,
            &profile.summary,
            &profile.country,
        ]
        .into_iter()
        .all(|value| value.trim().is_empty())
            && profile.months.is_none()
            && profile.contacts.is_empty()
            && profile.education.is_empty()
            && profile.languages.is_empty()
            && profile.positions.is_empty()
            && profile.skills.is_empty()
            && self.workplaces.is_empty()
            && self.projects.is_empty()
            && self.achievements.is_empty()
            && self.cases.is_empty()
    }

    fn groups(&self) -> [(Kind, &[CvEntry]); 3] {
        [
            (Kind::Workplace, &self.workplaces),
            (Kind::Project, &self.projects),
            (Kind::Achievement, &self.achievements),
        ]
    }

    pub(crate) fn validate(&self) -> std::result::Result<(), String> {
        self.validate_draft().map_err(|error| error.to_string())
    }

    fn validate_draft(&self) -> Result<()> {
        let mut details = ProfileDetails::default();
        details.country = self.profile.country.trim().into();
        details.contacts.clone_from(&self.profile.contacts);
        details.education.clone_from(&self.profile.education);
        details.positions.clone_from(&self.profile.positions);
        details.validate()?;
        fit::Conditions {
            languages: self.profile.languages.clone(),
            ..Default::default()
        }
        .validate()?;
        validate_skills(&self.profile.skills)?;

        let mut workplaces = HashSet::new();
        let mut projects = HashMap::new();
        for (kind, group) in self.groups() {
            for row in group {
                row.entry(kind, None, None).validate()?;
                validate_skills(&row.skills)?;
                let key = row.key.as_str();
                let workplace = row.workplace_key.as_str();
                let project = row.project_key.as_str();
                let valid = match kind {
                    Kind::Workplace => {
                        workplace.is_empty()
                            && project.is_empty()
                            && !key.trim().is_empty()
                            && workplaces.insert(key)
                    }
                    Kind::Project => {
                        project.is_empty()
                            && !key.trim().is_empty()
                            && (workplace.is_empty() || workplaces.contains(workplace))
                            && projects.insert(key, workplace).is_none()
                    }
                    Kind::Achievement => valid_links(workplace, project, &workplaces, &projects),
                };
                if !valid {
                    return Err(INVALID_LINK.into());
                }
            }
        }
        for case in &self.cases {
            if case.title.trim().is_empty() {
                return Err("Введите название кейса. / Enter a case title.".into());
            }
            validate_skills(&case.skills)?;
            if !valid_links(
                &case.workplace_key,
                &case.project_key,
                &workplaces,
                &projects,
            ) {
                return Err(INVALID_LINK.into());
            }
        }
        Ok(())
    }
}

const INVALID_LINK: &str =
    "Проверьте связи между записями опыта. / Check the links between experience records.";

fn valid_links(
    workplace: &str,
    project: &str,
    workplaces: &HashSet<&str>,
    projects: &HashMap<&str, &str>,
) -> bool {
    if project.is_empty() {
        workplace.is_empty() || workplaces.contains(workplace)
    } else {
        projects
            .get(project)
            .is_some_and(|owner| workplace.is_empty() || *owner == workplace)
    }
}

fn fill(target: &mut String, value: &str) {
    if target.trim().is_empty() && !value.trim().is_empty() {
        *target = value.trim().into();
    }
}

fn merge_profile(tx: &Transaction, incoming: CvProfile) -> Result<bool> {
    let previous = workspace::get_profile(tx)?;
    let mut profile = previous.clone();
    fill(&mut profile.name, &incoming.name);
    fill(&mut profile.role, &incoming.role);
    fill(&mut profile.location, &incoming.location);
    fill(&mut profile.summary, &incoming.summary);
    let mut skills = import::keys(&profile.skills);
    profile
        .skills
        .extend(incoming.skills.into_iter().filter(|name| {
            skills.insert(
                name.split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .to_lowercase(),
            )
        }));
    let mut details = profile.details.take().unwrap_or_default();
    fill(&mut details.family_name, &incoming.family_name);
    fill(&mut details.country, &incoming.country);
    for mut contact in incoming.contacts {
        contact.value = contact.value.trim().into();
        if details.contacts.iter().any(|current| {
            current.kind == contact.kind
                && (current.value == contact.value
                    || (contact.kind == "email"
                        && current.value.eq_ignore_ascii_case(&contact.value)))
        }) {
            continue;
        }
        contact.primary &= !details.contacts.iter().any(|item| item.primary);
        details.contacts.push(contact);
    }
    for position in incoming.positions {
        if !details.positions.contains(&position) {
            details.positions.push(position);
        }
    }
    for education in incoming.education {
        if !details.education.contains(&education) {
            details.education.push(education);
        }
    }
    profile.details = (!details.is_empty()).then_some(details);
    let profile_updated = profile != previous;
    if profile_updated {
        workspace::write_profile(tx, &profile)?;
    }

    let previous = fit::profile_conditions(tx)?;
    let mut conditions = previous.clone();
    conditions.months = conditions.months.or(incoming.months);
    for language in incoming.languages {
        if let Some(current) = conditions
            .languages
            .iter_mut()
            .find(|item| item.code == language.code)
        {
            fill(&mut current.level, &language.level);
            fill(&mut current.certificate, &language.certificate);
        } else {
            conditions.languages.push(language);
        }
    }
    let conditions_updated = conditions != previous;
    if conditions_updated {
        fit::save(tx, None, &conditions)?;
    }
    Ok(profile_updated || conditions_updated)
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Imported {
    pub(super) added: usize,
    pub(super) existing: usize,
    profile_updated: bool,
}

fn entry_key(mut entry: Entry) -> Entry {
    entry.id = None;
    entry.skills = import::keys(&entry.skills).into_iter().collect();
    entry
}

fn story_key(mut story: Story) -> Story {
    story.id = None;
    story.skills = import::keys(&story.skills).into_iter().collect();
    story
}

#[derive(Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ExperienceMatches {
    pub(crate) workplaces: HashMap<String, i64>,
    pub(crate) projects: HashMap<String, i64>,
}

fn identity(value: &str) -> String {
    value
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn project_identity(value: &str) -> String {
    let value = value.trim();
    let unquoted = [('«', '»'), ('“', '”'), ('"', '"')]
        .into_iter()
        .find_map(|(opening, closing)| value.strip_prefix(opening)?.strip_suffix(closing));
    identity(unquoted.unwrap_or(value))
}

fn compatible_work_period(row: &CvEntry, saved: &Entry) -> bool {
    let compatible = |a: &str, b: &str| a.is_empty() || b.is_empty() || a == b;
    compatible(row.start_month.trim(), &saved.start_month)
        && compatible(row.end_month.trim(), &saved.end_month)
        && !(row.ongoing && !saved.end_month.is_empty())
        && !(saved.ongoing && !row.end_month.trim().is_empty())
}

fn unique_id(mut candidates: impl Iterator<Item = i64>) -> Option<i64> {
    let id = candidates.next()?;
    candidates.next().is_none().then_some(id)
}

impl ExperienceMatches {
    fn for_draft(draft: &Draft, entries: &[Entry]) -> Self {
        let mut matches = Self::default();
        for row in &draft.workplaces {
            let company = identity(&row.company);
            let role = identity(&row.title);
            let candidates = entries.iter().filter_map(|saved| {
                (saved.kind == Kind::Workplace
                    && identity(&saved.company) == company
                    && identity(&saved.title) == role
                    && compatible_work_period(row, saved))
                .then_some(saved.id)
                .flatten()
            });
            if let Some(id) = unique_id(candidates) {
                matches.workplaces.insert(row.key.clone(), id);
            }
        }
        for row in &draft.projects {
            let title = project_identity(&row.title);
            let workplace = matches.workplaces.get(&row.workplace_key).copied();
            if title.is_empty() || (!row.workplace_key.is_empty() && workplace.is_none()) {
                continue;
            }
            let candidates = entries.iter().filter_map(|saved| {
                (saved.kind == Kind::Project
                    && project_identity(&saved.title) == title
                    && workplace.is_none_or(|id| saved.workplace_id == Some(id)))
                .then_some(saved.id)
                .flatten()
            });
            if let Some(id) = unique_id(candidates) {
                matches.projects.insert(row.key.clone(), id);
            }
        }
        matches
    }

    fn ensure_review_matches(&self, draft: &Draft, expected: &Self) -> Result<()> {
        for (rows, before, current) in [
            (&draft.workplaces, &expected.workplaces, &self.workplaces),
            (&draft.projects, &expected.projects, &self.projects),
        ] {
            if rows.iter().any(|row| {
                before
                    .get(&row.key)
                    .is_some_and(|id| current.get(&row.key) != Some(id))
            }) {
                return Err("Связи с опытом изменились. Откройте этот чат снова из истории. / Experience links changed. Reopen this chat from history.".into());
            }
        }
        Ok(())
    }
}

pub(super) fn experience_matches(
    conn: &mut Connection,
    draft: &Draft,
) -> Result<ExperienceMatches> {
    let tx = conn.transaction()?;
    let snapshot = experience::snapshot(&tx)?;
    Ok(ExperienceMatches::for_draft(draft, &snapshot.entries))
}

pub(crate) fn apply(conn: &mut Connection, draft: Draft) -> Result<Imported> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let result = apply_in(&tx, draft)?;
    tx.commit()?;
    Ok(result)
}

pub(super) fn apply_in(tx: &Transaction<'_>, draft: Draft) -> Result<Imported> {
    apply_draft(tx, draft, MatchPolicy::Exact)
}

pub(super) fn apply_experience_in(
    tx: &Transaction<'_>,
    draft: Draft,
    expected: Option<&ExperienceMatches>,
) -> Result<Imported> {
    apply_draft(tx, draft, MatchPolicy::ReuseExperience(expected))
}

enum MatchPolicy<'a> {
    Exact,
    ReuseExperience(Option<&'a ExperienceMatches>),
}

fn apply_draft(tx: &Transaction<'_>, draft: Draft, policy: MatchPolicy<'_>) -> Result<Imported> {
    draft.validate_draft()?;
    if draft.is_empty() {
        return Err(
            "В черновике нет записей для импорта. / There are no records to import.".into(),
        );
    }
    let snapshot = experience::snapshot(tx)?;
    let matches = match policy {
        MatchPolicy::Exact => ExperienceMatches::default(),
        MatchPolicy::ReuseExperience(expected) => {
            let mut matches = ExperienceMatches::for_draft(&draft, &snapshot.entries);
            if let Some(expected) = expected {
                matches.ensure_review_matches(&draft, expected)?;
                // A project can lose its workplace link during review. Do not broaden the
                // confirmed matches to projects at other employers when saving that selection.
                matches
                    .workplaces
                    .retain(|key, _| expected.workplaces.contains_key(key));
                matches
                    .projects
                    .retain(|key, _| expected.projects.contains_key(key));
            }
            matches
        }
    };
    let mut entries: Vec<_> = snapshot
        .entries
        .into_iter()
        .filter_map(|entry| entry.id.map(|id| (id, entry_key(entry))))
        .collect();
    let mut stories: Vec<_> = read_library(tx)?
        .cases
        .into_iter()
        .filter_map(|story| {
            story.id.map(|id| {
                (
                    story_key(story),
                    snapshot.case_details.get(&id).cloned().unwrap_or_default(),
                )
            })
        })
        .collect();
    let mut workplaces = HashMap::new();
    let mut projects = HashMap::new();
    let mut result = Imported::default();
    for (kind, group) in draft.groups() {
        for row in group {
            let project = projects.get(row.project_key.as_str()).copied();
            let workplace = workplaces.get(row.workplace_key.as_str()).copied();
            // The project already stores its workplace. Store a direct link only without a project.
            let entry = row.entry(kind, workplace.filter(|_| project.is_none()), project);
            let key = entry_key(entry.clone());
            let matched_id = match kind {
                Kind::Workplace => matches.workplaces.get(&row.key),
                Kind::Project => matches.projects.get(&row.key),
                Kind::Achievement => None,
            };
            let id = if let Some(id) = matched_id.or_else(|| {
                entries
                    .iter()
                    .find(|(_, saved)| *saved == key)
                    .map(|(id, _)| id)
            }) {
                result.existing += 1;
                *id
            } else {
                let id = experience::write_entry(tx, &entry)?;
                entries.push((id, key));
                result.added += 1;
                id
            };
            match kind {
                Kind::Workplace => {
                    workplaces.insert(row.key.as_str(), id);
                }
                Kind::Project => {
                    projects.insert(row.key.as_str(), id);
                }
                Kind::Achievement => {}
            }
        }
    }
    for case in &draft.cases {
        let project_id = projects.get(case.project_key.as_str()).copied();
        let workplace_id = workplaces
            .get(case.workplace_key.as_str())
            .copied()
            .filter(|_| project_id.is_none());
        let story = Story {
            id: None,
            title: case.title.trim().into(),
            action: case.action.trim().into(),
            result: case.result.trim().into(),
            skills: case.skills.clone(),
        };
        let details = StoryDetails {
            workplace_id,
            project_id,
            problem: case.problem.trim().into(),
            mistake: case.mistake.trim().into(),
            lesson: case.lesson.trim().into(),
            ..Default::default()
        };
        let key = story_key(story.clone());
        if stories
            .iter()
            .any(|(saved, context)| *saved == key && *context == details)
        {
            result.existing += 1;
        } else {
            let id = write_story(tx, &story, true)?;
            experience::write_story_details(tx, id, &details)?;
            stories.push((key, details));
            result.added += 1;
        }
    }
    result.profile_updated = merge_profile(tx, draft.profile)?;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{backup, library, open, save_story_with_details};
    use std::path::Path;

    const CV: &str = r#"{
      "profile": {
        "name":"Avery", "familyName":"Morgan", "months":48, "skills":["Rust"],
        "contacts":[{"kind":"email","value":"test@example.test","primary":true}],
        "education":[{"institution":"Example University","degree":"BSc"}],
        "languages":[{"code":"en","level":"c1"}]
      },
      "workplaces":[{"key":"w1","title":"Engineer","company":"Example Co","skills":["Rust"]}],
      "projects":[{"key":"p1","title":"Scheduler","workplaceKey":"w1"}],
      "achievements":[{"title":"Engineering award","projectKey":"p1"}],
      "cases":[{"title":"Scheduling recovery","action":"Changed the retry policy",
                 "result":"Recovery time fell by 20%","projectKey":"p1"}]
    }"#;

    #[test]
    fn chat_reuses_existing_employer_and_project_without_overwriting_their_details() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.sqlite");
        let mut conn = open(&path).unwrap();
        apply(&mut conn, serde_json::from_str(CV).unwrap()).unwrap();
        let original = experience::snapshot(&conn.transaction().unwrap()).unwrap();
        let employer = original.entries[0].id.unwrap();
        let project = original.entries[1].id.unwrap();
        let draft: Draft = serde_json::from_str(r#"{
            "workplaces":[{"key":"w2","title":" ENGINEER ","company":"example   co","description":"Different description"}],
            "projects":[{"key":"p2","title":"«Scheduler»","workplaceKey":"w2","role":"New details"}],
            "cases":[{"title":"Separate example","action":"Wrote a regression test","projectKey":"p2"}]
        }"#).unwrap();
        let matches = experience_matches(&mut conn, &draft).unwrap();
        assert_eq!(matches.workplaces, HashMap::from([("w2".into(), employer)]));
        assert_eq!(matches.projects, HashMap::from([("p2".into(), project)]));

        let tx = conn.transaction().unwrap();
        let result = apply_experience_in(&tx, draft, Some(&matches)).unwrap();
        assert_eq!(
            (result.added, result.existing, result.profile_updated),
            (1, 2, false)
        );
        tx.commit().unwrap();
        drop(conn);

        let mut conn = open(&path).unwrap();
        let tx = conn.transaction().unwrap();
        let current = experience::snapshot(&tx).unwrap();
        assert_eq!(current.entries, original.entries);
        let new_case = read_library(&tx)
            .unwrap()
            .cases
            .into_iter()
            .find(|story| story.title == "Separate example")
            .unwrap();
        assert_eq!(
            current.case_details[&new_case.id.unwrap()].project_id,
            Some(project)
        );
    }

    #[test]
    fn chat_matches_only_an_unambiguous_company_role_or_project() {
        let mut conn = open(Path::new(":memory:")).unwrap();
        let stored: Draft = serde_json::from_str(r#"{
            "workplaces":[
                {"key":"old","title":"Engineer","company":"Example","startMonth":"2023-01","endMonth":"2023-12"},
                {"key":"recent","title":"Engineer","company":"Example","startMonth":"2024-01"},
                {"key":"different","title":"Engineer","company":"Other"}
            ],
            "projects":[
                {"key":"one","title":"Roadmap","workplaceKey":"recent"},
                {"key":"two","title":"Roadmap","workplaceKey":"different"}
            ]
        }"#).unwrap();
        apply(&mut conn, stored).unwrap();
        let snapshot = experience::snapshot(&conn.transaction().unwrap()).unwrap();
        let employer = snapshot.entries[1].id.unwrap();
        let project = snapshot.entries[3].id.unwrap();
        let draft: Draft = serde_json::from_str(
            r#"{
            "workplaces":[
                {"key":"ambiguous","title":"Engineer","company":"Example"},
                {"key":"known","title":"Engineer","company":"Example","startMonth":"2024-01"},
                {"key":"unrelated","title":"Engineer","company":"New employer"}
            ],
            "projects":[
                {"key":"ambiguous","title":"Roadmap"},
                {"key":"scoped","title":"Roadmap","workplaceKey":"known"},
                {"key":"unrelated","title":"Roadmap","workplaceKey":"unrelated"}
            ]
        }"#,
        )
        .unwrap();
        let matches = experience_matches(&mut conn, &draft).unwrap();
        assert_eq!(
            matches.workplaces,
            HashMap::from([("known".into(), employer)])
        );
        assert_eq!(
            matches.projects,
            HashMap::from([("scoped".into(), project)])
        );
    }

    #[test]
    fn stale_review_links_fail_before_importing_any_records() {
        let mut conn = open(Path::new(":memory:")).unwrap();
        apply(&mut conn, serde_json::from_str(CV).unwrap()).unwrap();
        let draft: Draft = serde_json::from_str(
            r#"{
            "workplaces":[{"key":"new","title":"New role","company":"Another company"}],
            "projects":[{"key":"p1","title":"Scheduler"}],
            "cases":[{"title":"Separate example","projectKey":"p1"}]
        }"#,
        )
        .unwrap();
        let matches = experience_matches(&mut conn, &draft).unwrap();
        let project = matches.projects["p1"];
        experience::delete(&mut conn, project).unwrap();
        let tx = conn.transaction().unwrap();
        assert!(apply_experience_in(&tx, draft, Some(&matches)).is_err());
        assert_eq!(experience::snapshot(&tx).unwrap().entries.len(), 2);
        assert_eq!(read_library(&tx).unwrap().cases.len(), 1);
    }

    #[test]
    fn repeats_are_idempotent_and_links_survive_reopen_and_restore() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.sqlite");
        let mut conn = open(&path).unwrap();
        conn.execute("UPDATE profile SET name='Existing' WHERE id=1", [])
            .unwrap();
        let result = apply(&mut conn, serde_json::from_str(CV).unwrap()).unwrap();
        assert_eq!(
            (result.added, result.existing, result.profile_updated),
            (4, 0, true)
        );

        let result = apply(&mut conn, serde_json::from_str(CV).unwrap()).unwrap();
        assert_eq!(
            (result.added, result.existing, result.profile_updated),
            (0, 4, false)
        );
        drop(conn);

        let mut conn = open(&path).unwrap();
        let profile = workspace::get_profile(&conn).unwrap();
        assert_eq!(profile.name, "Existing");
        let details = profile.details.unwrap();
        assert_eq!(details.family_name, "Morgan");
        assert_eq!(details.contacts[0].value, "test@example.test");
        assert_eq!(details.education.len(), 1);
        assert_eq!(profile.skills, ["Rust"]);
        let conditions = fit::profile_conditions(&conn).unwrap();
        assert_eq!(conditions.months, Some(48));
        assert_eq!(conditions.languages[0].level, "c1");

        let json = backup::export(&mut conn).unwrap();
        let mut restored = open(Path::new(":memory:")).unwrap();
        backup::restore(&mut restored, &json).unwrap();
        let mut story = library(&mut restored).unwrap().cases.pop().unwrap();
        assert!(story.skills.is_empty());
        assert_eq!(story.result, "Recovery time fell by 20%");
        story.action = "Updated the retry policy".into();
        let id = save_story_with_details(&mut restored, story, None).unwrap();

        let tx = restored.transaction().unwrap();
        let experience = experience::snapshot(&tx).unwrap();
        let entries = experience.entries;
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[1].workplace_id, entries[0].id);
        assert_eq!(entries[2].project_id, entries[1].id);
        assert_eq!(experience.case_details[&id].project_id, entries[1].id);
    }

    #[test]
    fn failed_profile_write_rolls_back_all_cv_records() {
        let mut conn = open(Path::new(":memory:")).unwrap();
        conn.execute_batch(
            "CREATE TRIGGER block_fit BEFORE INSERT ON fit_profile
                            BEGIN SELECT RAISE(ABORT, 'test failure'); END;",
        )
        .unwrap();
        assert!(apply(&mut conn, serde_json::from_str(CV).unwrap()).is_err());
        let library = library(&mut conn).unwrap();
        assert!(library.cases.is_empty());
        assert!(library.skills.is_empty());
        assert_eq!(
            workspace::get_profile(&conn).unwrap(),
            workspace::Profile::default()
        );
        let tx = conn.transaction().unwrap();
        assert!(experience::snapshot(&tx).unwrap().entries.is_empty());
    }
}
