//! Microphone-only drafts share the call recorder's exclusive process slot.
//! Each resume appends PCM to a private file. Stopping FFmpeg on pause makes
//! sure the microphone is released and paused speech never enters the draft.
use super::{
    Db, FFMPEG_REQUIRED, NO_RECORDING, Operation, RECORDING_BUSY, RECORDING_FILES, Recordings,
    Session, command, pactl, transcribe_file, wait_for_process, wav, whisper, with_db,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Serialize;
use std::{fs, process::Stdio, sync::Arc, time::Duration};
use tauri::{AppHandle, State, WebviewWindow};
use tempfile::TempDir;
use tokio::{io::AsyncWriteExt, process::Child};

const MICROPHONE: &str = "Проверьте микрофон по умолчанию. / Check the default microphone.";
const EMPTY: &str = "Не удалось записать голос. Проверьте микрофон и повторите попытку. / No audio captured. Check your microphone and try again.";
const INVALID: &str = "Нужна голосовая запись WAV до 10 минут. / A WAV voice message of up to 10 minutes is required.";
const RATE: usize = 32_000; // bytes per second, signed 16-bit mono at 16 kHz
const MAX_PCM: usize = RATE * 600;
const HEADER: usize = 44;
const PCM_FILE: &str = "voice.pcm";

#[derive(PartialEq, Eq, Debug)]
pub(super) enum Voice {
    Starting,
    Recording,
    Stopping,
    Paused,
    Transcribing,
}

#[derive(Serialize)]
pub(crate) struct Draft {
    audio: String,
    seconds: u32,
    interrupted: bool,
    text: String,
    error: Option<String>,
}

impl Recordings {
    pub(crate) fn voice_active(&self) -> bool {
        self.with_state(|state| {
            Ok(state
                .session
                .as_ref()
                .is_some_and(|s| matches!(s.operation, Operation::Voice(_))))
        })
        .unwrap_or(true)
    }
}

pub(in crate::interview) fn header(pcm_len: usize) -> [u8; HEADER] {
    let mut bytes = *b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x80\x3e\0\0\x00\x7d\0\0\x02\0\x10\0data\0\0\0\0";
    bytes[4..8].copy_from_slice(&((pcm_len + 36) as u32).to_le_bytes());
    bytes[40..44].copy_from_slice(&(pcm_len as u32).to_le_bytes());
    bytes
}

pub(crate) fn decode_audio(audio: &str) -> Result<Vec<u8>, String> {
    if audio.len() > (HEADER + MAX_PCM).div_ceil(3) * 4 {
        return Err(INVALID.into());
    }
    let bytes = STANDARD.decode(audio).map_err(|_| INVALID)?;
    if bytes.len() <= HEADER
        || bytes.len() > HEADER + MAX_PCM
        || !bytes.len().is_multiple_of(2)
        || bytes[..HEADER] != header(bytes.len() - HEADER)
    {
        return Err(INVALID.into());
    }
    Ok(bytes)
}

fn microphone(source: &str, listing: &str) -> Result<String, String> {
    let source = source.trim();
    if source.is_empty()
        || source.ends_with(".monitor")
        || !listing
            .lines()
            .any(|line| line.split_whitespace().nth(1) == Some(source))
    {
        return Err(MICROPHONE.into());
    }
    Ok(source.into())
}

async fn default_microphone() -> Result<String, String> {
    if !cfg!(target_os = "linux") {
        return Err(
            "Голосовые сообщения доступны в Linux. / Voice messages are available on Linux.".into(),
        );
    }
    let (source, listing) = tokio::try_join!(
        pactl(&["get-default-source"]),
        pactl(&["list", "short", "sources"])
    )?;
    microphone(&source, &listing)
}

fn capture(files: &TempDir, mic: &str) -> Result<Child, String> {
    let output = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(files.path().join(PCM_FILE))
        .map_err(|_| RECORDING_FILES)?;
    let used = output.metadata().map_err(|_| RECORDING_FILES)?.len();
    if used >= MAX_PCM as u64 {
        return Err(INVALID.into());
    }
    let remaining = MAX_PCM as u64 - used;
    command("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-nostats", "-stdin"])
        .args(["-f", "pulse", "-i", mic, "-ac", "1", "-ar", "16000"])
        .args(["-c:a", "pcm_s16le", "-f", "s16le", "-flush_packets", "1"])
        .arg("-fs")
        .arg(remaining.to_string())
        .arg("-t")
        .arg(remaining.div_ceil(RATE as u64).to_string())
        .arg("pipe:1")
        .stdout(Stdio::from(output))
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|_| FFMPEG_REQUIRED.into())
}

