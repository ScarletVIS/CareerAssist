pub(crate) mod ai_usage;
pub(crate) mod application_replies;
pub(crate) mod apply_claim;
mod apply_filters;
mod apply_provider;
pub(crate) mod backup;
pub(crate) mod browser_sync;
pub(crate) mod catalog;
pub(crate) mod chat;
pub(crate) mod cv_import;
pub(crate) mod documents;
pub(crate) mod experience;
pub(crate) mod experience_chat;
pub(crate) mod experience_context;
mod experience_names;
pub(crate) mod external_apply;
pub(crate) mod fit;
pub(crate) mod import;
pub(crate) mod intake;
pub(crate) mod interview;
pub(crate) mod interview_audio;
pub(crate) mod letter_cases;
pub(crate) mod linkedin_searches;
pub(crate) mod profile_context;
pub(crate) mod publications;
pub(crate) mod rehearsal;
mod report;
pub(crate) mod scheduled_sources;
pub(crate) mod skills;
pub(crate) mod telegram_apply;
pub(crate) mod telegram_channels;
#[cfg(test)]
mod tests;
pub(crate) mod unified_apply;
pub(crate) mod vacancy_analysis;
pub(crate) mod vacancy_cards;
pub(crate) mod vacancy_inbox;
pub(crate) mod vacancy_searches;
pub(crate) mod workspace;

#[cfg(test)]
pub(super) use report::report;
pub(super) use report::report_localized;
use rusqlite::{Connection, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use skills::Owner;
use std::{path::Path, time::Duration};

// The desktop IPC transports IDs as JavaScript numbers.
const MAX_SAFE_ID: i64 = (1_i64 << 53) - 1;
const SCHEMA_VERSION: i64 = 48;
const SCHEDULE_POST_TABLES: [&str; 3] = [
    "linkedin_search_post",
    "vacancy_search_post",
    "telegram_channel_post",
];

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

pub fn open(path: &Path) -> Result<Connection> {
    let mut conn = Connection::open(path)?;
    conn.busy_timeout(Duration::from_secs(5))?;
    conn.execute_batch("PRAGMA foreign_keys = ON")?;
    initialize(&mut conn)?;
    vacancy_cards::dropdown::install(&conn)?;
    crate::companies::install(&conn)?;
    Ok(conn)
}

fn initialize(conn: &mut Connection) -> Result<()> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let version: i64 = tx.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if !(0..=SCHEMA_VERSION).contains(&version) {
        return Err(
            format!("Версия базы {version} требует более новой версии CareerAssist.").into(),
        );
    }
    migrate_through_v40(&tx, version)?;
    if version < 41 {
        tx.execute_batch(include_str!("schema-v41.sql"))?;
        // Earlier upgrades already rebuilt these keys in the v35 step above.
        if version >= 35 {
            let mut posts = tx.prepare(
                "SELECT vacancy_id FROM vacancy_intake
                 WHERE (url LIKE 'http%://t.me/%' OR reviewed_url LIKE 'http%://t.me/%')
                   AND (description LIKE '%himalayas.app/%' OR reviewed_description LIKE '%himalayas.app/%')",
            )?;
            for id in posts.query_map([], |row| row.get(0))? {
                catalog::reindex(&tx, id?)?;
            }
            telegram_channels::backfill_links(&tx, Some("%himalayas.app/%"))?;
        }
    }
    if version < 42 {
        tx.execute_batch(include_str!("schema-v42.sql"))?;
    }
    if version < 43 {
        tx.execute_batch(include_str!("schema-v43.sql"))?;
    }
    if version < 44 {
        tx.execute_batch(include_str!("schema-v44.sql"))?;
    }
    if version < 45 {
        tx.execute_batch(include_str!("schema-v45.sql"))?;
    }
    if version < 46 {
        tx.execute_batch(include_str!("schema-v46.sql"))?;
    }
    if version < 47 {
        tx.execute_batch(include_str!("schema-v47.sql"))?;
        apply_claim::backfill(&tx)?;
    }
    if version < 48 {
        tx.execute_batch(include_str!("schema-v48.sql"))?;
    }
    tx.commit()?;
    Ok(())
}

