use super::{
    MAX_SAFE_ID, Result, application_replies, catalog, chat, documents, experience, fit, intake,
    interview::{self, screening},
    rehearsal, telegram_channels, vacancy_analysis, vacancy_inbox,
    workspace::{self, Application, Profile},
};
use rusqlite::{Connection, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

const VERSION: u32 = 17;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Backup {
    version: u32,
    #[serde(
        default,
        rename = "publicationHistory",
        skip_serializing_if = "Vec::is_empty"
    )]
    publication_history: Vec<super::publications::Event>,
    skills: Vec<Skill>,
    vacancies: Vec<Vacancy>,
    cases: Vec<Case>,
    profile: Profile,
    applications: Vec<Application>,
    #[serde(
        default,
        rename = "applicationReplies",
        skip_serializing_if = "Vec::is_empty"
    )]
    application_replies: Vec<application_replies::Reply>,
    #[serde(
        default,
        rename = "vacancyInbox",
        skip_serializing_if = "Option::is_none"
    )]
    vacancy_inbox: Option<vacancy_inbox::Snapshot>,
    #[serde(
        default,
        rename = "interviewPreparations",
        skip_serializing_if = "Vec::is_empty"
    )]
    interview_preparations: Vec<interview::Snapshot>,
    #[serde(
        default,
        rename = "interviewScreenings",
        skip_serializing_if = "Vec::is_empty"
    )]
    interview_screenings: Vec<screening::Snapshot>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    rehearsals: Vec<rehearsal::Snapshot>,
    documents: Vec<documents::Document>,
    tracker: workspace::TrackerDetails,
    fit: fit::BackupFit,
    experience: Option<experience::Snapshot>,
    #[serde(rename = "catalogSources")]
    catalog_sources: Option<Vec<catalog::Source>>,
    #[serde(rename = "pendingPublications")]
    pending_publications: Option<Vec<catalog::Pending>>,
    #[serde(rename = "chatTurns")]
    chat_turns: Option<Vec<chat::Turn>>,
    #[serde(rename = "intakeSources")]
    intake_sources: Option<Vec<intake::Entry>>,
    #[serde(
        default,
        rename = "vacancyAnalyses",
        skip_serializing_if = "Vec::is_empty"
    )]
    vacancy_analyses: Vec<vacancy_analysis::Entry>,
    #[serde(
        default,
        rename = "telegramChannels",
        skip_serializing_if = "Option::is_none"
    )]
    telegram_channels: Option<telegram_channels::Snapshot>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LegacyBackup {
    #[serde(rename = "version")]
    _version: u32,
    skills: Vec<Skill>,
    vacancies: Vec<Vacancy>,
    cases: Vec<Case>,
    #[serde(default)]
    profile: Profile,
    #[serde(default)]
    applications: Vec<Application>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Skill {
    id: i64,
    name: String,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Vacancy {
    id: i64,
    #[serde(default)]
    added_at: Option<i64>,
    title: String,
    company: String,
    skill_ids: Vec<i64>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Case {
    id: i64,
    title: String,
    action: String,
    result: String,
    skill_ids: Vec<i64>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Summary {
    pub(crate) vacancies: usize,
    pub(crate) cases: usize,
    pub(crate) experience: usize,
    pub(crate) skills: usize,
    pub(crate) applications: usize,
    pub(crate) documents: usize,
}

impl Backup {
    fn summary(&self) -> Summary {
        Summary {
            vacancies: self.vacancies.len(),
            cases: self.cases.len(),
            experience: self.experience.as_ref().map_or(0, |s| s.entries.len()),
            skills: self.skills.len(),
            applications: self.applications.len(),
            documents: self.documents.len(),
        }
    }

    fn parse(json: &str) -> Result<Self> {
        #[derive(Deserialize)]
        struct Header {
            version: u32,
        }
        let header: Header = serde_json::from_str(json)
            .map_err(|error| format!("Не удалось прочитать формат резервной копии: {error}"))?;
        let backup = match header.version {
            1 => serde_json::from_str::<LegacyBackup>(json).map(|old| Self {
                version: VERSION,
                publication_history: Vec::new(),
                skills: old.skills,
                vacancies: old.vacancies,
                cases: old.cases,
                profile: old.profile,
                applications: old.applications,
                application_replies: Vec::new(),
                vacancy_inbox: None,
                interview_preparations: Vec::new(),
                interview_screenings: Vec::new(),
                rehearsals: Vec::new(),
                documents: Vec::new(),
                tracker: Default::default(),
                fit: Default::default(),
                experience: Some(Default::default()),
                catalog_sources: Some(Vec::new()),
                pending_publications: Some(Vec::new()),
                chat_turns: Some(Vec::new()),
                intake_sources: Some(Vec::new()),
                vacancy_analyses: Vec::new(),
                telegram_channels: None,
            }),
            2..=VERSION => serde_json::from_str(json),
            other => {
                return Err(format!("Неподдерживаемая версия резервной копии: {other}.").into());
            }
        }
        .map_err(|error| format!("Ошибка структуры резервной копии: {error}"))?;
        backup.validate()?;
        Ok(backup)
    }

    fn validate(&self) -> Result<()> {
        let mut skill_ids = HashSet::new();
        let mut normalized_names = HashSet::new();
        for skill in &self.skills {
            valid_id(skill.id, &mut skill_ids)?;
            let display = skill.name.split_whitespace().collect::<Vec<_>>().join(" ");
            if display.is_empty() || display != skill.name {
                return Err("Название навыка пустое или содержит лишние пробелы.".into());
            }
            if !normalized_names.insert(display.to_lowercase()) {
                return Err("В справочнике повторяется название навыка.".into());
            }
        }
        let mut vacancy_ids = HashSet::new();
        let sourced_ids: HashSet<i64> = self
            .intake_sources
            .iter()
            .flatten()
            .map(|entry| entry.vacancy_id)
            .chain(
                self.catalog_sources
                    .iter()
                    .flatten()
                    .map(|entry| entry.vacancy_id),
            )
            .collect();
        for vacancy in &self.vacancies {
            valid_id(vacancy.id, &mut vacancy_ids)?;
            if vacancy
                .added_at
                .is_some_and(|time| !(1..=8640000000000).contains(&time))
            {
                return Err("Некорректная дата добавления вакансии.".into());
            }
            valid_card(
                &vacancy.title,
                &vacancy.skill_ids,
                &skill_ids,
                self.version >= 4 && sourced_ids.contains(&vacancy.id),
            )?;
        }
        if self.version < 14 && !self.publication_history.is_empty() {
            return Err("publicationHistory requires backup v14".into());
        }
        super::publications::validate(&self.publication_history, &vacancy_ids)?;
        let mut tracked = HashSet::new();
        for application in &self.applications {
            if !vacancy_ids.contains(&application.vacancy_id)
                || !tracked.insert(application.vacancy_id)
            {
                return Err("Отклик связан с неизвестной вакансией или продублирован.".into());
            }
        }
        self.profile.validate_details()?;
        let mut profile_names = HashSet::new();
        for name in &self.profile.skills {
            let key = name.to_lowercase();
            if !normalized_names.contains(&key) || !profile_names.insert(key) {
                return Err("В профиле указан неизвестный или повторяющийся навык.".into());
            }
        }
        let mut case_ids = HashSet::new();
        for case in &self.cases {
            valid_id(case.id, &mut case_ids)?;
            valid_card(&case.title, &case.skill_ids, &skill_ids, true)?;
        }
        documents::validate(&self.documents, &vacancy_ids, &case_ids, &tracked)?;
        self.tracker.validate(&tracked)?;
        if self.version < 11 && !self.interview_preparations.is_empty() {
            return Err("Ошибка структуры резервной копии: interviewPreparations.".into());
        }
        interview::validate_snapshot(&self.interview_preparations, &tracked)?;
        if self.version < 13 && !self.interview_screenings.is_empty() {
            return Err("Ошибка структуры резервной копии: interviewScreenings.".into());
        }
        screening::validate_snapshot(&self.interview_screenings, &tracked)?;
        if self.version < 16 && !self.rehearsals.is_empty() {
            return Err("Ошибка структуры резервной копии: rehearsals.".into());
        }
        rehearsal::validate_snapshot(&self.rehearsals, &vacancy_ids)?;
        if self.version < 12
            && (!self.application_replies.is_empty() || self.vacancy_inbox.is_some())
        {
            return Err(
                "Ошибка структуры резервной копии: applicationReplies/vacancyInbox.".into(),
            );
        }
        application_replies::validate(&self.application_replies, &tracked)?;
        if let Some(inbox) = &self.vacancy_inbox {
            vacancy_inbox::validate(inbox, &vacancy_ids)?;
        }
        fit::validate(&self.fit, &vacancy_ids)?;
        match (
            self.version,
            self.catalog_sources.as_deref(),
            self.pending_publications.as_deref(),
            self.chat_turns.as_deref(),
        ) {
            (2, None, None, None) if self.documents.iter().all(|doc| doc.vacancy_id.is_some()) => {}
            (3..=VERSION, Some(sources), Some(pending), Some(turns)) => {
                catalog::validate(sources, pending, &vacancy_ids)?;
                chat::validate(turns, &vacancy_ids)?;
            }
            _ => {
                return Err("Ошибка структуры резервной копии: catalogSources / pendingPublications / chatTurns.".into());
            }
        }
        match (self.version, self.intake_sources.as_deref()) {
            (2 | 3, None) => {}
            (4..=VERSION, Some(entries)) => {
                intake::validate(entries, &vacancy_ids, self.version >= 9)?
            }
            _ => return Err("Ошибка структуры резервной копии: intakeSources.".into()),
        }
        match (self.version, &self.experience) {
            (2..=4, None) => {}
            (5..=VERSION, Some(snapshot)) => {
                experience::validate(snapshot, &case_ids, &normalized_names)?
            }
            _ => return Err("Ошибка структуры резервной копии: experience.".into()),
        }
        if self.version < 9
            && (!self.vacancy_analyses.is_empty() || self.telegram_channels.is_some())
        {
            return Err(
                "Ошибка структуры резервной копии: vacancyAnalyses / telegramChannels.".into(),
            );
        }
        vacancy_analysis::validate(&self.vacancy_analyses, &vacancy_ids)?;
        if let Some(channels) = &self.telegram_channels {
            telegram_channels::validate(channels, self.version >= 10)?;
        }
        Ok(())
    }
}

fn valid_id(id: i64, ids: &mut HashSet<i64>) -> Result<()> {
    if !(1..=MAX_SAFE_ID).contains(&id) || !ids.insert(id) {
        return Err(format!("Недопустимый или повторяющийся ID: {id}.").into());
    }
    Ok(())
}

fn valid_card(
    title: &str,
    links: &[i64],
    catalog: &HashSet<i64>,
    allow_unknown_skills: bool,
) -> Result<()> {
    if title.trim().is_empty() || (links.is_empty() && !allow_unknown_skills) {
        return Err("Для каждой карточки нужны название и хотя бы один навык.".into());
    }
    let mut seen = HashSet::new();
    for id in links {
        if !catalog.contains(id) || !seen.insert(id) {
            return Err(
                format!("Карточка содержит неизвестный или повторяющийся навык #{id}.").into(),
            );
        }
    }
    Ok(())
}

fn read_links(tx: &Transaction, sql: &str) -> rusqlite::Result<HashMap<i64, Vec<i64>>> {
    let mut stmt = tx.prepare(sql)?;
    let mut rows = stmt.query([])?;
    let mut links = HashMap::<i64, Vec<i64>>::new();
    while let Some(row) = rows.next()? {
        links.entry(row.get(0)?).or_default().push(row.get(1)?);
    }
    Ok(links)
}

pub(crate) fn export(conn: &mut Connection) -> Result<String> {
    let tx = conn.transaction()?;
    let skills = tx
        .prepare("SELECT id,name FROM skill ORDER BY id")?
        .query_map([], |row| {
            Ok(Skill {
                id: row.get(0)?,
                name: row.get(1)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let profile = workspace::get_profile(&tx)?;
    let applications = workspace::list_applications(&tx)?;
    let interview_preparations = interview::snapshot(&tx)?;
    let interview_screenings = screening::snapshot(&tx)?;
    let rehearsals = rehearsal::snapshot(&tx)?;
    let application_replies = application_replies::list(&tx)?;
    let inbox = vacancy_inbox::snapshot(&tx)?;
    let vacancy_inbox = (!inbox.is_empty()).then_some(inbox);
    let mut vacancy_links = read_links(
        &tx,
        "SELECT vacancy_id,skill_id FROM vacancy_skill ORDER BY vacancy_id,skill_id",
    )?;
    let mut case_links = read_links(
        &tx,
        "SELECT story_id,skill_id FROM story_skill ORDER BY story_id,skill_id",
    )?;
    let vacancies = tx
        .prepare("SELECT id,title,company,added_at FROM vacancy JOIN vacancy_age ON vacancy_id=id ORDER BY id")?
        .query_map([], |row| {
            let id = row.get(0)?;
            Ok(Vacancy {
                id,
                added_at: row.get(3)?,
                title: row.get(1)?,
                company: row.get(2)?,
                skill_ids: vacancy_links.remove(&id).unwrap_or_default(),
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let cases = tx
        .prepare("SELECT id,title,action,result FROM story ORDER BY id")?
        .query_map([], |row| {
            let id = row.get(0)?;
            Ok(Case {
                id,
                title: row.get(1)?,
                action: row.get(2)?,
                result: row.get(3)?,
                skill_ids: case_links.remove(&id).unwrap_or_default(),
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    if !vacancy_links.is_empty() || !case_links.is_empty() {
        return Err("Обнаружена связь навыка с отсутствующей карточкой.".into());
    }
    let documents = documents::all(&tx)?;
    let tracker = workspace::tracker_details(&tx)?;
    let fit = fit::snapshot(&tx)?;
    let experience = Some(experience::snapshot(&tx)?);
    let publication_history = super::publications::history(&tx, None)?;
    let catalog_sources = Some(catalog::snapshot(&tx)?);
    let pending_publications = Some(catalog::pending(&tx)?);
    let chat_turns = Some(chat::snapshot(&tx)?);
    let intake_sources = Some(intake::snapshot(&tx)?);
    let vacancy_analyses = vacancy_analysis::snapshot(&tx)?;
    let channels = telegram_channels::snapshot(&tx)?;
    let telegram_channels = (!channels.is_empty()).then_some(channels);
    tx.commit()?;
    let backup = Backup {
        version: VERSION,
        publication_history,
        skills,
        vacancies,
        cases,
        profile,
        applications,
        application_replies,
        vacancy_inbox,
        interview_preparations,
        interview_screenings,
        rehearsals,
        documents,
        tracker,
        fit,
        experience,
        catalog_sources,
        pending_publications,
        chat_turns,
        intake_sources,
        vacancy_analyses,
        telegram_channels,
    };
    backup.validate()?;
    Ok(serde_json::to_string_pretty(&backup)?)
}

pub(crate) fn inspect(json: &str) -> Result<Summary> {
    Ok(Backup::parse(json)?.summary())
}

pub(crate) fn restore(conn: &mut Connection, json: &str) -> Result<Summary> {
    let backup = Backup::parse(json)?;
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    crate::recommendations::reset(&tx)?;
    super::unified_apply::reset_collection(&tx)?;
    super::telegram_apply::reset_collection(&tx)?;
    super::external_apply::reset_collection(&tx)?;
    experience::clear(&tx)?;
    tx.execute_batch(
        "DELETE FROM document_version;
         DELETE FROM application;
         DELETE FROM profile_skill;
         DELETE FROM vacancy_skill;
         DELETE FROM story_skill;
         DELETE FROM vacancy;
         DELETE FROM story;
         DELETE FROM skill;",
    )?;
    for skill in &backup.skills {
        tx.execute(
            "INSERT INTO skill(id,name,normalized) VALUES (?1,?2,?3)",
            params![skill.id, skill.name, skill.name.to_lowercase()],
        )?;
    }
    for vacancy in &backup.vacancies {
        tx.execute(
            "INSERT INTO vacancy(id,title,company) VALUES (?1,?2,?3)",
            params![vacancy.id, vacancy.title, vacancy.company],
        )?;
        if let Some(time) = vacancy.added_at {
            tx.execute(
                "UPDATE vacancy_age SET added_at=?1 WHERE vacancy_id=?2",
                [time, vacancy.id],
            )?;
        }
        for skill_id in &vacancy.skill_ids {
            tx.execute(
                "INSERT INTO vacancy_skill(vacancy_id,skill_id) VALUES (?1,?2)",
                [vacancy.id, *skill_id],
            )?;
        }
    }
    for case in &backup.cases {
        tx.execute(
            "INSERT INTO story(id,title,action,result) VALUES (?1,?2,?3,?4)",
            params![case.id, case.title, case.action, case.result],
        )?;
        for skill_id in &case.skill_ids {
            tx.execute(
                "INSERT INTO story_skill(story_id,skill_id) VALUES (?1,?2)",
                [case.id, *skill_id],
            )?;
        }
    }
    if let Some(snapshot) = &backup.experience {
        experience::restore(&tx, snapshot)?;
    }
    workspace::write_profile(&tx, &backup.profile)?;
    for application in &backup.applications {
        workspace::write_application(&tx, application)?;
    }
    interview::restore(&tx, &backup.interview_preparations)?;
    screening::restore(&tx, &backup.interview_screenings)?;
    rehearsal::restore(&tx, &backup.rehearsals)?;
    application_replies::restore(&tx, &backup.application_replies)?;
    if let Some(inbox) = &backup.vacancy_inbox {
        vacancy_inbox::restore(&tx, inbox)?;
    }
    workspace::restore_tracker(&tx, &backup.tracker)?;
    documents::restore(&tx, &backup.documents)?;
    fit::restore(&tx, &backup.fit)?;
    if let (Some(sources), Some(pending), Some(turns)) = (
        &backup.catalog_sources,
        &backup.pending_publications,
        &backup.chat_turns,
    ) {
        catalog::restore(&tx, sources, pending)?;
        chat::restore(&tx, turns)?;
    }
    if let Some(entries) = &backup.intake_sources {
        intake::restore(&tx, entries)?;
    }
    super::publications::restore(&tx, &backup.publication_history)?;
    vacancy_analysis::restore(&tx, &backup.vacancy_analyses)?;
    telegram_channels::restore(
        &tx,
        backup
            .telegram_channels
            .as_ref()
            .unwrap_or(&Default::default()),
    )?;
    tx.execute(
        "UPDATE collection_restore_state SET revision=lower(hex(randomblob(16))) WHERE singleton=1",
        [],
    )?;
    tx.commit()?;
    Ok(backup.summary())
}

#[cfg(test)]
mod tests;
