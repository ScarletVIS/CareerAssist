use super::whisper::{self, WHISPER_REQUIRED};
use crate::{Db, store::interview_audio, with_db};
use rusqlite::Connection;
use serde::Serialize;
use std::{
    ffi::OsStr,
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::{ExitStatus, Stdio},
    sync::{Arc, Mutex},
    time::Duration,
};
use tauri::{AppHandle, Manager, State, WebviewWindow};
use tauri_plugin_dialog::DialogExt;
use tempfile::{NamedTempFile, TempDir};
use tokio::{
    io::AsyncWriteExt,
    process::{Child, Command},
};

pub(crate) mod setup;
pub(crate) mod voice;

const UNSUPPORTED: &str = "Запись с микрофона и системного выхода доступна в Linux с PulseAudio или PipeWire-Pulse. / Recording the microphone and system output is available on Linux with PulseAudio or PipeWire-Pulse.";
const FFMPEG_REQUIRED: &str = "Для записи установите FFmpeg с поддержкой PulseAudio. / Install FFmpeg with PulseAudio support to record.";
const PULSE_REQUIRED: &str = "Для записи нужен pactl и работающий PulseAudio или PipeWire-Pulse. / Recording requires pactl and a running PulseAudio or PipeWire-Pulse server.";
const AUDIO_SOURCE: &str = "Проверьте микрофон и системный аудиовыход по умолчанию. / Check your default microphone and system audio output.";
const CAPTURE_FAILED: &str = "Не удалось получить звук с микрофона и системного выхода. / Could not capture the microphone and system output.";
const CAPTURE_STOP_FAILED: &str =
    "Не удалось остановить запись. Попробуйте ещё раз. / Could not stop the recording. Try again.";
const TRANSCRIBE_FAILED: &str = "Не удалось расшифровать запись. Проверьте модель Whisper и повторите попытку. / Transcription failed. Check the Whisper model and try again.";
const AUDIO_REMOVED: &str = "Аудиозапись больше не принадлежит этому отклику. / The recording no longer belongs to this application.";
const NO_SPEECH: &str =
    "В записи не найдена разборчивая речь. / No intelligible speech was found in the recording.";
const RECORDING_BUSY: &str =
    "Завершите или удалите текущую запись. / Finish or discard the current recording.";
const NO_RECORDING: &str = "Активная запись не найдена. / No active recording was found.";
const RECORDING_STATE: &str =
    "Не удалось открыть состояние записи. / Could not open the recording state.";
const RECORDING_FILES: &str =
    "Не удалось подготовить временные файлы записи. / Could not prepare temporary recording files.";
const SAVE_FAILED: &str = "Не удалось сохранить аудиозапись. / Could not save the recording.";
const EXPORT_FAILED: &str = "Не удалось сохранить WAV-файл. / Could not save the WAV file.";
const RECORDING_SECONDS: &str = "3600";
const MAX_OUTPUT_BYTES: u64 = 1_048_576;

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
enum Phase {
    Idle,
    Recording,
    Ready,
    Transcribing,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RecordingStatus {
    supported: bool,
    transcriber_ready: bool,
    phase: Phase,
    interrupted: bool,
    transcribing_id: Option<i64>,
    recordings: Vec<interview_audio::Audio>,
}

#[derive(Default)]
pub(crate) struct Recordings {
    state: Mutex<RecordingState>,
}

#[derive(Default)]
struct RecordingState {
    closing: bool,
    sequence: u64,
    session: Option<Session>,
}

impl RecordingState {
    fn saving(&self) -> bool {
        self.session.as_ref().is_some_and(|session| {
            matches!(session.operation, Operation::Capture { saving: true, .. })
        })
    }
}

enum Operation {
    Capture {
        source: Arc<interview_audio::CaptureSource>,
        saving: bool,
        interrupted: bool,
    },
    Transcribing(i64),
    Voice(voice::Voice),
}

struct Session {
    sequence: u64,
    vacancy_id: i64,
    files: Arc<TempDir>,
    operation: Operation,
    child: Option<Child>,
}

fn wav(directory: &TempDir) -> PathBuf {
    directory.path().join("call.wav")
}

impl Session {
    fn refresh_capture(&mut self) -> Result<(), String> {
        if let Operation::Capture {
            saving: false,
            interrupted,
            ..
        } = &mut self.operation
            && let Some(child) = self.child.as_mut()
            && let Some(status) = child.try_wait().map_err(|_| CAPTURE_FAILED)?
        {
            self.child = None;
            *interrupted = !status.success();
        }
        Ok(())
    }