fn migrate_through_v40(tx: &rusqlite::Transaction<'_>, version: i64) -> Result<()> {
    migrate_through_v20(tx, version)?;
    if version < 21 {
        tx.execute_batch(include_str!("schema-v21.sql"))?;
    }
    if version < 22 {
        tx.execute_batch(include_str!("schema-v22.sql"))?;
    }
    if version < 23 {
        tx.execute_batch(include_str!("schema-v23.sql"))?;
    }
    if version < 24 {
        tx.execute_batch(include_str!("schema-v24.sql"))?;
    }
    if version < 25 {
        tx.execute_batch(include_str!("schema-v25.sql"))?;
        catalog::backfill_exchange_keys(tx)?;
    }
    if version < 26 {
        tx.execute_batch(include_str!("schema-v26.sql"))?;
    }
    if version < 27 {
        tx.execute_batch(include_str!("schema-v27.sql"))?;
    }
    if version < 28 {
        tx.execute_batch(include_str!("schema-v28.sql"))?;
    }
    if version < 29 {
        tx.execute_batch(include_str!("schema-v29.sql"))?;
        vacancy_cards::install_invalidation(tx)?;
    }
    if version < 30 {
        tx.execute_batch(include_str!("schema-v30.sql"))?;
    }
    if version < 31 {
        tx.execute_batch(include_str!("schema-v31.sql"))?;
    }
    if version < 32 {
        tx.execute_batch(include_str!("schema-v32.sql"))?;
    }
    if version < 33 {
        tx.execute_batch(include_str!("schema-v33.sql"))?;
    }
    if version < 34 {
        tx.execute_batch(include_str!("schema-v34.sql"))?;
        telegram_channels::spread_first_checks(tx, 0)?;
    }
    if version < 35 {
        tx.execute_batch(include_str!("schema-v35.sql"))?;
        if version >= 25 {
            catalog::backfill_linked_keys(tx)?;
        }
        publications::normalize_talanto(tx)?;
        telegram_channels::backfill_links(tx, None)?;
    }
    if version < 36 {
        tx.execute_batch(include_str!("schema-v36.sql"))?;
    }
    if version < 37 {
        external_apply::migrate_contacts(tx)?;
        tx.execute_batch(include_str!("schema-v37.sql"))?;
    }
    if version < 38 {
        tx.execute_batch(include_str!("schema-v38.sql"))?;
    }
    if version < 39 {
        tx.execute_batch(include_str!("schema-v39.sql"))?;
    }
    if version < 40 {
        tx.execute_batch(include_str!("schema-v40.sql"))?;
    }
    Ok(())
}

