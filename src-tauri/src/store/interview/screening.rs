use super::{NO_VACANCY, ensure_application, valid_text};
use crate::store::Result;
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

const TRANSCRIPT_LIMIT: usize = 100_000;
const INVALID_TRANSCRIPT: &str = "Введите текст HR-скрининга длиной до 100 000 символов. / Enter up to 100,000 characters of HR screening text.";
pub(crate) const INVALID_ANALYSIS: &str = "ИИ вернул некорректные данные для анализа HR-скрининга. / AI returned invalid HR screening analysis.";
const STALE: &str = "Запись HR-скрининга уже изменилась. Откройте её заново. / The HR screening record has changed. Reopen it.";
const STALE_SOURCE: &str = "Вакансия или локальная коллекция изменилась. Откройте вакансию заново. / The vacancy or local collection has changed. Reopen the vacancy.";

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Analysis {
    summary: String,
    questions: Vec<String>,
    agreements: Vec<String>,
    improvements: Vec<String>,
    next_steps: Vec<String>,
}

impl Analysis {
    pub(crate) fn validate(&self) -> std::result::Result<(), &'static str> {
        let lists = [
            &self.questions,
            &self.agreements,
            &self.improvements,
            &self.next_steps,
        ];
        if !valid_text(&self.summary, 1000)
            || lists
                .iter()
                .any(|items| items.len() > 8 || items.iter().any(|item| !valid_text(item, 450)))
        {
            return Err(INVALID_ANALYSIS);
        }
        Ok(())
    }
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub(crate) struct Screening {
    pub(crate) revision: String,
    transcript: String,
    analysis: Option<Analysis>,
}

#[derive(PartialEq, Eq)]
pub(crate) struct AnalysisSource {
    pub(crate) title: String,
    pub(crate) company: String,
    restore_revision: String,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(in crate::store) struct Snapshot {
    vacancy_id: i64,
    transcript: String,
    analysis: Option<Analysis>,
}

pub(crate) fn transcript(text: &str) -> std::result::Result<&str, &'static str> {
    let text = text.trim();
    if !valid_text(text, TRANSCRIPT_LIMIT) {
        return Err(INVALID_TRANSCRIPT);
    }
    Ok(text)
}

fn read_analysis(json: Option<String>) -> Result<Option<Analysis>> {
    Ok(json.as_deref().map(serde_json::from_str).transpose()?)
}

pub(crate) fn get(conn: &Connection, vacancy_id: i64) -> Result<Option<Screening>> {
    let stored = conn
        .query_row(
            "SELECT i.revision,i.transcript,i.analysis FROM vacancy v LEFT JOIN interview_screening i
             ON i.vacancy_id=v.id WHERE v.id=?1",
            [vacancy_id],
            |row| {
                row.get::<_, Option<String>>(0)?
                    .map(|revision| Ok((revision, row.get(1)?, row.get(2)?)))
                    .transpose()
            },
        )
        .optional()?
        .ok_or(NO_VACANCY)?;
    stored
        .map(|(revision, transcript, analysis)| {
            Ok(Screening {
                revision,
                transcript,
                analysis: read_analysis(analysis)?,
            })
        })
        .transpose()
}

fn checked_current(
    conn: &Connection,
    vacancy_id: i64,
    revision: Option<&str>,
) -> Result<Option<Screening>> {
    let current = get(conn, vacancy_id)?;
    if current.as_ref().map(|saved| saved.revision.as_str()) != revision {
        return Err(STALE.into());
    }
    Ok(current)
}

fn analysis_source(conn: &Connection, vacancy_id: i64) -> Result<AnalysisSource> {
    conn.query_row(
        "SELECT v.title, v.company, s.revision FROM vacancy v
         CROSS JOIN collection_restore_state s WHERE v.id=?1 AND s.singleton=1",
        [vacancy_id],
        |row| {
            Ok(AnalysisSource {
                title: row.get(0)?,
                company: row.get(1)?,
                restore_revision: row.get(2)?,
            })
        },
    )
    .optional()?
    .ok_or_else(|| NO_VACANCY.into())
}

pub(crate) fn begin_analysis(
    conn: &mut Connection,
    vacancy_id: i64,
    expected_revision: Option<&str>,
) -> Result<AnalysisSource> {
    let tx = conn.transaction()?;
    checked_current(&tx, vacancy_id, expected_revision)?;
    let source = analysis_source(&tx, vacancy_id)?;
    tx.commit()?;
    Ok(source)
}

fn write(
    tx: &Transaction,
    vacancy_id: i64,
    transcript: &str,
    analysis: Option<&Analysis>,
) -> Result<String> {
    let analysis = analysis.map(serde_json::to_string).transpose()?;
    Ok(tx.query_row(
        "INSERT INTO interview_screening(vacancy_id,transcript,analysis) VALUES (?1,?2,?3)
         ON CONFLICT(vacancy_id) DO UPDATE SET revision=excluded.revision,
            transcript=excluded.transcript,analysis=excluded.analysis
         RETURNING revision",
        params![vacancy_id, transcript, analysis],
        |row| row.get(0),
    )?)
}

pub(crate) fn save(
    conn: &mut Connection,
    vacancy_id: i64,
    expected_revision: Option<&str>,
    text: &str,
) -> Result<Screening> {
    save_record(conn, vacancy_id, expected_revision, text, None)
}

pub(crate) fn finish_analysis(
    conn: &mut Connection,
    vacancy_id: i64,
    expected_revision: Option<&str>,
    text: &str,
    source: &AnalysisSource,
    analysis: Analysis,
) -> Result<Screening> {
    save_record(
        conn,
        vacancy_id,
        expected_revision,
        text,
        Some((source, analysis)),
    )
}