    fn status(&self) -> (Phase, bool, Option<i64>) {
        match self.operation {
            Operation::Capture { interrupted, .. } => (
                if self.child.is_some() {
                    Phase::Recording
                } else {
                    Phase::Ready
                },
                interrupted,
                None,
            ),
            Operation::Transcribing(recording_id) => {
                (Phase::Transcribing, false, Some(recording_id))
            }
            // A voice draft uses the same exclusive slot but isn't a call recording.
            Operation::Voice(_) => (Phase::Idle, false, None),
        }
    }
}

impl Recordings {
    fn with_state<T>(
        &self,
        run: impl FnOnce(&mut RecordingState) -> Result<T, String>,
    ) -> Result<T, String> {
        let mut state = self.state.lock().map_err(|_| RECORDING_STATE)?;
        run(&mut state)
    }

    fn open(
        &self,
        vacancy_id: i64,
        operation: Operation,
        spawn: impl FnOnce(&TempDir) -> Result<Option<Child>, String>,
    ) -> Result<(u64, Arc<TempDir>), String> {
        let mut directory = tempfile::Builder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            directory.permissions(fs::Permissions::from_mode(0o700));
        }
        let files = Arc::new(directory.tempdir().map_err(|_| RECORDING_FILES)?);
        self.with_state(|state| {
            if state.closing || state.session.is_some() {
                return Err(RECORDING_BUSY.into());
            }
            let child = spawn(&files)?;
            state.sequence += 1;
            state.session = Some(Session {
                sequence: state.sequence,
                vacancy_id,
                files: Arc::clone(&files),
                operation,
                child,
            });
            Ok((state.sequence, files))
        })
    }

    pub(crate) fn close(&self) {
        let _ = self.with_state(|state| {
            state.closing = true;
            state.session = None;
            Ok(())
        });
    }

    pub(crate) fn try_close(&self) -> bool {
        self.with_state(|state| {
            if state.saving() {
                return Ok(false);
            }
            state.closing = true;
            state.session = None;
            Ok(true)
        })
        .unwrap_or(false)
    }

    fn with_session<T>(
        &self,
        sequence: u64,
        run: impl FnOnce(&mut Session) -> Result<T, String>,
    ) -> Result<T, String> {
        self.with_state(|state| {
            state
                .session
                .as_mut()
                .filter(|session| session.sequence == sequence)
                .ok_or_else(|| NO_RECORDING.to_owned())
                .and_then(run)
        })
    }

    fn clear(&self, sequence: u64) -> Result<(), String> {
        self.with_state(|state| {
            if state
                .session
                .as_ref()
                .is_some_and(|session| session.sequence == sequence)
            {
                state.session = None;
            }
            Ok(())
        })
    }
}

pub(super) fn linux() -> Result<(), String> {
    if cfg!(target_os = "linux") {
        Ok(())
    } else {
        Err(UNSUPPORTED.into())
    }
}