fn migrate_through_v20(tx: &rusqlite::Transaction<'_>, version: i64) -> Result<()> {
    if version == 0 {
        tx.execute_batch(include_str!("schema.sql"))?;
    }
    if version < 2 {
        tx.execute_batch(include_str!("schema-v2.sql"))?;
    }
    if version < 3 {
        tx.execute_batch(include_str!("schema-tracker.sql"))?;
        tx.execute_batch(include_str!("schema-documents.sql"))?;
        tx.execute_batch(include_str!("schema-fit.sql"))?;
        tx.execute_batch("PRAGMA user_version = 3")?;
    }
    if version < 4 {
        tx.execute_batch(include_str!("schema-catalog.sql"))?;
    }
    if version < 5 {
        tx.execute_batch(include_str!("schema-v5.sql"))?;
    }
    if version < 6 {
        tx.execute_batch(include_str!("schema-profile-v6.sql"))?;
        tx.execute_batch(include_str!("schema-experience-v6.sql"))?;
        tx.execute_batch("PRAGMA user_version = 6")?;
    }
    if version < 7 {
        tx.execute_batch(include_str!("schema-v7.sql"))?;
    }
    if version < 8 {
        tx.execute_batch(include_str!("schema-v8.sql"))?;
    }
    if version < 9 {
        tx.execute_batch(include_str!("schema-v9.sql"))?;
    }
    if version < 10 {
        tx.execute_batch(include_str!("schema-v10.sql"))?;
        intake::backfill_dedup_keys(tx)?;
    }
    if version < 11 {
        tx.execute_batch(include_str!("schema-v11.sql"))?;
    }
    if version < 12 {
        tx.execute_batch(include_str!("schema-v12.sql"))?;
    }
    if version < 13 {
        tx.execute_batch(include_str!("schema-v13.sql"))?;
    }
    if version < 14 {
        tx.execute_batch(include_str!("schema-v14.sql"))?;
    }
    if version < 15 {
        // Early builds of v14 created the queues without recording retry timestamps.
        for table in SCHEDULE_POST_TABLES {
            let has_attempts: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM pragma_table_info(?1) WHERE name='attempted_at')",
                [table],
                |row| row.get(0),
            )?;
            if !has_attempts {
                tx.execute(
                    &format!("ALTER TABLE {table} ADD COLUMN attempted_at INTEGER"),
                    [],
                )?;
            }
        }
        tx.execute_batch(include_str!("schema-v15.sql"))?;
    }
    if version < 16 {
        tx.execute_batch(include_str!("schema-v16.sql"))?;
    }
    if version < 17 {
        tx.execute_batch(include_str!("schema-v17.sql"))?;
    }
    if version < 18 {
        tx.execute_batch(include_str!("schema-v18.sql"))?;
    }
    if version < 19 {
        tx.execute_batch(include_str!("schema-v19.sql"))?;
    }
    if version < 20 {
        tx.execute_batch(include_str!("schema-v20.sql"))?;
    }
    Ok(())
}

#[cfg(test)]
fn open_v20_fixture(path: &Path) -> Connection {
    let mut conn = Connection::open(path).unwrap();
    conn.execute_batch("PRAGMA foreign_keys=ON").unwrap();
    let tx = conn.transaction().unwrap();
    migrate_through_v20(&tx, 0).unwrap();
    tx.commit().unwrap();
    conn
}

#[cfg(test)]
fn drop_v48_columns(conn: &Connection) {
    conn.execute_batch(
        "ALTER TABLE application_reply DROP COLUMN details;
         ALTER TABLE application_event DROP COLUMN reply;",
    )
    .unwrap();
}

#[cfg(test)]
fn drop_v47_tables(conn: &Connection) {
    drop_v48_columns(conn);
    conn.execute_batch(
        "DROP VIEW active_unified_apply;
        DROP TRIGGER queue_unified_search; DROP TRIGGER queue_unified_telegram;
        DROP TRIGGER discard_unified_search; DROP TRIGGER discard_unified_telegram;
        DROP TRIGGER reset_unified_search; DROP TRIGGER reset_unified_telegram;
        DROP TABLE unified_apply_job; DROP TABLE unified_apply_rule; DROP TABLE apply_claim;",
    )
    .unwrap();
}