async fn check_start(recordings: &Recordings, sequence: u64) -> Result<(), String> {
    tokio::time::sleep(Duration::from_millis(600)).await;
    recordings.with_session(sequence, |session| {
        let running = session
            .child
            .as_mut()
            .ok_or(NO_RECORDING)?
            .try_wait()
            .is_ok_and(|status| status.is_none_or(|s| s.success()));
        if !running {
            session.child = None;
            session.operation = Operation::Voice(Voice::Paused);
            return Err(EMPTY.into());
        }
        session.operation = Operation::Voice(Voice::Recording);
        Ok(())
    })
}

#[tauri::command]
pub(crate) async fn rehearsal_voice_start(
    db: Db<'_>,
    window: WebviewWindow,
    recordings: State<'_, Recordings>,
    id: i64,
) -> Result<(), String> {
    with_db(db, |conn| crate::store::job(conn, id).map(|_| ()))?;
    let (seq, _) = recordings.open(id, Operation::Voice(Voice::Starting), |_| Ok(None))?;
    // Reserve the slot before checking visibility, so closing the window cannot
    // start a background recording during device discovery.
    let result = async {
        if !window.is_visible().unwrap_or(false) {
            return Err(NO_RECORDING.into());
        }
        let mic = default_microphone().await?;
        recordings.with_session(seq, |session| {
            session.child = Some(capture(&session.files, &mic)?);
            Ok(())
        })?;
        check_start(&recordings, seq).await
    }
    .await;
    if result.is_err() {
        recordings.clear(seq)?;
    }
    result
}

fn voice(session: Option<&mut Session>, id: i64) -> Result<&mut Session, String> {
    session
        .filter(|s| s.vacancy_id == id && matches!(s.operation, Operation::Voice(_)))
        .ok_or_else(|| NO_RECORDING.into())
}

#[tauri::command]
pub(crate) async fn rehearsal_voice_resume(
    recordings: State<'_, Recordings>,
    id: i64,
) -> Result<(), String> {
    let mic = default_microphone().await?;
    let seq = recordings.with_state(|state| {
        let session = voice(state.session.as_mut(), id)?;
        if !matches!(session.operation, Operation::Voice(Voice::Paused)) {
            return Err(RECORDING_BUSY.into());
        }
        session.child = Some(capture(&session.files, &mic)?);
        session.operation = Operation::Voice(Voice::Starting);
        Ok(session.sequence)
    })?;
    check_start(&recordings, seq).await
}

#[tauri::command]
pub(crate) fn rehearsal_voice_running(
    recordings: State<'_, Recordings>,
    id: i64,
) -> Result<bool, String> {
    recordings.with_state(|state| {
        let session = voice(state.session.as_mut(), id)?;
        Ok(session
            .child
            .as_mut()
            .is_some_and(|child| matches!(child.try_wait(), Ok(None))))
    })
}

async fn stop_segment(
    recordings: &Recordings,
    id: i64,
    next: Voice,
) -> Result<(u64, Arc<TempDir>, bool), String> {
    let (seq, running, stdin) = recordings.with_state(|state| {
        let session = voice(state.session.as_mut(), id)?;
        if !matches!(
            session.operation,
            Operation::Voice(Voice::Recording | Voice::Paused)
        ) {
            return Err(RECORDING_BUSY.into());
        }
        session.operation = Operation::Voice(Voice::Stopping);
        Ok((
            session.sequence,
            session.child.is_some(),
            session.child.as_mut().and_then(|child| child.stdin.take()),
        ))
    })?;
    if let Some(mut stdin) = stdin {
        let _ = stdin.write_all(b"q\n").await;
    }
    // Keep partial PCM if a device vanished, and tell the user it was cut short.
    let interrupted = running
        && !wait_for_process(recordings, seq, Duration::from_secs(5), EMPTY)
            .await
            .is_ok_and(|status| status.success());
    recordings.with_session(seq, |session| {
        session.child = None;
        session.operation = Operation::Voice(next);
        Ok((seq, Arc::clone(&session.files), interrupted))
    })
}