fn command(program: impl AsRef<OsStr>) -> Command {
    let mut cmd = Command::new(program);
    cmd.kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(target_os = "linux")]
    {
        let parent_id = std::process::id();
        // These syscalls do not allocate or acquire locks after fork. The parent check
        // covers a parent exit that occurs before the child can arm the signal.
        unsafe {
            cmd.pre_exec(move || {
                let unused: libc::c_ulong = 0;
                if libc::prctl(
                    libc::PR_SET_PDEATHSIG,
                    libc::SIGKILL as libc::c_ulong,
                    unused,
                    unused,
                    unused,
                ) != 0
                {
                    return Err(std::io::Error::last_os_error());
                }
                if libc::getppid() as u32 != parent_id {
                    return Err(std::io::Error::from_raw_os_error(libc::ESRCH));
                }
                Ok(())
            });
        }
    }
    cmd
}

async fn pactl(args: &[&str]) -> Result<String, String> {
    let output = tokio::time::timeout(
        Duration::from_secs(5),
        command("pactl")
            .args(args)
            .stdout(Stdio::piped())
            .env("LC_ALL", "C")
            .output(),
    )
    .await
    .map_err(|_| PULSE_REQUIRED)?
    .map_err(|_| PULSE_REQUIRED)?;
    if !output.status.success() {
        return Err(PULSE_REQUIRED.into());
    }
    String::from_utf8(output.stdout).map_err(|_| PULSE_REQUIRED.into())
}

fn resolve_sources(source: &str, sink: &str, listing: &str) -> Result<(String, String), String> {
    let source = source.trim();
    let sink = sink.trim();
    let monitor = format!("{sink}.monitor");
    let exists = |name| {
        listing
            .lines()
            .any(|line| line.split_whitespace().nth(1) == Some(name))
    };
    if source.is_empty()
        || sink.is_empty()
        || source.ends_with(".monitor")
        || !exists(source)
        || !exists(&monitor)
    {
        return Err(AUDIO_SOURCE.into());
    }
    Ok((source.to_owned(), monitor))
}

async fn audio_sources() -> Result<(String, String), String> {
    let (source, sink, listing) = tokio::try_join!(
        pactl(&["get-default-source"]),
        pactl(&["get-default-sink"]),
        pactl(&["list", "short", "sources"])
    )?;
    resolve_sources(&source, &sink, &listing)
}

fn capture(mic: &str, monitor: &str, wav: &Path) -> Result<Child, String> {
    command("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-nostats", "-stdin"])
        .args(["-thread_queue_size", "512", "-f", "pulse", "-i", mic])
        .args(["-thread_queue_size", "512", "-f", "pulse", "-i", monitor])
        .args([
            "-filter_complex",
            "[0:a][1:a]amix=inputs=2:duration=shortest",
            "-ac",
            "1",
            "-ar",
            "16000",
            "-c:a",
            "pcm_s16le",
            "-t",
            RECORDING_SECONDS,
            "-f",
            "wav",
        ])
        .arg(wav)
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|_| FFMPEG_REQUIRED.into())
}

