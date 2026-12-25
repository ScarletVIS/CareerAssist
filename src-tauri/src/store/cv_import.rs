use super::experience::{self, Entry, Kind, StoryDetails};
use super::experience_context::SavedContext;
use super::experience_names::same_name;
use super::vacancy_cards::dropdown::PAGE_SIZE;
use super::workspace::profile_details::{Contact, Education, Position, ProfileDetails};
use super::{Result, Story, fit, import, read_cases, workspace, write_story};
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
        self.validate_draft(&[]).map_err(|error| error.to_string())
    }

    fn validate_draft(&self, choices: &[ExperienceChoice]) -> Result<()> {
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
        for choice in choices {
            let key = choice.key.as_str();
            match choice.kind {
                Kind::Workplace if workplaces.insert(key) => {}
                // Saved projects supply their own workplace. Only accept a project link.
                Kind::Project if projects.insert(key, "").is_none() => {}
                _ => return Err(INVALID_LINK.into()),
            }
        }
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
const STALE_LINK: &str = "Связи с опытом изменились. Откройте этот чат снова из истории. / Experience links changed. Reopen this chat from history.";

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
    choices: Vec<ExperienceChoice>,
    #[serde(skip_serializing_if = "HashMap::is_empty")]
    suggested_links: HashMap<String, HashMap<usize, SuggestedLink>>,
}

#[derive(Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
enum SuggestedLink {
    WorkplaceKey(String),
    ProjectKey(String),
}

#[derive(Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ExperienceChoice {
    key: String,
    id: i64,
    kind: Kind,
    title: String,
    company: String,
    start_month: String,
    workplace_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    owner_key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    owner_label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    owner_company: Option<String>,
}

#[derive(Serialize)]
pub(crate) struct ExperiencePage {
    items: Vec<ExperienceChoice>,
    before: Option<String>,
    more: bool,
}

fn saved_key(id: i64, reserved: &HashSet<String>) -> String {
    let mut key = format!("saved:{id}");
    while reserved.contains(&key) {
        key.push(':');
    }
    key
}

// Keep the saved fields unchanged for stale-link checks. A linked project also
// carries a display label so choosing it never needs a second page of employers.
const CHOICES: &str = "SELECT e.id,e.kind,e.title,e.company,e.start_month,e.workplace_id,
    concat_ws(' · ',NULLIF(w.title,''),NULLIF(w.company,''),NULLIF(w.start_month,'')),w.company
    FROM experience_entry e LEFT JOIN experience_entry w ON w.id=e.workplace_id AND w.kind='workplace'";

impl ExperienceChoice {
    fn read(row: &rusqlite::Row<'_>, reserved: &HashSet<String>) -> rusqlite::Result<Self> {
        let id = row.get(0)?;
        let kind = match row.get_ref(1)?.as_str()? {
            "workplace" => Kind::Workplace,
            "project" => Kind::Project,
            _ => return Err(rusqlite::Error::InvalidQuery),
        };
        let workplace_id: Option<i64> = row.get(5)?;
        Ok(Self {
            key: saved_key(id, reserved),
            id,
            kind,
            title: row.get(2)?,
            company: row.get(3)?,
            start_month: row.get(4)?,
            workplace_id,
            owner_key: workplace_id.map(|id| saved_key(id, reserved)),
            owner_label: if workplace_id.is_some() {
                Some(row.get(6)?)
            } else {
                None
            },
            owner_company: row.get(7)?,
        })
    }

    fn check(&self, entries: &[Entry]) -> Result<()> {
        // A colliding draft card may have been unchecked since preview.
        if self.key.trim_end_matches(':') != format!("saved:{}", self.id)
            || !entries.iter().any(|entry| {
                entry.id == Some(self.id)
                    && entry.kind == self.kind
                    && entry.title == self.title
                    && entry.company == self.company
                    && entry.start_month == self.start_month
                    && entry.workplace_id == self.workplace_id
            })
        {
            return Err(STALE_LINK.into());
        }
        Ok(())
    }
}

