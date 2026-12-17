use super::{
    Result,
    fit::{self, Requirements, VacancyDetails},
    intake::normalized_analysis,
    read_jobs, write_job,
};
use careerassist::fit::{Language, RemoteScope};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

const MISSING_VACANCY: &str = "Вакансия не найдена. / Vacancy not found.";
const EMPTY_ANALYSIS: &str = "Введите текст анализа. / Enter the analysis text.";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Suggestions {
    telegram_description: Option<String>,
    title: Option<String>,
    company: Option<String>,
    skills: Option<Vec<String>>,
    location: Option<String>,
    work_format: Option<String>,
    remote_scope: Option<RemoteScope>,
    employment_type: Option<String>,
    pay: Option<Pay>,
    months: Option<u32>,
    seniority: Option<String>,
    languages: Option<Vec<Language>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Pay {
    salary_min: Option<u32>,
    salary: Option<u32>,
    currency: Option<String>,
    period: Option<String>,
    salary_net: Option<bool>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Entry {
    vacancy_id: i64,
    analysis: String,
}

pub(crate) fn get(conn: &Connection, id: i64) -> Result<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT COALESCE(a.analysis, i.analysis) FROM vacancy v
             LEFT JOIN vacancy_analysis a ON a.vacancy_id=v.id
             LEFT JOIN vacancy_intake i ON i.vacancy_id=v.id WHERE v.id=?1",
            [id],
            |row| row.get(0),
        )
        .optional()?
        .ok_or(MISSING_VACANCY)?)
}

pub(crate) fn save(
    conn: &mut Connection,
    id: i64,
    analysis: &str,
    suggestions: Option<Suggestions>,
) -> Result<()> {
    let analysis = normalized_analysis(Some(analysis))?.ok_or(EMPTY_ANALYSIS)?;
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    get(&tx, id)?;
    if let Some(suggestions) = suggestions {
        apply(&tx, id, suggestions)?;
    }
    write(&tx, id, analysis)?;
    tx.commit()?;
    Ok(())
}

fn apply(tx: &Transaction<'_>, id: i64, suggestions: Suggestions) -> Result<()> {
    let Suggestions {
        telegram_description,
        title,
        company,
        skills,
        location,
        work_format,
        remote_scope,
        employment_type,
        pay,
        months,
        seniority,
        languages,
    } = suggestions;
    if let Some(description) = telegram_description
        && !super::intake::append_telegram_details(tx, id, &description)?
        && super::intake::source(tx, id)?.is_none_or(|s| s.description != description)
    {
        return Err("Описание уже изменилось. Откройте вакансию заново. / Description changed. Reopen the vacancy.".into());
    }
    if title.is_some() || company.is_some() || skills.is_some() {
        let mut job = read_jobs(tx, Some(id))?.pop().ok_or(MISSING_VACANCY)?;
        let unknown_skills = job.skills.is_empty();
        job.title = title.unwrap_or(job.title);
        job.company = company.unwrap_or(job.company);
        job.skills = skills.unwrap_or(job.skills);
        write_job(tx, &job, unknown_skills)?;
    }
    if location.is_some()
        || work_format.is_some()
        || remote_scope.is_some()
        || employment_type.is_some()
        || pay.is_some()
        || months.is_some()
        || seniority.is_some()
        || languages.is_some()
    {
        let current = fit::vacancy_inputs(tx, Some(id))?
            .pop()
            .ok_or(MISSING_VACANCY)?;
        let conditions = current.conditions;
        let mut details = VacancyDetails {
            description: current.description,
            location: location.unwrap_or(conditions.location),
            work_format: work_format.unwrap_or(conditions.work_format),
            remote_scope: remote_scope.or(conditions.remote_scope),
            employment_type: employment_type.or(current.employment_type),
            salary_min: conditions.salary_min,
            salary: conditions.salary,
            currency: conditions.currency,
            period: conditions.period,
            salary_net: conditions.salary_net,
            salary_basis_unknown: conditions.salary_basis_unknown,
        };
        if let Some(pay) = pay {
            details.salary_min = pay.salary_min;
            details.salary = pay.salary;
            details.currency = pay.currency.unwrap_or_default();
            details.period = pay.period.unwrap_or_default();
            details.salary_net = pay.salary_net.unwrap_or_default();
            details.salary_basis_unknown = pay.salary_net.is_none();
        }
        let requirements = Requirements {
            months: months.or(conditions.months),
            seniority: seniority.unwrap_or(conditions.seniority),
            languages: languages.unwrap_or(conditions.languages),
        };
        fit::save_vacancy_details(tx, id, &details, Some(&requirements))?;
    }
    Ok(())
}

