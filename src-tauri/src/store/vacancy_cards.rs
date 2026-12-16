mod paging;
pub(crate) use paging::{
    ApplicationJob, Page, PageRequest, application_jobs, fill_ratings, install_invalidation, page,
};

use super::{Result, fit, read_jobs};
use careerassist::fit::{Language, RemoteScope, WorkLocation, assess};
use rusqlite::Connection;
use serde::Serialize;
use std::collections::{HashMap, HashSet};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Card {
    pub(crate) id: i64,
    pub(crate) applied: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    tracked: Option<bool>,
    title: String,
    company: String,
    skills: Vec<String>,
    location: String,
    work_format: String,
    work_location: WorkLocation,
    #[serde(skip_serializing_if = "Option::is_none")]
    remote_scope: Option<RemoteScope>,
    employment_type: Option<String>,
    salary_min: Option<u32>,
    salary: Option<u32>,
    salary_net: bool,
    salary_basis_unknown: bool,
    currency: String,
    period: String,
    description: String,
    custom_description: String,
    source: String,
    source_kind: SourceKind,
    score: Option<u32>,
    matched_skills: Vec<String>,
    covered_skills: u32,
    required_skills: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    requirements: Option<Requirements>,
}

impl Card {
    pub(super) fn has_description(&self) -> bool {
        !self.description.trim().is_empty()
    }
}

#[derive(Serialize)]
struct Requirements {
    months: Option<u32>,
    languages: Vec<Language>,
    seniority: String,
}

#[derive(Default, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
enum SourceKind {
    #[default]
    Manual,
    Intake,
    Catalog,
}

#[derive(Default)]
struct Preview {
    description: String,
    domain: String,
    kind: SourceKind,
}

const DESCRIPTION_LENGTH: usize = 340;

fn excerpt(description: &str) -> String {
    let mut chars = description.chars();
    let head: String = chars.by_ref().take(DESCRIPTION_LENGTH).collect();
    let mut short = head.split_whitespace().collect::<Vec<_>>().join(" ");
    if chars.next().is_some() {
        short.push('…');
    }
    short
}

fn source_domain(url: Option<String>) -> String {
    url.as_deref()
        .and_then(|url| reqwest::Url::parse(url).ok())
        .and_then(|url| {
            url.host_str()
                .map(|host| host.trim_start_matches("www.").to_owned())
        })
        .unwrap_or_default()
}

fn source_previews(conn: &Connection, id: Option<i64>) -> Result<HashMap<i64, Preview>> {
    let mut stmt = conn.prepare_cached(
        "SELECT id,substr(description,1,?1),url,kind='intake' FROM vacancy_origin WHERE id BETWEEN ?2 AND ?3 AND kind<>'manual'",
    )?;
    let mut rows = stmt.query([
        (DESCRIPTION_LENGTH + 1) as i64,
        id.unwrap_or(i64::MIN),
        id.unwrap_or(i64::MAX),
    ])?;
    let mut previews = HashMap::new();
    while let Some(row) = rows.next()? {
        let description: String = row.get(1)?;
        let url: Option<String> = row.get(2)?;
        let kind = if row.get(3)? {
            SourceKind::Intake
        } else {
            SourceKind::Catalog
        };
        let domain = source_domain(url);
        previews.insert(
            row.get(0)?,
            Preview {
                description: excerpt(&description),
                domain,
                kind,
            },
        );
    }
    Ok(previews)
}

// Older collections can contain several cards for the same posting. Only
// equate generic URLs when the saved company and role also match.
pub(crate) fn applied_ids(conn: &Connection, id: Option<i64>) -> Result<HashSet<i64>> {
    let mut query = conn.prepare(
        "WITH submitted(id) AS (
            SELECT vacancy_id FROM application WHERE status IN ('applied','interview','offer')
            UNION SELECT vacancy_id FROM application_event WHERE status IN ('applied','interview','offer')
            UNION SELECT vacancy_id FROM document_version WHERE sent_at IS NOT NULL
         )
         SELECT id, NULL, NULL, NULL, NULL, NULL FROM submitted
         WHERE id IS NOT NULL AND (?1 IS NULL OR id=?1)
         UNION ALL
         SELECT v.id, v.title, v.company, other.title, other.company, k.value
         FROM submitted JOIN vacancy other ON other.id=submitted.id
         JOIN vacancy_exchange_key k ON k.vacancy_id=other.id AND k.kind='url'
         JOIN vacancy_exchange_key duplicate ON duplicate.kind='url' AND duplicate.value=k.value
            AND duplicate.vacancy_id<>k.vacancy_id
         JOIN vacancy v ON v.id=duplicate.vacancy_id
         WHERE (?1 IS NULL OR v.id=?1)",
    )?;
    let mut rows = query.query([id])?;
    let mut ids = HashSet::new();
    while let Some(row) = rows.next()? {
        let url = row.get_ref(5)?.as_str_or_null()?;
        if url.is_none()
            || crate::catalog_identity::matches(
                (
                    row.get_ref(1)?.as_str()?,
                    row.get_ref(2)?.as_str()?,
                    "",
                    url,
                ),
                (
                    row.get_ref(3)?.as_str()?,
                    row.get_ref(4)?.as_str()?,
                    "",
                    url,
                ),
            )
        {
            ids.insert(row.get(0)?);
        }
    }
    Ok(ids)
}