#[tauri::command]
pub(crate) async fn rehearsal_voice_pause(
    recordings: State<'_, Recordings>,
    id: i64,
) -> Result<bool, String> {
    stop_segment(&recordings, id, Voice::Paused)
        .await
        .map(|(_, _, interrupted)| interrupted)
}

#[tauri::command]
pub(crate) fn rehearsal_voice_cancel(
    recordings: State<'_, Recordings>,
    id: i64,
) -> Result<(), String> {
    recordings.with_state(|state| {
        if state.session.is_some() {
            voice(state.session.as_mut(), id)?;
            state.session = None;
        }
        Ok(())
    })
}

async fn recognize(
    app: &AppHandle,
    recordings: &Recordings,
    seq: u64,
    files: &TempDir,
    audio: &[u8],
) -> Result<String, String> {
    let programs = whisper::configured_paths(app)?;
    tokio::fs::write(wav(files), audio)
        .await
        .map_err(|_| RECORDING_FILES)?;
    transcribe_file(
        app,
        recordings,
        seq,
        files,
        programs,
        Duration::from_secs(600),
    )
    .await
}

async fn read_audio(files: &TempDir) -> Result<Vec<u8>, String> {
    use tokio::io::AsyncReadExt;
    let mut audio = vec![0; HEADER];
    tokio::fs::File::open(files.path().join(PCM_FILE))
        .await
        .map_err(|_| EMPTY)?
        .take(MAX_PCM as u64)
        .read_to_end(&mut audio)
        .await
        .map_err(|_| EMPTY)?;
    audio.truncate(audio.len() & !1);
    let len = audio.len() - HEADER;
    if len == 0 {
        return Err(EMPTY.into());
    }
    audio[..HEADER].copy_from_slice(&header(len));
    Ok(audio)
}

#[tauri::command]
pub(crate) async fn rehearsal_voice_finish(
    app: AppHandle,
    recordings: State<'_, Recordings>,
    id: i64,
) -> Result<Draft, String> {
    let (seq, files, interrupted) = stop_segment(&recordings, id, Voice::Transcribing).await?;
    let result = async {
        let audio = read_audio(&files).await?;
        let (text, error) = match recognize(&app, &recordings, seq, &files, &audio).await {
            Ok(text) => (text, None),
            Err(error) => (String::new(), Some(error)),
        };
        recordings.with_session(seq, |_| Ok(()))?;
        Ok(Draft {
            interrupted,
            seconds: (audio.len() - HEADER).div_ceil(RATE) as u32,
            audio: STANDARD.encode(audio),
            text,
            error,
        })
    }
    .await;
    recordings.clear(seq)?;
    result
}