fn identity(value: &str) -> String {
    value
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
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
    fn for_draft(draft: &Draft, entries: &[Entry], context: &SavedContext) -> Self {
        let employer = context.workplace.as_ref().and_then(|work| work.id);
        let mut matches = Self::default();
        for row in &draft.workplaces {
            let role = identity(&row.title);
            let candidates = entries.iter().filter_map(|saved| {
                (saved.kind == Kind::Workplace
                    && same_name(&saved.company, &row.company)
                    && identity(&saved.title) == role
                    && compatible_work_period(row, saved))
                .then_some(saved.id)
                .flatten()
            });
            // Repeated stints in the same role may be distinguished by the
            // explicitly named project or by "my last position" in the chat.
            let preferred =
                employer.filter(|id| candidates.clone().any(|candidate| candidate == *id));
            if let Some(id) = preferred.or_else(|| unique_id(candidates)) {
                matches.workplaces.insert(row.key.clone(), id);
            }
        }
        for row in &draft.projects {
            let workplace = matches.workplaces.get(&row.workplace_key).copied();
            if workplace.is_none()
                && (!row.workplace_key.is_empty() || context.block_unscoped_project)
            {
                continue;
            }
            let candidates = entries.iter().filter_map(|saved| {
                (saved.kind == Kind::Project
                    && same_name(&saved.title, &row.title)
                    && compatible_work_period(row, saved)
                    && workplace
                        .or(employer)
                        .is_none_or(|id| saved.workplace_id == Some(id)))
                .then_some(saved.id)
                .flatten()
            });
            let preferred = context
                .project
                .as_ref()
                .map(|p| p.id)
                .filter(|id| candidates.clone().any(|candidate| candidate == *id));
            if let Some(id) = preferred.or_else(|| unique_id(candidates)) {
                matches.projects.insert(row.key.clone(), id);
            }
        }
        matches
    }

    fn suggest_links(
        &mut self,
        draft: &Draft,
        context: &SavedContext,
        reserved: &HashSet<String>,
        pinned: &mut HashSet<i64>,
    ) {
        let employer = context.workplace.as_ref().and_then(|work| work.id);
        let project = context.project.as_ref().map(|item| item.id);
        // A single context cannot assign unrelated records in a mixed draft.
        if draft
            .workplaces
            .iter()
            .any(|row| self.workplaces.get(&row.key).copied() != employer || employer.is_none())
        {
            return;
        }
        if let [row] = draft.projects.as_slice()
            && row.workplace_key.is_empty()
            && !self.projects.contains_key(&row.key)
            && project.is_none()
            && let Some(id) = employer
        {
            pinned.insert(id);
            self.suggested_links
                .entry("projects".into())
                .or_default()
                .insert(0, SuggestedLink::WorkplaceKey(saved_key(id, reserved)));
        }
        if draft
            .projects
            .iter()
            .any(|row| self.projects.get(&row.key).copied() != project || project.is_none())
        {
            return;
        }
        // Without explicit per-record links we cannot tell which of several
        // stories or awards the user meant to associate with this project.
        let (kind, work, proj) = match (draft.cases.as_slice(), draft.achievements.as_slice()) {
            ([row], []) => ("cases", &row.workplace_key, &row.project_key),
            ([], [row]) => ("achievements", &row.workplace_key, &row.project_key),
            _ => return,
        };
        if !proj.is_empty() || context.block_unscoped_project {
            return;
        }
        let link = if let Some(id) = project {
            pinned.insert(id);
            SuggestedLink::ProjectKey(saved_key(id, reserved))
        } else if work.is_empty()
            && let Some(id) = employer
        {
            pinned.insert(id);
            SuggestedLink::WorkplaceKey(saved_key(id, reserved))
        } else {
            return;
        };
        self.suggested_links
            .insert(kind.into(), HashMap::from([(0, link)]));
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
                return Err(STALE_LINK.into());
            }
        }
        Ok(())
    }
}

