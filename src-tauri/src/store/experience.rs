use super::{MAX_SAFE_ID, Owner, Result};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Kind {
    Workplace,
    Project,
    Achievement,
}

impl Kind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Workplace => "workplace",
            Self::Project => "project",
            Self::Achievement => "achievement",
        }
    }

    fn read(value: &str) -> rusqlite::Result<Self> {
        match value {
            "workplace" => Ok(Self::Workplace),
            "project" => Ok(Self::Project),
            "achievement" => Ok(Self::Achievement),
            _ => Err(rusqlite::Error::InvalidQuery),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Entry {
    pub id: Option<i64>,
    pub kind: Kind,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub company: String,
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub employment: String,
    #[serde(default)]
    pub work_format: String,
    #[serde(default)]
    pub start_month: String,
    #[serde(default)]
    pub end_month: String,
    #[serde(default)]
    pub ongoing: bool,
    pub team_size: Option<u32>,
    pub workplace_id: Option<i64>,
    pub project_id: Option<i64>,
    #[serde(default)]
    pub skills: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct StoryDetails {
    pub workplace_id: Option<i64>,
    pub project_id: Option<i64>,
    pub kind: String,
    pub importance: Option<u8>,
    pub problem: String,
    pub mistake: String,
    pub lesson: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Snapshot {
    pub entries: Vec<Entry>,
    pub case_details: BTreeMap<i64, StoryDetails>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Section {
    Cases,
    Workplaces,
    Projects,
    Achievements,
    Skills,
}

fn valid_month(value: &str) -> bool {
    value.is_empty()
        || (value.len() == 7
            && value.as_bytes()[4] == b'-'
            && value.as_bytes()[..4].iter().all(u8::is_ascii_digit)
            && &value[..4] != "0000"
            && matches!(
                &value[5..],
                "01" | "02" | "03" | "04" | "05" | "06" | "07" | "08" | "09" | "10" | "11" | "12"
            ))
}

impl Entry {
    pub(super) fn validate(&self) -> Result<()> {
        if self.title.trim().is_empty()
            || (self.kind == Kind::Workplace && self.company.trim().is_empty())
        {
            return Err("Укажите название, а для места работы также компанию. / Enter a title and, for a workplace, a company.".into());
        }
        if !valid_month(&self.start_month)
            || !valid_month(&self.end_month)
            || (!self.end_month.is_empty() && (self.ongoing || self.end_month < self.start_month))
        {
            return Err("Проверьте период работы. / Check the dates.".into());
        }
        if !matches!(
            self.employment.as_str(),
            "" | "fullTime" | "partTime" | "contract" | "freelance" | "internship"
        ) || !matches!(
            self.work_format.as_str(),
            "" | "remote" | "office" | "hybrid"
        ) {
            return Err("Проверьте занятость и формат работы. / Check employment type and work arrangement.".into());
        }
        if self.team_size == Some(0)
            || (self.kind != Kind::Project && (self.team_size.is_some() || !self.role.is_empty()))
            || (self.kind == Kind::Workplace && self.workplace_id.is_some())
            || (self.kind != Kind::Achievement && self.project_id.is_some())
            || (self.kind != Kind::Workplace
                && (!self.company.is_empty()
                    || !self.employment.is_empty()
                    || !self.work_format.is_empty()))
        {
            return Err(
                "Поля не соответствуют виду опыта. / Check the fields for this entry type.".into(),
            );
        }
        Ok(())
    }
}

impl StoryDetails {
    fn validate(&self) -> Result<()> {
        if !matches!(
            self.kind.as_str(),
            "" | "feature" | "refactoring" | "incident" | "other"
        ) || self
            .importance
            .is_some_and(|value| !(1..=5).contains(&value))
        {
            return Err(
                "Проверьте тип и значимость кейса. / Check the case type and importance.".into(),
            );
        }
        Ok(())
    }
}

// Store the project's current workplace in one place. A case or achievement can
// instead point directly to a workplace when it has no project.
fn direct_workplace(
    workplace: Option<i64>,
    project: Option<i64>,
    lookup: impl Fn(i64) -> Result<Option<(Kind, Option<i64>)>>,
) -> Result<Option<i64>> {
    if let Some(id) = project {
        let Some((Kind::Project, employer)) = lookup(id)? else {
            return Err("Проект не найден. / Project not found.".into());
        };
        if workplace.is_some() && workplace != employer {
            return Err(
                "Проект связан с другим местом работы. / The project's workplace does not match."
                    .into(),
            );
        }
        Ok(None)
    } else if let Some(id) = workplace {
        if !matches!(lookup(id)?, Some((Kind::Workplace, _))) {
            return Err("Место работы не найдено. / Workplace not found.".into());
        }
        Ok(workplace)
    } else {
        Ok(None)
    }
}

fn lookup(conn: &Connection, id: i64) -> Result<Option<(Kind, Option<i64>)>> {
    Ok(conn
        .query_row(
            "SELECT kind,workplace_id FROM experience_entry WHERE id=?1",
            [id],
            |row| Ok((Kind::read(&row.get::<_, String>(0)?)?, row.get(1)?)),
        )
        .optional()?)
}

pub(crate) fn snapshot(tx: &Transaction) -> Result<Snapshot> {
    section_snapshot(tx, None)
}

// A tab needs its own cards and just the parents it displays. Editors query
// their paged choices separately. Backups always use the complete snapshot.
pub(crate) fn section_snapshot(tx: &Transaction, section: Option<Section>) -> Result<Snapshot> {
    let filter = match section {
        None => "1",
        Some(Section::Cases) => {
            "id IN (SELECT workplace_id FROM story_detail
                    UNION SELECT project_id FROM story_detail
                    UNION SELECT p.workplace_id FROM story_detail d
                          JOIN experience_entry p ON p.id=d.project_id)"
        }
        Some(Section::Workplaces) => "kind='workplace'",
        Some(Section::Projects) => {
            "kind='project' OR id IN (SELECT workplace_id FROM experience_entry WHERE kind='project')"
        }
        Some(Section::Achievements) => {
            "kind='achievement' OR id IN (SELECT coalesce(project_id,workplace_id)
                                           FROM experience_entry WHERE kind='achievement')"
        }
        Some(Section::Skills) => "id IN (SELECT entry_id FROM experience_skill)",
    };
    let mut stmt = tx.prepare(&format!(
        "SELECT id,kind,title,description,company,role,employment,work_format,start_month,end_month,ongoing,
                team_size,workplace_id,project_id FROM experience_entry WHERE {filter} ORDER BY id"
    ))?;
    let entries = stmt
        .query_map([], |row| {
            let id = row.get(0)?;
            let kind = Kind::read(&row.get::<_, String>(1)?)?;
            let full = match section {
                None => true,
                Some(Section::Workplaces) => kind == Kind::Workplace,
                Some(Section::Projects) => kind == Kind::Project,
                Some(Section::Achievements) => kind == Kind::Achievement,
                Some(Section::Cases | Section::Skills) => false,
            };
            Ok(Entry {
                id: Some(id),
                kind,
                title: row.get(2)?,
                description: if full { row.get(3)? } else { String::new() },
                company: row.get(4)?,
                role: row.get(5)?,
                employment: row.get(6)?,
                work_format: row.get(7)?,
                start_month: row.get(8)?,
                end_month: row.get(9)?,
                ongoing: row.get(10)?,
                team_size: row.get(11)?,
                workplace_id: row.get(12)?,
                project_id: row.get(13)?,
                skills: if full || section == Some(Section::Skills) {
                    Owner::Experience
                        .skills(tx, id)?
                        .into_iter()
                        .map(|(_, name)| name)
                        .collect()
                } else {
                    Vec::new()
                },
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut case_details = BTreeMap::new();
    if section == Some(Section::Projects) {
        let mut stmt = tx
            .prepare("SELECT story_id,project_id FROM story_detail WHERE project_id IS NOT NULL")?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            case_details.insert(
                row.get(0)?,
                StoryDetails {
                    project_id: row.get(1)?,
                    ..Default::default()
                },
            );
        }
    } else if section.is_none() || section == Some(Section::Cases) {
        case_details = story_details(tx)?;
    }
    Ok(Snapshot {
        entries,
        case_details,
    })
}

fn story_details(tx: &Transaction) -> Result<BTreeMap<i64, StoryDetails>> {
    let mut stmt = tx.prepare(
        "SELECT story_id,workplace_id,project_id,kind,importance,problem,mistake,lesson FROM story_detail ORDER BY story_id",
    )?;
    let mut case_details = BTreeMap::new();
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let details = StoryDetails {
            workplace_id: row.get(1)?,
            project_id: row.get(2)?,
            kind: row.get(3)?,
            importance: row.get(4)?,
            problem: row.get(5)?,
            mistake: row.get(6)?,
            lesson: row.get(7)?,
        };
        if details != StoryDetails::default() {
            case_details.insert(row.get(0)?, details);
        }
    }
    Ok(case_details)
}

pub(super) fn write_entry(tx: &Transaction, entry: &Entry) -> Result<i64> {
    entry.validate()?;
    let workplace = direct_workplace(entry.workplace_id, entry.project_id, |id| lookup(tx, id))?;
    let id = tx.query_row(
        "INSERT INTO experience_entry (id,kind,title,description,company,role,employment,work_format,start_month,end_month,
            ongoing,team_size,workplace_id,project_id) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)
         ON CONFLICT(id) DO UPDATE SET title=excluded.title,description=excluded.description,company=excluded.company,
            role=excluded.role,employment=excluded.employment,work_format=excluded.work_format,start_month=excluded.start_month,
            end_month=excluded.end_month,ongoing=excluded.ongoing,team_size=excluded.team_size,
            workplace_id=excluded.workplace_id,project_id=excluded.project_id RETURNING id",
        params![entry.id,entry.kind.as_str(),entry.title.trim(),entry.description.trim(),entry.company.trim(),entry.role.trim(),
            entry.employment.trim(),entry.work_format.trim(),entry.start_month,entry.end_month,entry.ongoing,entry.team_size,
            workplace,entry.project_id], |row| row.get(0)
    )?;
    if id > MAX_SAFE_ID {
        return Err("Исчерпаны идентификаторы записей. / No more entry IDs available.".into());
    }
    Owner::Experience.replace_skills(tx, id, &entry.skills)?;
    Ok(id)
}

pub(crate) fn save(conn: &mut Connection, entry: Entry) -> Result<i64> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if let Some(id) = entry.id
        && lookup(&tx, id)?.map(|(kind, _)| kind) != Some(entry.kind)
    {
        return Err("Запись опыта не найдена. / Experience entry not found.".into());
    }
    let id = write_entry(&tx, &entry)?;
    tx.commit()?;
    Ok(id)
}

pub(crate) fn delete(conn: &mut Connection, id: i64) -> Result<()> {
    if conn.execute("DELETE FROM experience_entry WHERE id=?1", [id])? == 0 {
        return Err("Запись опыта не найдена. / Experience entry not found.".into());
    }
    Ok(())
}

pub(crate) fn write_story_details(
    tx: &Transaction,
    story_id: i64,
    details: &StoryDetails,
) -> Result<()> {
    details.validate()?;
    if *details == StoryDetails::default() {
        tx.execute("DELETE FROM story_detail WHERE story_id=?1", [story_id])?;
        return Ok(());
    }
    let workplace = direct_workplace(details.workplace_id, details.project_id, |id| {
        lookup(tx, id)
    })?;
    tx.execute(
        "INSERT INTO story_detail(story_id,workplace_id,project_id,kind,importance,problem,mistake,lesson)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8)
         ON CONFLICT(story_id) DO UPDATE SET workplace_id=excluded.workplace_id,project_id=excluded.project_id,
           kind=excluded.kind,importance=excluded.importance,problem=excluded.problem,mistake=excluded.mistake,lesson=excluded.lesson",
        params![story_id,workplace,details.project_id,details.kind,details.importance,details.problem.trim(),details.mistake.trim(),details.lesson.trim()]
    )?;
    Ok(())
}

pub(crate) fn validate(
    snapshot: &Snapshot,
    case_ids: &HashSet<i64>,
    skill_names: &HashSet<String>,
) -> Result<()> {
    let mut parents = HashMap::new();
    for entry in &snapshot.entries {
        let id = entry.id.unwrap_or_default();
        if !(1..=MAX_SAFE_ID).contains(&id)
            || parents
                .insert(id, (entry.kind, entry.workplace_id))
                .is_some()
        {
            return Err("Некорректный ID записи опыта. / Invalid experience entry ID.".into());
        }
        entry.validate()?;
        let mut seen = HashSet::new();
        for skill in &entry.skills {
            let key = skill.to_lowercase();
            if !skill_names.contains(&key) || !seen.insert(key) {
                return Err("Неверная связь навыка и опыта. / Invalid experience skill.".into());
            }
        }
    }
    let parent = |id| Ok(parents.get(&id).copied());
    for entry in &snapshot.entries {
        direct_workplace(entry.workplace_id, entry.project_id, parent)?;
    }
    for (id, details) in &snapshot.case_details {
        if !case_ids.contains(id) {
            return Err("Неизвестный кейс в опыте. / Unknown case in experience.".into());
        }
        details.validate()?;
        direct_workplace(details.workplace_id, details.project_id, parent)?;
    }
    Ok(())
}

pub(crate) fn clear(tx: &Transaction) -> Result<()> {
    tx.execute_batch("DELETE FROM story_detail; DELETE FROM experience_entry;")?;
    Ok(())
}

pub(crate) fn restore(tx: &Transaction, snapshot: &Snapshot) -> Result<()> {
    for kind in [Kind::Workplace, Kind::Project, Kind::Achievement] {
        for entry in snapshot.entries.iter().filter(|entry| entry.kind == kind) {
            write_entry(tx, entry)?;
        }
    }
    for (id, details) in &snapshot.case_details {
        write_story_details(tx, *id, details)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