pub(crate) fn list(conn: &mut Connection, id: Option<i64>) -> Result<Vec<Card>> {
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let cards = cards(&tx, id, None)?;
    tx.commit()?;
    Ok(cards)
}

pub(crate) fn page_cards(tx: &rusqlite::Transaction<'_>, ids: &[i64]) -> Result<Vec<Card>> {
    page_cards_with_status(tx, ids, &applied_ids(tx, None)?)
}

pub(super) fn page_cards_with_status(
    tx: &rusqlite::Transaction<'_>,
    ids: &[i64],
    applied: &HashSet<i64>,
) -> Result<Vec<Card>> {
    let profile = fit::assessment_profile(tx)?;
    let mut result = Vec::with_capacity(ids.len());
    for &id in ids {
        result.extend(cards(tx, Some(id), Some((&profile, applied)))?);
    }
    Ok(result)
}

fn cards(
    conn: &rusqlite::Transaction<'_>,
    id: Option<i64>,
    page_context: Option<(&fit::Conditions, &HashSet<i64>)>,
) -> Result<Vec<Card>> {
    let detail = id.is_some() && page_context.is_none();
    let owned;
    let (profile, applied) = match page_context {
        Some(context) => context,
        None => {
            owned = (fit::assessment_profile(conn)?, applied_ids(conn, id)?);
            (&owned.0, &owned.1)
        }
    };
    let jobs = read_jobs(conn, id)?;
    let mut inputs: HashMap<_, _> = fit::vacancy_inputs(conn, id)?
        .into_iter()
        .map(|input| (input.id, input))
        .collect();
    let mut previews = source_previews(conn, id)?;

    jobs.into_iter()
        .map(|job| {
            let id = job.id.ok_or(rusqlite::Error::QueryReturnedNoRows)?;
            let input = inputs
                .remove(&id)
                .ok_or(rusqlite::Error::QueryReturnedNoRows)?;
            let preview = previews.remove(&id).unwrap_or_default();
            let fit::VacancyInput {
                conditions,
                description: custom_description,
                employment_type,
                matched_skills,
                covered_skills,
                required_skills,
                ..
            } = input;
            let (score, work_location) = paging::rating(
                conn,
                id,
                profile,
                &conditions,
                covered_skills,
                required_skills,
            )?;
            Ok(Card {
                id,
                applied: applied.contains(&id),
                tracked: if detail {
                    Some(conn.query_row(
                        "SELECT EXISTS(SELECT 1 FROM application WHERE vacancy_id=?1)",
                        [id],
                        |row| row.get(0),
                    )?)
                } else {
                    None
                },
                title: job.title,
                company: job.company,
                skills: job.skills,
                location: conditions.location,
                work_format: conditions.work_format,
                work_location,
                remote_scope: conditions.remote_scope,
                employment_type,
                salary_min: conditions.salary_min,
                salary: conditions.salary,
                salary_net: conditions.salary_net,
                salary_basis_unknown: conditions.salary_basis_unknown,
                currency: conditions.currency,
                period: conditions.period,
                description: if custom_description.is_empty() {
                    preview.description
                } else {
                    excerpt(&custom_description)
                },
                custom_description: if page_context.is_none() {
                    custom_description
                } else {
                    String::new()
                },
                source: preview.domain,
                source_kind: preview.kind,
                score,
                matched_skills,
                covered_skills,
                required_skills,
                requirements: detail.then_some(Requirements {
                    months: conditions.months,
                    languages: conditions.languages,
                    seniority: conditions.seniority,
                }),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{self, intake::Draft, workspace};

    #[test]
    fn submitted_badge_covers_duplicate_postings_and_preserves_unrelated_roles() {
        let mut db = store::open(std::path::Path::new(":memory:")).unwrap();
        db.execute_batch(
            "INSERT INTO vacancy(id,title,company) VALUES
          (1,'Rust','Acme'),(2,'Rust engineer','Acme'),(3,'Design','Acme');
          INSERT INTO vacancy_exchange_key VALUES
          ('url','https://hh.ru/vacancy/42',1),('url','https://hh.ru/vacancy/42',2),
          ('url','https://acme.example/hiring',1),('url','https://acme.example/hiring',3);
          INSERT INTO application VALUES(1,'planned','');",
        )
        .unwrap();
        assert!(applied_ids(&db, None).unwrap().is_empty());
        db.execute("UPDATE application SET status='applied'", [])
            .unwrap();
        assert_eq!(applied_ids(&db, None).unwrap(), HashSet::from([1, 2]));
        let duplicate = &list(&mut db, Some(2)).unwrap()[0];
        assert!(duplicate.applied);
        assert_eq!(duplicate.tracked, Some(false));
        assert!(!list(&mut db, Some(3)).unwrap()[0].applied);
    }

    #[test]
    fn detail_tracks_planned_and_closed_applications_without_a_submission() {
        let mut db = store::open(std::path::Path::new(":memory:")).unwrap();
        db.execute_batch(
            "INSERT INTO vacancy(id,title,company) VALUES (1,'Engineer','Example');
             INSERT INTO application VALUES(1,'planned','');",
        )
        .unwrap();
        for status in ["planned", "closed"] {
            db.execute("UPDATE application SET status=?1", [status])
                .unwrap();
            let detail = serde_json::to_value(&list(&mut db, Some(1)).unwrap()[0]).unwrap();
            assert_eq!(detail["tracked"], true);
            assert_eq!(detail["applied"], false);
        }
        assert_eq!(list(&mut db, None).unwrap()[0].tracked, None);
        let tx = db.transaction().unwrap();
        assert_eq!(page_cards(&tx, &[1]).unwrap()[0].tracked, None);
    }

    #[test]
    fn card_uses_the_report_score_and_reopens_with_saved_conditions_and_source() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("careerassist.sqlite3");
        let mut conn = store::open(&path).unwrap();
        assert!(list(&mut conn, None).unwrap().is_empty());
        let id = store::intake::save(
            &mut conn,
            &Draft {
                title: "Инженер данных".into(),
                company: "Пример".into(),
                skills: vec!["Rust".into(), "SQL".into()],
                description: format!("Строить\nвитрины. {}", "Описание ".repeat(60)),
                url: "https://www.example.com/jobs/1".into(),
                application_url: None,
                published_at: None,
                metadata: Some(store::intake::Metadata {
                    location: "Красноярск".into(),
                    work_format: "remote".into(),
                    remote_scope: Some(RemoteScope::Worldwide),
                    employment_type: Some("fullTime".into()),
                    salary_min: Some(150_000),
                    salary: Some(200_000),
                    currency: "RUB".into(),
                    period: "month".into(),
                    ..Default::default()
                }),
            },
        )
        .unwrap()
        .id;
        let unspecified = store::intake::save(
            &mut conn,
            &Draft {
                title: "Аналитик".into(),
                company: String::new(),
                skills: vec![],
                description: String::new(),
                url: "https://jobs.example/analyst".into(),
                application_url: None,
                published_at: None,
                metadata: None,
            },
        )
        .unwrap()
        .id;
        workspace::save_profile(
            &mut conn,
            workspace::Profile {
                skills: vec!["Rust".into()],
                work_format: "remote".into(),
                ..Default::default()
            },
        )
        .unwrap();
        let conditions = fit::Conditions {
            location: "Красноярск".into(),
            work_format: "remote".into(),
            salary_min: Some(150_000),
            salary: Some(200_000),
            currency: "RUB".into(),
            period: "month".into(),
            ..Default::default()
        };
        assert!(
            fit::save(
                &conn,
                Some(id),
                &fit::Conditions {
                    salary: Some(100_000),
                    ..conditions
                }
            )
            .is_err()
        );
        drop(conn);

        let mut conn = store::open(&path).unwrap();
        let cards = list(&mut conn, None).unwrap();
        assert_eq!(
            cards.iter().map(|card| card.id).collect::<Vec<_>>(),
            [unspecified, id]
        );
        assert_eq!(cards[0].score, None);
        assert!(cards[0].matched_skills.is_empty());
        assert_eq!(cards[0].employment_type, None);
        assert_eq!(cards[0].source_kind, SourceKind::Intake);
        assert_eq!(cards[0].source, "jobs.example");
        let card = &cards[1];
        assert_eq!(card.score, Some(60));
        assert_eq!(card.employment_type.as_deref(), Some("fullTime"));
        let report = serde_json::to_value(fit::get(&mut conn, id).unwrap()).unwrap();
        assert_eq!(
            serde_json::to_value(card.score).unwrap(),
            report["assessment"]["overall"]
        );
        assert_eq!((card.covered_skills, card.required_skills), (1, 2));
        assert_eq!(card.matched_skills, ["Rust"]);
        assert_eq!(
            (card.location.as_str(), card.work_format.as_str()),
            ("Красноярск", "remote")
        );
        assert_eq!(
            (card.salary_min, card.salary),
            (Some(150_000), Some(200_000))
        );
        assert_eq!(card.source, "example.com");
        assert!(card.description.starts_with("Строить витрины."));
        assert!(card.description.ends_with('…'));
        let selected = list(&mut conn, Some(id)).unwrap();
        assert_eq!(selected.len(), 1);
        assert_eq!(selected[0].id, id);
        assert_eq!(selected[0].source, card.source);
        assert!(list(&mut conn, Some(i64::MAX)).unwrap().is_empty());

        workspace::save_profile(
            &mut conn,
            workspace::Profile {
                skills: vec!["rust".into(), "sql".into()],
                work_format: "remote".into(),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(list(&mut conn, None).unwrap()[1].score, Some(100));

        store::catalog::link_snapshot(
            &mut conn,
            "https://catalog.example.org",
            unspecified,
            12,
            "Описание из каталога",
            None,
        )
        .unwrap();
        let cards = list(&mut conn, None).unwrap();
        assert_eq!(cards[0].source_kind, SourceKind::Catalog);
        assert_eq!(cards[0].source, "catalog.example.org");
        assert_eq!(cards[0].description, "Описание из каталога");
    }

    #[test]
    fn matched_skill_names_follow_coverage_and_use_the_vacancy_spelling() {
        let mut conn = store::open(std::path::Path::new(":memory:")).unwrap();
        let id = store::save_job(
            &mut conn,
            store::Job {
                id: None,
                title: "Infrastructure engineer".into(),
                company: String::new(),
                skills: ["Rust", "SQL", "PostgreSQL", "Docker", "Git", "Python"]
                    .map(str::to_owned)
                    .to_vec(),
            },
        )
        .unwrap();
        let unknown = serde_json::to_value(&list(&mut conn, None).unwrap()[0]).unwrap();
        assert_eq!(unknown["matchedSkills"], serde_json::json!([]));
        assert_eq!(unknown["coveredSkills"], 0);

        workspace::save_profile(
            &mut conn,
            workspace::Profile {
                skills: vec!["rust".into(), "postgresql".into()],
                ..Default::default()
            },
        )
        .unwrap();
        store::save_story(
            &mut conn,
            store::Story {
                id: None,
                title: "Schema migration".into(),
                action: "Wrote a migration".into(),
                result: "Deployed a new schema".into(),
                skills: vec!["sql".into()],
            },
        )
        .unwrap();
        for entry in [
            serde_json::json!({"kind":"workplace", "title":"Platform team", "company":"Example", "skills":["docker"]}),
            serde_json::json!({"kind":"project", "title":"Archive service", "skills":["postgresql", "git"]}),
            serde_json::json!({"kind":"achievement", "title":"Practice exercises", "skills":["python"]}),
        ] {
            store::experience::save(&mut conn, serde_json::from_value(entry).unwrap()).unwrap();
        }

        let card = serde_json::to_value(&list(&mut conn, Some(id)).unwrap()[0]).unwrap();
        assert_eq!(
            card["matchedSkills"],
            serde_json::json!(["Docker", "Git", "PostgreSQL", "Rust", "SQL"])
        );
        assert_eq!(card["coveredSkills"], 5);
        assert_eq!(card["requiredSkills"], 6);
        let report = serde_json::to_value(fit::get(&mut conn, id).unwrap()).unwrap();
        assert_eq!(report["coveredSkills"], card["coveredSkills"]);
        assert_eq!(report["assessment"]["overall"], card["score"]);
    }

    #[test]
    fn migration_edits_and_backups_keep_employment_separate_from_work_format() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("careerassist.sqlite3");
        let mut conn = store::open(&path).unwrap();
        let job = store::Job {
            id: None,
            title: "Инженер".into(),
            company: String::new(),
            skills: vec!["Rust".into()],
        };
        let id = store::save_job_with_details(
            &mut conn,
            job,
            Some(&fit::VacancyDetails {
                description: "Сохранённое описание".into(),
                work_format: "hybrid".into(),
                ..Default::default()
            }),
        )
        .unwrap();
        store::save_story(
            &mut conn,
            store::Story {
                id: None,
                title: "Демонстрационный кейс".into(),
                action: "Разработал инструмент".into(),
                result: "Упростил сборку".into(),
                skills: vec!["Rust".into()],
            },
        )
        .unwrap();
        fit::save(
            &conn,
            Some(id),
            &fit::Conditions {
                months: Some(36),
                work_format: "hybrid".into(),
                ..Default::default()
            },
        )
        .unwrap();
        let mut legacy: serde_json::Value =
            serde_json::from_str(&store::backup::export(&mut conn).unwrap()).unwrap();
        legacy["version"] = serde_json::json!(6);
        store::drop_v11_tables(&conn);
        conn.execute_batch(
            "DROP INDEX intake_reviewed_url;
             DROP TABLE vacancy_intake_key;
             DROP TABLE telegram_channel_post;
             DROP TABLE telegram_channel;
             DROP TABLE vacancy_analysis;
             ALTER TABLE fit_vacancy DROP COLUMN employment_type;
             ALTER TABLE vacancy_intake DROP COLUMN analysis;
             ALTER TABLE vacancy_intake DROP COLUMN reviewed_description;
             ALTER TABLE vacancy_intake DROP COLUMN reviewed_url;
             PRAGMA user_version = 7",
        )
        .unwrap();
        drop(conn);

        let mut conn = store::open(&path).unwrap();
        let migrated = list(&mut conn, Some(id)).unwrap().remove(0);
        assert_eq!(migrated.custom_description, "Сохранённое описание");
        assert_eq!(migrated.employment_type, None);
        assert_eq!(migrated.work_format, "hybrid");
        assert_eq!(migrated.covered_skills, 1);
        assert_eq!(migrated.requirements.unwrap().months, Some(36));
        let report = serde_json::to_value(fit::get(&mut conn, id).unwrap()).unwrap();
        assert_eq!(report["vacancy"]["months"], 36);
        store::backup::restore(&mut conn, &legacy.to_string()).unwrap();
        assert_eq!(list(&mut conn, None).unwrap()[0].employment_type, None);
        let job = store::Job {
            id: Some(id),
            title: "Инженер платформы".into(),
            company: "Пример".into(),
            skills: vec!["Rust".into()],
        };
        let detail = fit::VacancyDetails {
            description: "Разрабатывать инструменты".into(),
            location: "Томск".into(),
            work_format: "office".into(),
            employment_type: Some("partTime".into()),
            salary_min: Some(120_000),
            salary: Some(160_000),
            salary_net: true,
            ..Default::default()
        };
        store::save_job_with_details(&mut conn, job, Some(&detail)).unwrap();
        let card = list(&mut conn, None).unwrap().remove(0);
        assert_eq!(card.description, detail.description);
        assert_eq!(card.employment_type.as_deref(), Some("partTime"));
        assert_eq!(card.work_format, "office");
        assert_eq!(card.source_kind, SourceKind::Manual);
        assert!(card.salary_net);
        let report = serde_json::to_value(fit::get(&mut conn, id).unwrap()).unwrap();
        assert_eq!(report["vacancy"]["months"], 36);
        assert_eq!(report["description"], detail.description);
        let previous = store::backup::export(&mut conn).unwrap();
        let broken = store::Job {
            id: Some(id),
            title: "Should be rolled back".into(),
            company: String::new(),
            skills: vec!["SQL".into()],
        };
        let invalid = fit::VacancyDetails {
            employment_type: Some("unknown".into()),
            ..detail.clone()
        };
        assert!(store::save_job_with_details(&mut conn, broken, Some(&invalid)).is_err());
        assert_eq!(store::backup::export(&mut conn).unwrap(), previous);
        store::backup::restore(&mut conn, &previous).unwrap();
        assert_eq!(store::backup::export(&mut conn).unwrap(), previous);
        let job = read_jobs(&conn.transaction().unwrap(), None)
            .unwrap()
            .remove(0);
        let clear = fit::VacancyDetails {
            employment_type: None,
            ..detail
        };
        store::save_job_with_details(&mut conn, job, Some(&clear)).unwrap();
        drop(conn);
        let mut conn = store::open(&path).unwrap();
        let reopened = list(&mut conn, None).unwrap().remove(0);
        assert_eq!(reopened.employment_type, None);
        assert_eq!(reopened.work_format, "office");
    }
}