#[cfg(test)]
fn drop_v40_tables(conn: &Connection) {
    drop_v47_tables(conn);
    conn.execute_batch(
        "DROP TABLE interview_take;
         DROP TABLE rehearsal_audio;
         DROP TABLE rehearsal_turn;
         DROP TABLE rehearsal_session;
         DROP TRIGGER clear_external_review;
         DROP TRIGGER clear_telegram_review;
         DROP TRIGGER reset_external_reviews;
         DROP TRIGGER reset_telegram_reviews;
         DROP TRIGGER enroll_external_search;
         DROP TRIGGER resume_external_search;
         DROP TRIGGER enroll_telegram_channel;
         DROP TRIGGER resume_telegram_channel;
         DROP INDEX external_review_id;
         DROP INDEX telegram_review_id;
         ALTER TABLE external_apply_job DROP COLUMN review_data;
         ALTER TABLE external_apply_job DROP COLUMN review_id;
         ALTER TABLE telegram_apply_job DROP COLUMN review_data;
         ALTER TABLE telegram_apply_job DROP COLUMN review_id;
         ALTER TABLE external_apply_rule DROP COLUMN require_confirmation;
         ALTER TABLE telegram_apply_rule DROP COLUMN require_confirmation;
         DROP TRIGGER queue_external_apply;
         DROP TRIGGER refresh_external_apply_query;
         DROP TRIGGER remove_external_apply_search;
         DROP TABLE external_apply_search;
         ALTER TABLE external_apply_rule DROP COLUMN interval_minutes;
         ALTER TABLE telegram_apply_rule DROP COLUMN interval_minutes;",
    )
    .unwrap();
    let sql = include_str!("schema-v23.sql");
    conn.execute_batch(
        &sql[sql.find("CREATE TRIGGER").unwrap()..sql.find("PRAGMA user_version").unwrap()],
    )
    .unwrap();
    conn.execute_batch(
        "DROP TRIGGER queue_telegram_apply;
         DROP TRIGGER invalidate_telegram_apply;
         DROP TRIGGER remove_telegram_apply_channel;
         ALTER TABLE telegram_apply_rule ADD COLUMN channel_id INTEGER REFERENCES telegram_channel(id) ON DELETE SET NULL;
         UPDATE telegram_apply_rule SET channel_id=(SELECT min(channel_id) FROM telegram_apply_channel);
         DROP TABLE telegram_apply_channel;",
    )
    .unwrap();
    // Restore the original triggers for pre-v40 fixtures.
    let sql = include_str!("schema-v24.sql");
    conn.execute_batch(
        &sql[sql.find("CREATE TRIGGER").unwrap()..sql.find("PRAGMA user_version").unwrap()],
    )
    .unwrap();
}

#[cfg(test)]
fn drop_v39_columns(conn: &Connection) {
    drop_v40_tables(conn);
    conn.execute_batch(
        "DROP TRIGGER pause_linkedin_on_disconnect;
         DROP TRIGGER pause_linkedin_on_change;
         ALTER TABLE linkedin_search DROP COLUMN linkedin_mode;",
    )
    .unwrap();
}

#[cfg(test)]
fn drop_v38_columns(conn: &Connection) {
    drop_v39_columns(conn);
    conn.execute_batch(
        "ALTER TABLE external_apply_rule DROP COLUMN letter_provider;
         ALTER TABLE telegram_apply_rule DROP COLUMN letter_provider;",
    )
    .unwrap();
}

#[cfg(test)]
fn drop_v37_columns(conn: &Connection) {
    drop_v38_columns(conn);
    conn.execute_batch(
        "ALTER TABLE external_apply_rule DROP COLUMN filters;
         ALTER TABLE telegram_apply_rule DROP COLUMN filters;
         ALTER TABLE external_apply_rule ADD COLUMN name TEXT NOT NULL DEFAULT '';
         ALTER TABLE external_apply_rule ADD COLUMN email TEXT NOT NULL DEFAULT '';",
    )
    .unwrap();
}

#[cfg(test)]
fn drop_v36_tables(conn: &Connection) {
    drop_v37_columns(conn);
    conn.execute_batch("DROP TABLE ai_token_day").unwrap();
}

#[cfg(test)]
fn drop_v35_columns(conn: &Connection) {
    drop_v36_tables(conn);
    conn.execute_batch(
        "DROP INDEX telegram_linked_post;
         ALTER TABLE telegram_channel_post DROP COLUMN posting_key;",
    )
    .unwrap();
}

#[cfg(test)]
fn drop_v34_columns(conn: &Connection) {
    drop_v35_columns(conn);
    conn.execute_batch(
        "ALTER TABLE telegram_channel DROP COLUMN next_at;
         ALTER TABLE telegram_channel DROP COLUMN retry_fetch;",
    )
    .unwrap();
}

#[cfg(test)]
fn drop_v33_tables(conn: &Connection) {
    drop_v34_columns(conn);
    conn.execute_batch(
        "DROP TRIGGER clear_linkedin_on_restore;
         DROP TABLE linkedin_connection;
         DROP TABLE linkedin_retired_profile;",
    )
    .unwrap();
}