pub(super) fn experience_matches(
    tx: &Transaction<'_>,
    draft: &Draft,
    context: &SavedContext,
) -> Result<ExperienceMatches> {
    // A preview matches only identity and period. Never fetch descriptions,
    // achievements, skill lists or story details just to build a dropdown.
    let entries = tx
        .prepare(
            "SELECT id,kind,title,company,start_month,end_month,ongoing,workplace_id
         FROM experience_entry WHERE (?1 AND kind='workplace') OR (?2 AND kind='project')",
        )?
        .query_map(
            [!draft.workplaces.is_empty(), !draft.projects.is_empty()],
            |row| {
                Ok(Entry {
                    id: Some(row.get(0)?),
                    kind: if row.get_ref(1)?.as_str()? == "workplace" {
                        Kind::Workplace
                    } else {
                        Kind::Project
                    },
                    title: row.get(2)?,
                    company: row.get(3)?,
                    start_month: row.get(4)?,
                    end_month: row.get(5)?,
                    ongoing: row.get(6)?,
                    workplace_id: row.get(7)?,
                    description: String::new(),
                    role: String::new(),
                    employment: String::new(),
                    work_format: String::new(),
                    team_size: None,
                    project_id: None,
                    skills: Vec::new(),
                })
            },
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut matches = ExperienceMatches::for_draft(draft, &entries, context);
    let reserved = draft
        .groups()
        .into_iter()
        .flat_map(|(_, rows)| rows)
        .map(|row| row.key.clone())
        .collect();
    let mut pinned = matches
        .workplaces
        .values()
        .chain(matches.projects.values())
        .copied()
        .collect();
    matches.suggest_links(draft, context, &reserved, &mut pinned);
    if !pinned.is_empty() {
        matches.choices = tx
            .prepare(&format!(
                "WITH pinned(id) AS (SELECT value FROM json_each(?1))
             {CHOICES} WHERE e.id IN (SELECT id FROM pinned UNION SELECT workplace_id
             FROM experience_entry WHERE id IN pinned) ORDER BY e.id"
            ))?
            .query_map([serde_json::to_string(&pinned)?], |row| {
                ExperienceChoice::read(row, &reserved)
            })?
            .collect::<rusqlite::Result<_>>()?;
    }
    Ok(matches)
}

pub(super) fn experience_options(
    tx: &Transaction<'_>,
    kind: Kind,
    query: &str,
    before: Option<&str>,
    reserved: &HashSet<String>,
) -> Result<ExperiencePage> {
    let kind = match kind {
        Kind::Workplace => "workplace",
        Kind::Project => "project",
        Kind::Achievement => return Err(INVALID_LINK.into()),
    };
    let cursor = before
        .map(str::parse::<i64>)
        .transpose()?
        .unwrap_or(i64::MIN);
    let filter = "e.kind=?1 AND e.id>?2 AND (trim(?3)='' OR instr(
        vacancy_key(concat_ws(' · ',NULLIF(e.title,''),NULLIF(coalesce(w.company,e.company),''),NULLIF(e.start_month,''))),
        vacancy_key(?3))>0)";
    let items = tx
        .prepare_cached(&format!("{CHOICES} WHERE {filter} ORDER BY e.id LIMIT ?4"))?
        .query_map(rusqlite::params![kind, cursor, query, PAGE_SIZE], |row| {
            ExperienceChoice::read(row, reserved)
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let more = items.len() == PAGE_SIZE
        && tx
            .prepare_cached(&format!("SELECT EXISTS({CHOICES} WHERE {filter})"))?
            .query_row(
                rusqlite::params![kind, items.last().unwrap().id, query],
                |row| row.get(0),
            )?;
    let before = more.then(|| items.last().unwrap().id.to_string());
    Ok(ExperiencePage {
        items,
        before,
        more,
    })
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
    let choices = match policy {
        MatchPolicy::ReuseExperience(Some(expected)) => expected.choices.as_slice(),
        _ => &[],
    };
    draft.validate_draft(choices)?;
    if draft.is_empty() {
        return Err(
            "В черновике нет записей для импорта. / There are no records to import.".into(),
        );
    }
    let snapshot = experience::snapshot(tx)?;
    let mut workplaces = HashMap::new();
    let mut projects = HashMap::new();
    for choice in choices {
        choice.check(&snapshot.entries)?;
        match choice.kind {
            Kind::Workplace => workplaces.insert(choice.key.as_str(), choice.id),
            Kind::Project => projects.insert(choice.key.as_str(), choice.id),
            Kind::Achievement => return Err(INVALID_LINK.into()),
        };
    }
    let matches = match policy {
        MatchPolicy::Exact => ExperienceMatches::default(),
        MatchPolicy::ReuseExperience(expected) => {
            let mut matches =
                ExperienceMatches::for_draft(&draft, &snapshot.entries, &SavedContext::default());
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
    let mut stories: Vec<_> = read_cases(tx)?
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
    use crate::store::{backup, library, open, read_library, save_story_with_details};
    use std::path::Path;

    fn experience_matches(conn: &mut Connection, draft: &Draft) -> Result<ExperienceMatches> {
        super::experience_matches(&conn.transaction()?, draft, &SavedContext::default())
    }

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
    fn chat_links_to_chosen_saved_ids_without_importing_or_counting_them() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.sqlite");
        let mut conn = open(&path).unwrap();
        let saved = serde_json::from_str(
            r#"{
            "workplaces":[
                {"key":"a","title":"Engineer","company":"Studio"},
                {"key":"b","title":"Engineer","company":"Lab"}
            ],
            "projects":[
                {"key":"x","title":"Delivery","workplaceKey":"a"},
                {"key":"y","title":"Delivery","workplaceKey":"b"}
            ],
            "achievements":[{"title":"Award"}]
        }"#,
        )
        .unwrap();
        apply(&mut conn, saved).unwrap();
        let draft: Draft = serde_json::from_str(
            r#"{
            "projects":[{"key":"saved:1","title":"New project"}],
            "cases":[{"title":"Deployment"}]
        }"#,
        )
        .unwrap();
        let mut review = experience_matches(&mut conn, &draft).unwrap();
        assert!(review.choices.is_empty());
        for kind in [Kind::Workplace, Kind::Project] {
            let page = experience_options(
                &conn.transaction().unwrap(),
                kind,
                "",
                None,
                &HashSet::from(["saved:1".into()]),
            )
            .unwrap();
            review.choices.extend(page.items);
        }
        assert_eq!(review.choices.len(), 4);
        assert!(review.choices.iter().all(|choice| choice.key != "saved:1"));
        let studio = review
            .choices
            .iter()
            .find(|c| c.company == "Studio")
            .unwrap();
        let project = review
            .choices
            .iter()
            .find(|c| c.title == "Delivery" && c.workplace_id != Some(studio.id))
            .unwrap();
        let (employer_id, project_id) = (studio.id, project.id);
        let selected = serde_json::json!({
            "projects":[{"key":"saved:1","title":"New project","workplaceKey":studio.key}],
            "achievements":[{"title":"New award","projectKey":project.key}],
            "cases":[
                {"title":"Deployment","projectKey":project.key},
                {"title":"Mentoring","workplaceKey":studio.key}
            ]
        });
        review
            .choices
            .retain(|c| [employer_id, project_id].contains(&c.id));
        let review = serde_json::from_value(serde_json::to_value(review).unwrap()).unwrap();
        let draft: Draft = serde_json::from_value(selected.clone()).unwrap();
        assert!(draft.validate().is_err());
        assert!(apply(&mut conn, draft).is_err());
        let tx = conn.transaction().unwrap();
        let result = apply_experience_in(
            &tx,
            serde_json::from_value(selected).unwrap(),
            Some(&review),
        )
        .unwrap();
        assert_eq!((result.added, result.existing), (4, 0));
        tx.commit().unwrap();
        drop(conn);

        let mut conn = open(&path).unwrap();
        let tx = conn.transaction().unwrap();
        let current = experience::snapshot(&tx).unwrap();
        assert_eq!(current.entries.len(), 7);
        let entry = |title: &str| current.entries.iter().find(|e| e.title == title).unwrap();
        assert_eq!(entry("New project").workplace_id, Some(employer_id));
        assert_eq!(entry("New award").project_id, Some(project_id));
        let cases = read_library(&tx).unwrap().cases;
        let details = |title: &str| {
            let story = cases.iter().find(|s| s.title == title).unwrap();
            &current.case_details[&story.id.unwrap()]
        };
        assert_eq!(details("Deployment").project_id, Some(project_id));
        assert_eq!(details("Deployment").workplace_id, None);
        assert_eq!(details("Mentoring").workplace_id, Some(employer_id));
    }

    #[test]
    fn chat_rejects_a_saved_project_moved_after_preview_before_writing() {
        let mut conn = open(Path::new(":memory:")).unwrap();
        apply(&mut conn, serde_json::from_str(CV).unwrap()).unwrap();
        let mut review = experience_matches(&mut conn, &Draft::default()).unwrap();
        review.choices = experience_options(
            &conn.transaction().unwrap(),
            Kind::Project,
            "",
            None,
            &HashSet::new(),
        )
        .unwrap()
        .items;
        let project = &review.choices[0];
        let draft = serde_json::from_value(serde_json::json!({
            "workplaces":[{"key":"new","title":"Lead","company":"New employer"}],
            "cases":[{"title":"Deployment","projectKey":project.key}]
        }))
        .unwrap();
        conn.execute(
            "UPDATE experience_entry SET workplace_id=NULL WHERE id=?1",
            [project.id],
        )
        .unwrap();
        let tx = conn.transaction().unwrap();
        assert!(
            matches!(apply_experience_in(&tx, draft, Some(&review)), Err(e) if e.to_string() == STALE_LINK)
        );
        assert_eq!(experience::snapshot(&tx).unwrap().entries.len(), 3);
        assert_eq!(read_library(&tx).unwrap().cases.len(), 1);
    }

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
        assert_eq!(matches.choices.len(), 2);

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