async fn wait_for_process(
    recordings: &Recordings,
    sequence: u64,
    limit: Duration,
    error: &'static str,
) -> Result<ExitStatus, String> {
    let wait = async {
        loop {
            if let Some(status) = recordings.with_session(sequence, |session| {
                let status = session
                    .child
                    .as_mut()
                    .ok_or(NO_RECORDING)?
                    .try_wait()
                    .map_err(|_| error)?;
                if status.is_some() {
                    session.child = None;
                }
                Ok(status)
            })? {
                return Ok(status);
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    };
    tokio::time::timeout(limit, wait).await.map_err(|_| error)?
}

fn usable_audio(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|meta| meta.len() > 1024)
}

#[tauri::command]
pub(crate) fn interview_recording_get(
    app: AppHandle,
    db: Db<'_>,
    recordings: State<'_, Recordings>,
    id: i64,
) -> Result<RecordingStatus, String> {
    let supported = cfg!(target_os = "linux");
    let (phase, interrupted, transcribing_id) = recordings.with_state(|state| {
        if let Some(session) = state
            .session
            .as_mut()
            .filter(|session| session.vacancy_id == id)
        {
            session.refresh_capture()?;
            if matches!(session.operation, Operation::Capture { saving: false, .. })
                && session.child.is_none()
                && !usable_audio(&wav(&session.files))
            {
                state.session = None;
            } else {
                return Ok(session.status());
            }
        }
        Ok((Phase::Idle, false, None))
    })?;
    Ok(RecordingStatus {
        supported,
        transcriber_ready: supported && whisper::configured_paths(&app).is_ok(),
        phase,
        interrupted,
        transcribing_id,
        recordings: with_db(db, |conn| interview_audio::list(conn, id))?,
    })
}

#[tauri::command]
pub(crate) async fn interview_recording_start(
    db: Db<'_>,
    recordings: State<'_, Recordings>,
    id: i64,
) -> Result<(), String> {
    linux()?;
    let source = with_db(db, |conn| interview_audio::capture_source(conn, id))?;
    let (mic, monitor) = audio_sources().await?;
    let (sequence, _) = recordings.open(
        id,
        Operation::Capture {
            source: Arc::new(source),
            saving: false,
            interrupted: false,
        },
        |files| capture(&mic, &monitor, &wav(files)).map(Some),
    )?;
    tokio::time::sleep(Duration::from_millis(600)).await;
    let result = recordings.with_session(sequence, |session| {
        session.refresh_capture()?;
        if session.child.is_none() && !usable_audio(&wav(&session.files)) {
            return Err(CAPTURE_FAILED.into());
        }
        Ok(())
    });
    if result.is_err() {
        recordings.clear(sequence)?;
    }
    result
}

#[tauri::command]
pub(crate) async fn interview_recording_stop(
    app: AppHandle,
    recordings: State<'_, Recordings>,
    id: i64,
) -> Result<interview_audio::Audio, String> {
    linux()?;
    let (sequence, has_child, stdin) = recordings.with_state(|state| {
        let session = state
            .session
            .as_mut()
            .filter(|session| session.vacancy_id == id)
            .ok_or(NO_RECORDING)?;
        session.refresh_capture()?;
        let Operation::Capture { saving, .. } = &mut session.operation else {
            return Err(RECORDING_BUSY.into());
        };
        if *saving {
            return Err(RECORDING_BUSY.into());
        }
        *saving = true;
        Ok((
            session.sequence,
            session.child.is_some(),
            session.child.as_mut().and_then(|child| child.stdin.take()),
        ))
    })?;
    if let Some(mut stdin) = stdin {
        // A naturally terminated process can close the pipe before this write.
        let _ = stdin.write_all(b"q\n").await;
    }
    let interrupted = has_child
        && !wait_for_process(
            &recordings,
            sequence,
            Duration::from_secs(8),
            CAPTURE_FAILED,
        )
        .await
        .is_ok_and(|status| status.success());
    if interrupted
        && let Some(mut child) =
            recordings.with_session(sequence, |session| Ok(session.child.take()))?
    {
        let stopped = tokio::time::timeout(Duration::from_secs(2), child.kill())
            .await
            .is_ok_and(|result| result.is_ok());
        if !stopped && !matches!(child.try_wait(), Ok(Some(_))) {
            recordings.with_session(sequence, |session| {
                session.child = Some(child);
                if let Operation::Capture {
                    saving,
                    interrupted,
                    ..
                } = &mut session.operation
                {
                    *saving = false;
                    *interrupted = true;
                }
                Ok(())
            })?;
            return Err(CAPTURE_STOP_FAILED.into());
        }
    }
    let (files, source, interrupted) = recordings.with_session(sequence, |session| {
        let Operation::Capture {
            source,
            interrupted: failed,
            ..
        } = &mut session.operation
        else {
            return Err(RECORDING_BUSY.into());
        };
        *failed |= interrupted;
        Ok((Arc::clone(&session.files), Arc::clone(source), *failed))
    })?;
    if !usable_audio(&wav(&files)) {
        recordings.clear(sequence)?;
        return Err(CAPTURE_FAILED.into());
    }
    let result = tauri::async_runtime::spawn_blocking(move || {
        with_db(app.state::<Mutex<Connection>>(), |conn| {
            interview_audio::save(conn, id, &wav(&files), interrupted, &source)
        })
    })
    .await
    .map_err(|_| SAVE_FAILED.to_owned())
    .and_then(|result| result);
    if result.is_ok() {
        recordings.clear(sequence)?;
    } else {
        let _ = recordings.with_session(sequence, |session| {
            if let Operation::Capture { saving, .. } = &mut session.operation {
                *saving = false;
            }
            Ok(())
        });
    }
    result
}

async fn transcribe(
    app: AppHandle,
    recordings: &Recordings,
    sequence: u64,
    vacancy_id: i64,
    recording_id: i64,
    files: Arc<TempDir>,
    programs: (PathBuf, PathBuf),
) -> Result<String, String> {
    let input = wav(&files);
    let db_app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut file = fs::File::create(input).map_err(|_| RECORDING_FILES)?;
        with_db(db_app.state::<Mutex<Connection>>(), |conn| {
            interview_audio::copy_to(conn, vacancy_id, recording_id, &mut file)
        })
    })
    .await
    .map_err(|_| RECORDING_FILES)??;
    transcribe_file(
        &app,
        recordings,
        sequence,
        &files,
        programs,
        Duration::from_secs(7200),
    )
    .await
}