#[cfg(test)]
fn drop_v32_tables(conn: &Connection) {
    drop_v33_tables(conn);
    conn.execute_batch(
        "DROP TRIGGER clear_hh_on_restore;
         DROP TABLE hh_connection;
         DROP TABLE hh_retired_profile;
         DROP TABLE hh_message;
         DROP TABLE hh_status_event;
         DROP TABLE hh_thread;",
    )
    .unwrap();
}

#[cfg(test)]
fn drop_v31_columns(conn: &Connection) {
    drop_v32_tables(conn);
    conn.execute_batch(
        "DROP TRIGGER enqueue_linkedin_detail;
         DROP INDEX linkedin_detail_order;
         ALTER TABLE linkedin_search_post DROP COLUMN detail_order;",
    )
    .unwrap();
}

#[cfg(test)]
fn drop_v30_columns(conn: &Connection) {
    drop_v31_columns(conn);
    conn.execute(
        "ALTER TABLE linkedin_cooldown DROP COLUMN rate_limit_streak",
        [],
    )
    .unwrap();
}

#[cfg(test)]
fn drop_v29_tables(conn: &Connection) {
    drop_v30_columns(conn);
    conn.execute_batch(
        "DROP VIEW vacancy_origin; DROP VIEW archived_vacancy; DROP TRIGGER record_vacancy_age;
        DROP TABLE vacancy_age; DROP INDEX inbox_status; DROP INDEX linkedin_pending_url;
        DROP INDEX catalog_apply_url; DROP INDEX story_by_skill; DROP INDEX vacancy_by_skill;",
    )
    .unwrap();
    let triggers = conn.prepare("SELECT name FROM sqlite_schema WHERE type='trigger' AND name GLOB 'invalidate_listing_*'").unwrap()
        .query_map([], |r| r.get::<_,String>(0)).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();
    for trigger in triggers {
        conn.execute_batch(&format!("DROP TRIGGER {trigger}"))
            .unwrap();
    }
    conn.execute_batch("DROP TABLE vacancy_rating; DROP TABLE vacancy_listing;")
        .unwrap();
}

#[cfg(test)]
fn drop_v20_tables(conn: &Connection) {
    drop_v29_tables(conn);
    conn.execute(
        "DELETE FROM vacancy_source_cooldown WHERE provider IN ('talanto','himalayas')",
        [],
    )
    .unwrap();
    conn.execute_batch("DROP TABLE vacancy_publication; ALTER TABLE telegram_channel_post DROP COLUMN published_at; DROP TABLE vacancy_exchange_key; DROP TRIGGER queue_telegram_apply; DROP TRIGGER invalidate_telegram_apply; DROP TABLE telegram_apply_job; DROP TABLE telegram_apply_rule; DROP TRIGGER queue_external_apply; DROP TRIGGER refresh_external_apply_query; DROP TABLE external_apply_job; DROP TABLE external_apply_rule; DROP TABLE interview_audio;").unwrap();
}

#[cfg(test)]
fn drop_v19_tables(conn: &Connection) {
    drop_v20_tables(conn);
    conn.execute_batch("DROP TABLE interview_screening; DROP TABLE collection_restore_state;")
        .unwrap();
}

#[cfg(test)]
fn drop_v18_tables(conn: &Connection) {
    drop_v19_tables(conn);
    conn.execute_batch(
        "DROP TRIGGER clean_linkedin_inbox_state;
         DROP INDEX linkedin_search_post_url;
         DROP TABLE linkedin_inbox_state;
         DROP TABLE vacancy_inbox;
         DROP TABLE application_reply;",
    )
    .unwrap();
}

#[cfg(test)]
fn drop_v17_tables(conn: &Connection) {
    drop_v18_tables(conn);
    conn.execute_batch("DROP TABLE interview_preparation")
        .unwrap();
}

#[cfg(test)]
fn drop_v16_tables(conn: &Connection) {
    drop_v17_tables(conn);
    conn.execute_batch("DROP TABLE experience_chat").unwrap();
}

#[cfg(test)]
fn drop_v15_columns(conn: &Connection) {
    drop_v16_tables(conn);
    for table in ["linkedin_search", "vacancy_search", "telegram_channel"] {
        conn.execute(&format!("ALTER TABLE {table} DROP COLUMN last_found"), [])
            .unwrap();
    }
}

