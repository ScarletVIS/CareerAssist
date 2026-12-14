use super::{Result, interview::ensure_application};
use rusqlite::{Connection, OptionalExtension, Row, TransactionBehavior, blob::ZeroBlob, params};
use serde::Serialize;
use std::{
    fs::File,
    io::{self, Read, Seek, Write},
    path::Path,
};

const WAV_HEADER_BYTES: i32 = 44;
const MAX_WAV_BYTES: u64 = 128 * 1024 * 1024;
const NO_VACANCY: &str = "Вакансия не найдена. / Vacancy not found.";
const NO_AUDIO: &str =
    "Аудиозапись не найдена в отклике. / Audio recording not found in the application.";
const INVALID_AUDIO: &str =
    "Не удалось прочитать WAV-файл записи. / Could not read the WAV recording.";
const STALE_SOURCE: &str = "Вакансия или коллекция изменилась во время записи. Откройте вакансию заново. / The vacancy or collection changed during recording. Reopen the vacancy.";

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Audio {
    pub(crate) id: i64,
    pub(crate) created_at: i64,
    pub(crate) bytes: i64,
    pub(crate) interrupted: bool,
}

#[derive(PartialEq, Eq)]
pub(crate) struct CaptureSource {
    vacancy_id: i64,
    title: String,
    company: String,
    restore_revision: String,
}

pub(crate) fn capture_source(conn: &Connection, vacancy_id: i64) -> Result<CaptureSource> {
    conn.query_row(
        "SELECT v.title, v.company, s.revision FROM vacancy v CROSS JOIN collection_restore_state s
             WHERE v.id=?1 AND s.singleton=1",
        [vacancy_id],
        |row| {
            Ok(CaptureSource {
                vacancy_id,
                title: row.get(0)?,
                company: row.get(1)?,
                restore_revision: row.get(2)?,
            })
        },
    )
    .optional()?
    .ok_or_else(|| NO_VACANCY.into())
}

fn metadata(row: &Row<'_>) -> rusqlite::Result<Audio> {
    Ok(Audio {
        id: row.get(0)?,
        created_at: row.get(1)?,
        bytes: row.get(2)?,
        interrupted: row.get(3)?,
    })
}

fn open_wav(path: &Path) -> Result<(File, i32)> {
    let mut file = File::open(path).map_err(|_| INVALID_AUDIO)?;
    let meta = file.metadata()?;
    if !meta.is_file() || !(WAV_HEADER_BYTES as u64 + 1..=MAX_WAV_BYTES).contains(&meta.len()) {
        return Err(INVALID_AUDIO.into());
    }
    let mut header = [0; 12];
    file.read_exact(&mut header).map_err(|_| INVALID_AUDIO)?;
    if &header[..4] != b"RIFF" || &header[8..] != b"WAVE" {
        return Err(INVALID_AUDIO.into());
    }
    file.rewind()?;
    Ok((file, i32::try_from(meta.len())?))
}

pub(crate) fn save(
    conn: &mut Connection,
    vacancy_id: i64,
    path: &Path,
    interrupted: bool,
    source: &CaptureSource,
) -> Result<Audio> {
    let (mut wav, bytes) = open_wav(path)?;
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if &capture_source(&tx, vacancy_id)? != source {
        return Err(STALE_SOURCE.into());
    }
    ensure_application(&tx, vacancy_id)?;
    let audio = tx.query_row(
        "INSERT INTO interview_audio (vacancy_id, wav, interrupted) VALUES (?1, ?2, ?3)
         RETURNING id, created_at, length(wav), interrupted",
        params![vacancy_id, ZeroBlob(bytes), interrupted],
        metadata,
    )?;
    let mut blob = tx.blob_open("main", "interview_audio", "wav", audio.id, false)?;
    if io::copy(&mut wav, &mut blob)? != bytes as u64 {
        return Err(INVALID_AUDIO.into());
    }
    blob.close()?;
    tx.commit()?;
    Ok(audio)
}

pub(crate) fn list(conn: &Connection, vacancy_id: i64) -> Result<Vec<Audio>> {
    let mut stmt = conn.prepare(
        "SELECT id, created_at, length(wav), interrupted FROM interview_audio
         WHERE vacancy_id=?1 ORDER BY id DESC",
    )?;
    Ok(stmt
        .query_map([vacancy_id], metadata)?
        .collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn copy_to(
    conn: &Connection,
    vacancy_id: i64,
    id: i64,
    writer: &mut impl Write,
) -> Result<()> {
    if !contains(conn, vacancy_id, id)? {
        return Err(NO_AUDIO.into());
    }
    let mut blob = conn.blob_open("main", "interview_audio", "wav", id, true)?;
    io::copy(&mut blob, writer)?;
    blob.close()?;
    Ok(())
}

pub(crate) fn contains(conn: &Connection, vacancy_id: i64, id: i64) -> Result<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM interview_audio WHERE vacancy_id=?1 AND id=?2)",
        params![vacancy_id, id],
        |row| row.get(0),
    )?)
}

pub(crate) fn delete(conn: &Connection, vacancy_id: i64, id: i64) -> Result<()> {
    if conn.execute(
        "DELETE FROM interview_audio WHERE vacancy_id=?1 AND id=?2",
        params![vacancy_id, id],
    )? == 0
    {
        return Err(NO_AUDIO.into());
    }
    Ok(())
}