async fn transcribe_file(
    app: &AppHandle,
    recordings: &Recordings,
    sequence: u64,
    files: &TempDir,
    programs: (PathBuf, PathBuf),
    timeout: Duration,
) -> Result<String, String> {
    let wav_file = wav(files);
    let mut whisper_command = command(&programs.0);
    whisper::prepare_command(app, &programs.0, &mut whisper_command);
    let basename = files.path().join("transcript");
    let output = basename.with_extension("txt");
    recordings.with_session(sequence, |session| {
        session.child = Some(
            whisper_command
                .arg("-m")
                .arg(&programs.1)
                .arg("-f")
                .arg(wav_file)
                .args(["-l", "auto", "-otxt", "-of"])
                .arg(basename)
                .spawn()
                .map_err(|_| WHISPER_REQUIRED)?,
        );
        Ok(())
    })?;
    let status = wait_for_process(recordings, sequence, timeout, TRANSCRIBE_FAILED).await?;
    if !status.success() {
        return Err(TRANSCRIBE_FAILED.into());
    }
    let mut text = String::new();
    fs::File::open(output)
        .map_err(|_| TRANSCRIBE_FAILED)?
        .take(MAX_OUTPUT_BYTES + 1)
        .read_to_string(&mut text)
        .map_err(|_| TRANSCRIBE_FAILED)?;
    if text.len() as u64 > MAX_OUTPUT_BYTES {
        return Err(TRANSCRIBE_FAILED.into());
    }
    let text = text.trim();
    if text.is_empty() {
        return Err(NO_SPEECH.into());
    }
    Ok(text.to_owned())
}

#[tauri::command]
pub(crate) async fn interview_recording_transcribe(
    app: AppHandle,
    recordings: State<'_, Recordings>,
    id: i64,
    recording_id: i64,
) -> Result<String, String> {
    linux()?;
    let programs = whisper::configured_paths(&app)?;
    let (sequence, files) =
        recordings.open(id, Operation::Transcribing(recording_id), |_| Ok(None))?;
    let result = transcribe(
        app.clone(),
        &recordings,
        sequence,
        id,
        recording_id,
        files,
        programs,
    )
    .await;
    recordings.clear(sequence)?;
    let text = result?;
    if !with_db(app.state::<Mutex<Connection>>(), |conn| {
        interview_audio::contains(conn, id, recording_id)
    })? {
        return Err(AUDIO_REMOVED.into());
    }
    Ok(text)
}