#[tauri::command]
pub(crate) async fn rehearsal_voice_transcribe(
    app: AppHandle,
    recordings: State<'_, Recordings>,
    audio: String,
) -> Result<String, String> {
    let audio = decode_audio(&audio)?;
    let (seq, files) = recordings.open(0, Operation::Voice(Voice::Transcribing), |_| Ok(None))?;
    let result = recognize(&app, &recordings, seq, &files, &audio).await;
    recordings.clear(seq)?;
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voice_does_not_require_a_sink_or_allow_its_monitor() {
        let listing = "8\tdefault-mic\tPipeWire\n9\toutput.monitor\tPipeWire";
        assert_eq!(microphone("default-mic\n", listing).unwrap(), "default-mic");
        assert!(microphone("output.monitor", listing).is_err());
        assert!(microphone("missing", listing).is_err());
        assert!(microphone("", listing).is_err());
    }

    #[test]
    fn untrusted_drafts_must_be_a_complete_mono_wav() {
        let mut sample = header(2).to_vec();
        sample.extend([1, 2]);
        assert_eq!(decode_audio(&STANDARD.encode(&sample)).unwrap(), sample);
        assert!(decode_audio("not audio").is_err());
        assert!(decode_audio(&STANDARD.encode(header(0))).is_err());
        for index in [0, 4, 8, 16, 20, 22, 24, 28, 32, 34, 36, 40] {
            let mut wrong = sample.clone();
            wrong[index] ^= 1;
            assert!(decode_audio(&STANDARD.encode(wrong)).is_err());
        }
        sample.extend([3, 4]);
        assert!(decode_audio(&STANDARD.encode(&sample)).is_err());
    }

    #[tokio::test]
    async fn voice_slot_is_exclusive_and_never_stops_another_vacancy_or_call() {
        let recordings = Recordings::default();
        let (seq, files) = recordings
            .open(1, Operation::Voice(Voice::Recording), |_| Ok(None))
            .unwrap();
        assert!(
            recordings
                .open(2, Operation::Transcribing(1), |_| Ok(None))
                .is_err()
        );
        assert!(recordings.voice_active());
        assert!(stop_segment(&recordings, 2, Voice::Paused).await.is_err());
        assert!(read_audio(&files).await.is_err());
        fs::write(files.path().join(PCM_FILE), [1, 2, 3, 4, 5]).unwrap();
        stop_segment(&recordings, 1, Voice::Paused).await.unwrap();
        stop_segment(&recordings, 1, Voice::Transcribing)
            .await
            .unwrap();
        let audio = read_audio(&files).await.unwrap();
        assert_eq!(&audio[HEADER..], &[1, 2, 3, 4]);
        assert_eq!(decode_audio(&STANDARD.encode(&audio)).unwrap(), audio);
        assert!(stop_segment(&recordings, 1, Voice::Paused).await.is_err());
        recordings.clear(seq).unwrap();
        assert!(!recordings.voice_active());
        recordings
            .open(1, Operation::Transcribing(1), |_| Ok(None))
            .unwrap();
        assert!(stop_segment(&recordings, 1, Voice::Paused).await.is_err());
        recordings.close();
        assert!(
            recordings
                .open(1, Operation::Voice(Voice::Starting), |_| Ok(None))
                .is_err()
        );
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn device_failure_is_reported_without_losing_the_recorded_part() {
        let recordings = Recordings::default();
        recordings
            .open(1, Operation::Voice(Voice::Recording), |files| {
                fs::write(files.path().join(PCM_FILE), [1, 2]).unwrap();
                Ok(Some(command("false").spawn().unwrap()))
            })
            .unwrap();
        let (_, files, interrupted) = stop_segment(&recordings, 1, Voice::Transcribing)
            .await
            .unwrap();
        assert!(interrupted);
        assert_eq!(&read_audio(&files).await.unwrap()[HEADER..], &[1, 2]);
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn pause_releases_the_process_and_resume_appends_pcm() {
        // Echo the stop signal as a single 16-bit sample, without touching a mic.
        fn echo(files: &TempDir) -> Result<Option<Child>, String> {
            let output = fs::OpenOptions::new()
                .append(true)
                .create(true)
                .open(files.path().join(PCM_FILE))
                .unwrap();
            Ok(Some(
                command("cat")
                    .stdin(Stdio::piped())
                    .stdout(output)
                    .spawn()
                    .unwrap(),
            ))
        }
        let recordings = Recordings::default();
        let (seq, files) = recordings
            .open(1, Operation::Voice(Voice::Starting), echo)
            .unwrap();
        check_start(&recordings, seq).await.unwrap();
        stop_segment(&recordings, 1, Voice::Paused).await.unwrap();
        recordings
            .with_session(seq, |session| {
                assert!(session.child.is_none());
                assert!(matches!(session.operation, Operation::Voice(Voice::Paused)));
                session.child = echo(&files)?;
                session.operation = Operation::Voice(Voice::Recording);
                Ok(())
            })
            .unwrap();
        stop_segment(&recordings, 1, Voice::Transcribing)
            .await
            .unwrap();
        assert_eq!(&read_audio(&files).await.unwrap()[HEADER..], b"q\nq\n");
    }
}