#[cfg(test)]
fn drop_v14_columns(conn: &Connection) {
    drop_v15_columns(conn);
    for table in ["linkedin_search", "vacancy_search", "telegram_channel"] {
        for column in ["name", "stopped", "last_run", "last_added"] {
            conn.execute(&format!("ALTER TABLE {table} DROP COLUMN {column}"), [])
                .unwrap();
        }
    }
    conn.execute("ALTER TABLE telegram_channel DROP COLUMN result_limit", [])
        .unwrap();
    for table in SCHEDULE_POST_TABLES {
        conn.execute(&format!("ALTER TABLE {table} DROP COLUMN attempted_at"), [])
            .unwrap();
    }
}

#[cfg(test)]
fn drop_v12_tables(conn: &Connection) {
    drop_v14_columns(conn);
    conn.execute_batch(
        "DROP TABLE vacancy_id_floor; DROP TABLE vacancy_search_post; DROP TABLE vacancy_search; DROP TABLE vacancy_source_cooldown;",
    )
    .unwrap();
}

#[cfg(test)]
fn drop_v11_tables(conn: &Connection) {
    drop_v12_tables(conn);
    conn.execute_batch(
        "DROP TABLE linkedin_search_post; DROP TABLE linkedin_search; DROP TABLE linkedin_cooldown;",
    )
    .unwrap();
}

#[derive(Serialize, Deserialize)]
pub struct Job {
    pub id: Option<i64>,
    pub title: String,
    pub company: String,
    pub skills: Vec<String>,
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Story {
    pub id: Option<i64>,
    pub title: String,
    pub action: String,
    pub result: String,
    pub skills: Vec<String>,
}
#[derive(Serialize)]
pub struct Library {
    #[serde(rename = "vacancyCount")]
    pub vacancy_count: usize,
    pub vacancies: Vec<Job>,
    pub cases: Vec<Story>,
    pub skills: Vec<String>,
}

#[cfg(test)]
pub fn save_job(conn: &mut Connection, job: Job) -> Result<i64> {
    save_job_with_details(conn, job, None)
}

pub fn save_job_with_details(
    conn: &mut Connection,
    job: Job,
    details: Option<&fit::VacancyDetails>,
) -> Result<i64> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let unknown_skills = if job.skills.is_empty()
        && let Some(id) = job.id
    {
        tx.query_row(
            "SELECT (EXISTS(SELECT 1 FROM vacancy_intake WHERE vacancy_id=?1)
              OR EXISTS(SELECT 1 FROM catalog_vacancy WHERE vacancy_id=?1))
             AND NOT EXISTS(SELECT 1 FROM vacancy_skill WHERE vacancy_id=?1)",
            [id],
            |row| row.get(0),
        )?
    } else {
        false
    };
    let id = write_job(&tx, &job, unknown_skills)?;
    if let Some(details) = details {
        fit::save_vacancy_details(&tx, id, details, None)?;
    }
    tx.commit()?;
    Ok(id)
}

pub fn delete_job(conn: &mut Connection, id: i64) -> Result<()> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute("DELETE FROM document_version WHERE vacancy_id=?1", [id])?;
    tx.execute("DELETE FROM application WHERE vacancy_id=?1", [id])?;
    tx.execute("DELETE FROM vacancy_skill WHERE vacancy_id=?1", [id])?;
    if tx.execute("DELETE FROM vacancy WHERE id=?1", [id])? == 0 {
        return Err("Вакансия не найдена. / Vacancy not found.".into());
    }
    tx.execute(
        "UPDATE vacancy_id_floor SET last_deleted_id=MAX(last_deleted_id, ?1) WHERE singleton=1",
        [id],
    )?;
    tx.commit()?;
    Ok(())
}