#[tauri::command]
pub(crate) fn interview_recording_discard(
    recordings: State<'_, Recordings>,
    id: i64,
) -> Result<(), String> {
    linux()?;
    recordings.with_state(|state| {
        if let Some(session) = &state.session {
            if session.vacancy_id != id
                || !matches!(session.operation, Operation::Capture { saving: false, .. })
            {
                return Err(RECORDING_BUSY.into());
            }
            state.session = None;
        }
        Ok(())
    })
}

#[tauri::command]
pub(crate) async fn interview_recording_delete(
    app: AppHandle,
    id: i64,
    recording_id: i64,
) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        with_db(app.state::<Mutex<Connection>>(), |conn| {
            interview_audio::delete(conn, id, recording_id)
        })
    })
    .await
    .map_err(|_| RECORDING_STATE)?
}

#[tauri::command]
pub(crate) async fn interview_recording_export(
    window: WebviewWindow,
    id: i64,
    recording_id: i64,
) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let Some(path) = window
            .dialog()
            .file()
            .set_parent(&window)
            .add_filter("WAV", &["wav"])
            .set_file_name(format!("careerassist-{recording_id}.wav"))
            .blocking_save_file()
        else {
            return Ok(false);
        };
        let path = path.into_path().map_err(|_| EXPORT_FAILED)?;
        if !path
            .extension()
            .and_then(OsStr::to_str)
            .is_some_and(|ext| ext.eq_ignore_ascii_case("wav"))
        {
            return Err(
                "Выберите файл с расширением .wav. / Choose a file with the .wav extension.".into(),
            );
        }
        let mut temp = NamedTempFile::new_in(path.parent().ok_or(EXPORT_FAILED)?)
            .map_err(|_| EXPORT_FAILED)?;
        with_db(window.state::<Mutex<Connection>>(), |conn| {
            interview_audio::copy_to(conn, id, recording_id, temp.as_file_mut())
        })?;
        temp.as_file().sync_all().map_err(|_| EXPORT_FAILED)?;
        temp.persist(path).map_err(|_| EXPORT_FAILED)?;
        Ok(true)
    })
    .await
    .map_err(|_| EXPORT_FAILED)?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_uses_the_default_microphone_and_the_matching_output_monitor() {
        let listing = "41\tmicrophone\tPipeWire\n42\theadphones.monitor\tPipeWire\n43\tspeakers.monitor\tPipeWire";
        assert_eq!(
            resolve_sources("microphone\n", "headphones\n", listing).unwrap(),
            ("microphone".into(), "headphones.monitor".into())
        );
        assert!(resolve_sources("microphone", "absent", listing).is_err());
        assert!(resolve_sources("headphones.monitor", "headphones", listing).is_err());
        assert!(resolve_sources("absent", "headphones", listing).is_err());
    }

    #[test]
    fn a_close_request_keeps_the_temporary_wav_until_an_explicit_save_finishes() {
        let conn = crate::store::open(Path::new(":memory:")).unwrap();
        conn.execute(
            "INSERT INTO vacancy(title, company) VALUES ('Vacancy', 'Example')",
            [],
        )
        .unwrap();
        let recordings = Recordings::default();
        let (sequence, directory) = recordings
            .open(
                1,
                Operation::Capture {
                    source: Arc::new(interview_audio::capture_source(&conn, 1).unwrap()),
                    saving: true,
                    interrupted: false,
                },
                |_| Ok(None),
            )
            .unwrap();
        let file = wav(&directory);
        fs::write(&file, b"unfinished test recording").unwrap();
        drop(directory);
        assert!(!recordings.try_close());
        assert!(file.exists());

        recordings.clear(sequence).unwrap();
        assert!(!file.exists());
        assert!(recordings.try_close());
    }
}