fn save_record(
    conn: &mut Connection,
    vacancy_id: i64,
    expected_revision: Option<&str>,
    text: &str,
    analyzed: Option<(&AnalysisSource, Analysis)>,
) -> Result<Screening> {
    let transcript = transcript(text)?;
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let current = checked_current(&tx, vacancy_id, expected_revision)?;
    let analysis = if let Some((source, analysis)) = analyzed {
        if analysis_source(&tx, vacancy_id)? != *source {
            return Err(STALE_SOURCE.into());
        }
        analysis.validate()?;
        Some(analysis)
    } else {
        None
    };
    if analysis.is_none()
        && let Some(current) = current
        && current.transcript == transcript
    {
        return Ok(current);
    }
    ensure_application(&tx, vacancy_id)?;
    let revision = write(&tx, vacancy_id, transcript, analysis.as_ref())?;
    tx.commit()?;
    Ok(Screening {
        revision,
        transcript: transcript.to_owned(),
        analysis,
    })
}

pub(in crate::store) fn snapshot(tx: &Transaction) -> Result<Vec<Snapshot>> {
    let mut stmt = tx.prepare(
        "SELECT vacancy_id,transcript,analysis FROM interview_screening ORDER BY vacancy_id",
    )?;
    let mut rows = stmt.query([])?;
    let mut items = Vec::new();
    while let Some(row) = rows.next()? {
        items.push(Snapshot {
            vacancy_id: row.get(0)?,
            transcript: row.get(1)?,
            analysis: read_analysis(row.get(2)?)?,
        });
    }
    Ok(items)
}

pub(in crate::store) fn validate_snapshot(
    entries: &[Snapshot],
    tracked: &HashSet<i64>,
) -> Result<()> {
    let mut seen = HashSet::new();
    for entry in entries {
        if !tracked.contains(&entry.vacancy_id) || !seen.insert(entry.vacancy_id) {
            return Err("Запись HR-скрининга связана с неизвестным откликом или продублирована. / HR screening has an unknown or duplicate application.".into());
        }
        if transcript(&entry.transcript)? != entry.transcript {
            return Err(INVALID_TRANSCRIPT.into());
        }
        if let Some(analysis) = &entry.analysis {
            analysis.validate()?;
        }
    }
    Ok(())
}

pub(in crate::store) fn restore(tx: &Transaction, entries: &[Snapshot]) -> Result<()> {
    for entry in entries {
        write(
            tx,
            entry.vacancy_id,
            &entry.transcript,
            entry.analysis.as_ref(),
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{self, workspace};
    use std::path::Path;

    fn database() -> Connection {
        let db = store::open(Path::new(":memory:")).unwrap();
        db.execute_batch("INSERT INTO vacancy(id,title,company) VALUES (1,'Engineer','Workshop')")
            .unwrap();
        db
    }

    #[test]
    fn saves_the_analysis_with_its_text_and_rejects_a_stale_model_result() {
        let mut db = database();
        db.execute_batch(
            "INSERT INTO application(vacancy_id,status,next_action) VALUES (1,'interview','Send details')",
        )
        .unwrap();
        let text = "HR: Could you send a portfolio?\nCandidate: On Thursday.";
        let result = Analysis {
            summary: "HR asked for a portfolio.".into(),
            questions: vec!["Can you send a portfolio? On Thursday.".into()],
            agreements: Vec::new(),
            improvements: Vec::new(),
            next_steps: vec!["Send the portfolio on Thursday.".into()],
        };
        let source = begin_analysis(&mut db, 1, None).unwrap();
        let analyzed = finish_analysis(&mut db, 1, None, text, &source, result).unwrap();
        let same = save(&mut db, 1, Some(&analyzed.revision), &format!("  {text}\n")).unwrap();
        assert_eq!(same, analyzed);
        let source = begin_analysis(&mut db, 1, Some(&analyzed.revision)).unwrap();
        let edited = save(&mut db, 1, Some(&analyzed.revision), "Actual date: Friday.").unwrap();
        assert!(edited.analysis.is_none());
        assert_ne!(edited.revision, analyzed.revision);
        assert!(
            finish_analysis(
                &mut db,
                1,
                Some(&analyzed.revision),
                text,
                &source,
                analyzed.analysis.unwrap(),
            )
            .is_err()
        );
        assert_eq!(get(&db, 1).unwrap(), Some(edited));
        let application = workspace::list_applications(&db).unwrap().remove(0);
        assert_eq!(application.status, workspace::Status::Interview);
        assert_eq!(application.next_action, "Send details");
    }

    #[test]
    fn empty_invalid_and_failed_writes_leave_no_application_or_record() {
        let mut db = database();
        assert!(save(&mut db, 1, None, " \n\t").is_err());
        let too_long = "я".repeat(TRANSCRIPT_LIMIT + 1);
        assert!(save(&mut db, 1, None, &too_long).is_err());
        db.execute_batch(
            "CREATE TEMP TRIGGER fail_screening_save BEFORE INSERT ON interview_screening
             BEGIN SELECT RAISE(ABORT, 'Screening write failed'); END;",
        )
        .unwrap();
        assert!(save(&mut db, 1, None, "The call took 30 minutes.").is_err());
        assert!(workspace::list_applications(&db).unwrap().is_empty());
        assert_eq!(get(&db, 1).unwrap(), None);

        db.execute_batch("DROP TRIGGER fail_screening_save")
            .unwrap();
        let text = "я".repeat(TRANSCRIPT_LIMIT);
        let saved = save(&mut db, 1, None, &text).unwrap();
        assert_eq!(saved.transcript, text);
        assert_eq!(
            workspace::list_applications(&db).unwrap()[0].status,
            workspace::Status::Planned
        );
    }
}