fn write_job(tx: &rusqlite::Transaction, job: &Job, allow_unknown_skills: bool) -> Result<i64> {
    let title = job.title.trim();
    if job.skills.is_empty() && !allow_unknown_skills {
        return Err("Добавьте хотя бы один навык.".into());
    }
    if title.is_empty() {
        return Err("Введите название вакансии.".into());
    }
    let id = if let Some(id) = job.id {
        if tx.execute(
            "UPDATE vacancy SET title=?1,company=?2 WHERE id=?3",
            params![title, job.company.trim(), id],
        )? == 0
        {
            return Err("Вакансия не найдена.".into());
        }
        id
    } else {
        tx.query_row(
            "INSERT INTO vacancy(id,title,company)
             SELECT MAX(COALESCE((SELECT MAX(id) FROM vacancy), 0), last_deleted_id)+1, ?1, ?2
             FROM vacancy_id_floor WHERE singleton=1 RETURNING id",
            params![title, job.company.trim()],
            |row| row.get(0),
        )?
    };
    Owner::Vacancy.replace_skills(tx, id, &job.skills)?;
    Ok(id)
}

#[cfg(test)]
pub fn save_story(conn: &mut Connection, story: Story) -> Result<i64> {
    save_story_with_details(conn, story, None)
}

pub fn save_story_with_details(
    conn: &mut Connection,
    story: Story,
    details: Option<&experience::StoryDetails>,
) -> Result<i64> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let allow_unknown_skills = if story.skills.is_empty()
        && let Some(id) = story.id
    {
        tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM story WHERE id=?1
             AND NOT EXISTS(SELECT 1 FROM story_skill WHERE story_id=?1))",
            [id],
            |row| row.get(0),
        )?
    } else {
        false
    };
    let id = write_story(&tx, &story, allow_unknown_skills)?;
    if let Some(details) = details {
        experience::write_story_details(&tx, id, details)?;
    }
    tx.commit()?;
    Ok(id)
}

fn write_story(
    tx: &rusqlite::Transaction,
    story: &Story,
    allow_unknown_skills: bool,
) -> Result<i64> {
    let title = story.title.trim();
    if story.skills.is_empty() && !allow_unknown_skills {
        return Err("Добавьте хотя бы один навык.".into());
    }
    if title.is_empty() {
        return Err("Введите название кейса.".into());
    }
    let id = if let Some(id) = story.id {
        if tx.execute(
            "UPDATE story SET title=?1,action=?2,result=?3 WHERE id=?4",
            params![title, story.action.trim(), story.result.trim(), id],
        )? == 0
        {
            return Err("Кейс не найден.".into());
        }
        id
    } else {
        tx.execute(
            "INSERT INTO story(title,action,result) VALUES (?1,?2,?3)",
            params![title, story.action.trim(), story.result.trim()],
        )?;
        tx.last_insert_rowid()
    };
    Owner::Story.replace_skills(tx, id, &story.skills)?;
    Ok(id)
}

pub fn library(conn: &mut Connection) -> Result<Library> {
    let tx = conn.transaction()?;
    let snapshot = read_library(&tx)?;
    tx.commit()?;
    Ok(snapshot)
}

fn read_jobs(tx: &rusqlite::Transaction, id: Option<i64>) -> rusqlite::Result<Vec<Job>> {
    let mut stmt = tx.prepare_cached(
        "SELECT v.id, v.title, v.company, s.name
         FROM vacancy v LEFT JOIN vacancy_skill vs ON vs.vacancy_id = v.id
         LEFT JOIN skill s ON s.id = vs.skill_id
         WHERE v.id BETWEEN ?1 AND ?2 ORDER BY v.id DESC, s.normalized",
    )?;
    let mut rows = stmt.query([id.unwrap_or(i64::MIN), id.unwrap_or(i64::MAX)])?;
    let mut jobs: Vec<Job> = Vec::new();
    while let Some(row) = rows.next()? {
        let id = Some(row.get(0)?);
        if jobs.last().is_none_or(|job| job.id != id) {
            jobs.push(Job {
                id,
                title: row.get(1)?,
                company: row.get(2)?,
                skills: Vec::new(),
            });
        }
        if let Some(skill) = row.get(3)? {
            jobs.last_mut().unwrap().skills.push(skill);
        }
    }
    Ok(jobs)
}