fn write(conn: &Connection, vacancy_id: i64, analysis: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO vacancy_analysis(vacancy_id,analysis) VALUES (?1,?2)
         ON CONFLICT(vacancy_id) DO UPDATE SET analysis=excluded.analysis",
        params![vacancy_id, analysis],
    )?;
    Ok(())
}

pub(super) fn snapshot(tx: &Transaction<'_>) -> Result<Vec<Entry>> {
    Ok(tx
        .prepare("SELECT vacancy_id, analysis FROM vacancy_analysis ORDER BY vacancy_id")?
        .query_map([], |row| {
            Ok(Entry {
                vacancy_id: row.get(0)?,
                analysis: row.get(1)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

pub(super) fn validate(entries: &[Entry], vacancies: &HashSet<i64>) -> Result<()> {
    let mut seen = HashSet::new();
    for entry in entries {
        if !vacancies.contains(&entry.vacancy_id)
            || !seen.insert(entry.vacancy_id)
            || normalized_analysis(Some(&entry.analysis))? != Some(entry.analysis.as_str())
        {
            return Err(
                "Некорректный анализ вакансии в резервной копии. / Invalid vacancy analysis in backup."
                    .into(),
            );
        }
    }
    Ok(())
}

pub(super) fn restore(tx: &Transaction<'_>, entries: &[Entry]) -> Result<()> {
    for entry in entries {
        write(tx, entry.vacancy_id, &entry.analysis)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{
        Job, backup, intake, open, save_job_with_details, vacancy_cards, workspace,
    };
    use serde_json::json;

    #[test]
    fn rerun_keeps_identity_and_previous_fields_unless_selected() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.sqlite3");
        let mut conn = open(&path).unwrap();
        let draft = intake::Draft {
            title: "Backend engineer".into(),
            company: "Example".into(),
            skills: vec!["SQL".into()],
            description: "Build SQL services".into(),
            url: "https://example.test/job/1".into(),
            application_url: None,
            published_at: None,
            metadata: Some(VacancyDetails {
                description: "Reviewed text".into(),
                location: "Tomsk".into(),
                ..Default::default()
            }),
        };
        let id = intake::save_review(
            &mut conn,
            &draft,
            intake::Review {
                analysis: Some("Original analysis"),
                ..Default::default()
            },
        )
        .unwrap()
        .id;
        assert_eq!(
            get(&conn, id).unwrap().as_deref(),
            Some("Original analysis")
        );
        save(&mut conn, id, "New analysis", None).unwrap();
        let job = crate::store::library(&mut conn)
            .unwrap()
            .vacancies
            .pop()
            .unwrap();
        assert_eq!(job.title, draft.title);
        assert_eq!(job.skills, draft.skills);
        let suggestions = serde_json::from_value(json!({
            "workFormat":"remote", "pay":{"salary":200000,"currency":"RUB","period":"month"},
            "months":24
        }))
        .unwrap();
        save(&mut conn, id, "Reviewed analysis", Some(suggestions)).unwrap();
        drop(conn);
        let mut conn = open(&path).unwrap();
        assert_eq!(
            get(&conn, id).unwrap().as_deref(),
            Some("Reviewed analysis")
        );
        let fit = serde_json::to_value(fit::get(&mut conn, id).unwrap()).unwrap();
        assert_eq!(fit["description"], "Reviewed text");
        assert_eq!(fit["vacancy"]["location"], "Tomsk");
        assert_eq!(fit["vacancy"]["months"], 24);
        assert_eq!(fit["vacancy"]["salaryBasisUnknown"], true);
        let original = intake::source(&conn, id).unwrap().unwrap();
        assert_eq!(original.url, draft.url);
        assert_eq!(original.description, draft.description);
        assert!(intake::save(&mut conn, &draft).unwrap().existing);
    }

    #[test]
    fn reviewed_remote_scope_is_used_by_reports_and_cards_after_reopen_and_restore() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.sqlite3");
        let mut conn = open(&path).unwrap();
        let id = save_job_with_details(
            &mut conn,
            Job {
                id: None,
                title: "Developer".into(),
                company: "Example".into(),
                skills: vec!["Rust".into()],
            },
            Some(&VacancyDetails {
                work_format: "remote".into(),
                ..Default::default()
            }),
        )
        .unwrap();
        let mut profile = workspace::Profile {
            location: "Tomsk".into(),
            work_format: "remote".into(),
            ..Default::default()
        };
        profile.details = Some(serde_json::from_value(json!({"country":"RU"})).unwrap());
        workspace::save_profile(&mut conn, profile.clone()).unwrap();
        let status = |conn: &mut Connection| {
            let report = serde_json::to_value(fit::get(conn, id).unwrap()).unwrap();
            let cards = serde_json::to_value(vacancy_cards::list(conn, None).unwrap()).unwrap();
            assert_eq!(
                report["assessment"]["workLocation"],
                cards[0]["workLocation"]
            );
            assert_eq!(report["assessment"]["overall"], cards[0]["score"]);
            report["assessment"]["workLocation"].clone()
        };
        assert_eq!(status(&mut conn), "unknown");

        let selected = serde_json::from_value(json!({
            "remoteScope":{"kind":"restricted","countries":["DE"]}
        }))
        .unwrap();
        save(
            &mut conn,
            id,
            "Remote anywhere within Germany",
            Some(selected),
        )
        .unwrap();
        save(&mut conn, id, "Edited analysis text", None).unwrap();
        drop(conn);
        let mut conn = open(&path).unwrap();
        assert_eq!(status(&mut conn), "relocationRequired");
        profile.details.as_mut().unwrap().country = "DE".into();
        workspace::save_profile(&mut conn, profile).unwrap();
        assert_eq!(status(&mut conn), "currentLocation");

        let exported = backup::export(&mut conn).unwrap();
        let mut restored = open(std::path::Path::new(":memory:")).unwrap();
        backup::restore(&mut restored, &exported).unwrap();
        assert_eq!(status(&mut restored), "currentLocation");
    }

    #[test]
    fn completing_a_linkedin_stub_fills_missing_geography_without_overwriting_existing_terms() {
        let mut conn = open(std::path::Path::new(":memory:")).unwrap();
        let mut draft = intake::Draft {
            title: "Developer".into(),
            company: "Example".into(),
            skills: vec!["Rust".into()],
            description: String::new(),
            url: "https://www.linkedin.com/jobs/view/12345".into(),
            application_url: None,
            published_at: None,
            metadata: Some(VacancyDetails {
                location: "Berlin".into(),
                salary: Some(60_000),
                ..Default::default()
            }),
        };
        let id = intake::save(&mut conn, &draft).unwrap().id;
        draft.description = "You can work from anywhere in the world.".into();
        draft.metadata = Some(VacancyDetails {
            location: "Hamburg".into(),
            work_format: "remote".into(),
            remote_scope: Some(RemoteScope::Worldwide),
            ..Default::default()
        });
        let saved = intake::save_review(
            &mut conn,
            &draft,
            intake::Review {
                analysis: Some("Worldwide remote"),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(saved.id, id);
        assert!(saved.description_updated);
        let report = serde_json::to_value(fit::get(&mut conn, id).unwrap()).unwrap();
        assert_eq!(report["vacancy"]["location"], "Berlin");
        assert_eq!(report["vacancy"]["salary"], 60_000);
        assert_eq!(report["assessment"]["workLocation"], "currentLocation");
    }

    #[test]
    fn invalid_suggestions_do_not_replace_a_saved_analysis_or_job() {
        let mut conn = open(std::path::Path::new(":memory:")).unwrap();
        let id = save_job_with_details(
            &mut conn,
            Job {
                id: None,
                title: "Developer".into(),
                company: String::new(),
                skills: vec!["Rust".into()],
            },
            None,
        )
        .unwrap();
        assert_eq!(get(&conn, id).unwrap(), None);
        save(&mut conn, id, "First analysis", None).unwrap();
        let invalid =
            serde_json::from_value(json!({"title":"Changed title", "pay":{"currency":"invalid"}}))
                .unwrap();
        assert!(save(&mut conn, id, "Rejected analysis", Some(invalid)).is_err());
        assert_eq!(get(&conn, id).unwrap().as_deref(), Some("First analysis"));
        assert_eq!(
            crate::store::library(&mut conn).unwrap().vacancies[0].title,
            "Developer"
        );
        assert!(save(&mut conn, id, " ", None).is_err());
        let tx = conn.transaction().unwrap();
        let entries = snapshot(&tx).unwrap();
        assert!(validate(&entries, &HashSet::new()).is_err());
        validate(&entries, &HashSet::from([id])).unwrap();
        tx.execute("DELETE FROM vacancy_analysis", []).unwrap();
        restore(&tx, &entries).unwrap();
        assert_eq!(get(&tx, id).unwrap().as_deref(), Some("First analysis"));
    }
}