pub(crate) fn job(conn: &mut Connection, id: i64) -> Result<Job> {
    let tx = conn.transaction()?;
    let job = read_jobs(&tx, Some(id))?.pop().ok_or("Vacancy not found")?;
    tx.commit()?;
    Ok(job)
}

#[cfg(test)]
pub(crate) fn vacancy_choices(conn: &Connection) -> Result<Vec<Job>> {
    Ok(conn
        .prepare("SELECT id,title,company FROM vacancy ORDER BY id DESC")?
        .query_map([], |row| {
            Ok(Job {
                id: row.get(0)?,
                title: row.get(1)?,
                company: row.get(2)?,
                skills: Vec::new(),
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

// Counts are enough at startup. Fetch the full stories only for the screens
// that use their content, and use skill_options for editor suggestions.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WindowLibrary {
    pub(crate) vacancy_count: usize,
    pub(crate) vacancies: Vec<Job>,
    case_count: usize,
    skill_count: usize,
}

pub(crate) fn window_library(conn: &mut Connection) -> Result<WindowLibrary> {
    let tx = conn.transaction()?;
    let vacancies = tx.prepare(
        "SELECT id,title,company,(SELECT s.name FROM vacancy_skill vs JOIN skill s ON s.id=vs.skill_id
            WHERE vs.vacancy_id=vacancy.id LIMIT 1)
         FROM vacancy WHERE id=coalesce((SELECT max(vacancy_id) FROM vacancy_skill),(SELECT max(id) FROM vacancy))")?
        .query_map([], |row| Ok(Job {
            id: row.get(0)?, title: row.get(1)?, company: row.get(2)?,
            skills: row.get::<_,Option<String>>(3)?.into_iter().collect(),
        }))?.collect::<rusqlite::Result<_>>()?;
    let library = WindowLibrary {
        vacancy_count: tx.query_row("SELECT count(*) FROM vacancy", [], |row| row.get(0))?,
        case_count: tx.query_row("SELECT count(*) FROM story", [], |row| row.get(0))?,
        skill_count: tx.query_row("SELECT count(*) FROM skill", [], |row| row.get(0))?,
        vacancies,
    };
    tx.commit()?;
    Ok(library)
}

pub(crate) fn list_cases(conn: &mut Connection) -> Result<Vec<Story>> {
    let tx = conn.transaction()?;
    let cases = read_cases(&tx)?;
    tx.commit()?;
    Ok(cases)
}

fn read_cases(tx: &rusqlite::Transaction) -> rusqlite::Result<Vec<Story>> {
    tx.prepare("SELECT id,title,action,result FROM story ORDER BY id DESC")?
        .query_map([], |r| {
            let id = r.get(0)?;
            Ok(Story {
                id: Some(id),
                title: r.get(1)?,
                action: r.get(2)?,
                result: r.get(3)?,
                skills: Owner::Story
                    .skills(tx, id)?
                    .into_iter()
                    .map(|s| s.1)
                    .collect(),
            })
        })?
        .collect()
}

fn read_library(tx: &rusqlite::Transaction) -> Result<Library> {
    let vacancies = read_jobs(tx, None)?;
    let cases = read_cases(tx)?;
    let skills = tx
        .prepare("SELECT name FROM skill ORDER BY normalized")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(Library {
        vacancy_count: tx.query_row("SELECT count(*) FROM vacancy", [], |row| row.get(0))?,
        vacancies,
        cases,
        skills,
    })
}

#[derive(Serialize)]
pub(crate) struct Deadlines {
    overdue: u32,
    today: u32,
}

pub(crate) fn due_counts(conn: &Connection) -> Result<Deadlines> {
    Ok(conn.query_row(
        "SELECT COUNT(*) FILTER (WHERE d.due_date < date('now','localtime')),
                COUNT(*) FILTER (WHERE d.due_date = date('now','localtime'))
         FROM application_deadline d JOIN application a USING (vacancy_id)
         WHERE a.status <> 'closed'",
        [],
        |row| {
            Ok(Deadlines {
                overdue: row.get(0)?,
                today: row.get(1)?,
            })
        },
    )?)
}
