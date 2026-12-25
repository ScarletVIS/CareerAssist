import {providerError} from "./ai-draft.mjs";
import {clock, createVoicePlayer, voiceLimit} from "./rehearsal-voice.mjs";

export function createDictation({id, lang, tr, element, action, invoke, isCurrent, supported, transcriberReady,
  openRecordingSettings, openTranscriptionSettings, onPending, onText, saveTake}) {
  const root = element("div", null, "interview-dictation");
  const toggle = action("", () => run(capturing ? "finish" : "start"), "dictation-toggle");
  const duration = element("span", null, "dictation-time");
  const cancel = action(tr("Отменить расшифровку", "Cancel transcription"), cancelTranscription);
  const retry = action("", () => run(transcript ? "save" : "transcribe"));
  const discard = action("", () => {
    if (operation || !audio) return;
    player.stop();
    audio = transcript = null;
    reset();
    sync();
  });
  const listen = action(tr("Прослушать запись", "Play dictation"), () => player.play(listen, () => audio));
  const recording = action(tr("Настроить микрофон", "Set up microphone"), openRecordingSettings);
  const whisper = action(tr("Настроить Whisper", "Set up Whisper"), openTranscriptionSettings);
  const status = element("small");
  status.id = "interview-dictation-status";
  status.setAttribute("role", "status");
  const error = element("small", null, "workspace-error");
  error.id = "interview-dictation-error";
  error.setAttribute("role", "alert");
  root.append(status, error, duration, toggle, cancel, listen, retry, discard, recording, whisper);

  const player = createVoicePlayer({tr, onError: message => { error.textContent = message; }});
  let stopping, retryStop;
  let disabled = false, closed = false, operation = "", pending = false;
  let capturing = false, interrupted = false, audio, transcript;
  let timer, started, nextCheck, polling = false;
  const current = () => !closed && isCurrent();
  const transcribing = () => operation === "transcribe" || operation === "finish";

  function sync(locked = disabled) {
    disabled = locked;
    const busy = Boolean(operation);
    const active = busy || capturing || Boolean(audio);
    root.hidden = !supported() && !active;
    toggle.hidden = Boolean(audio) || transcribing();
    toggle.disabled = disabled || busy || Boolean(audio);
    toggle.setAttribute("data-recording", String(capturing));
    toggle.textContent = capturing ? tr("Остановить запись ответа", "Stop recording answer") : tr("Записать ответ", "Record answer");
    toggle.setAttribute("aria-label", toggle.textContent);
    toggle.title = capturing ? tr("Остановить и сохранить с расшифровкой", "Stop and save with transcript")
      : tr("Записать ответ и сохранить на устройстве", "Record and save the answer on this device");
    duration.hidden = !capturing || busy;
    cancel.hidden = !transcribing();
    cancel.disabled = Boolean(stopping);
    listen.hidden = retry.hidden = discard.hidden = !audio || busy;
    retry.textContent = transcript ? tr("Повторить сохранение", "Retry saving") : tr("Повторить расшифровку", "Retry dictation");
    discard.textContent = transcript ? tr("Оставить только текст", "Keep text only") : tr("Удалить фрагмент", "Discard clip");
    for (const control of [listen, retry, discard, recording, whisper]) control.disabled = busy || disabled;
    if (active !== pending) {
      pending = active;
      onPending(active);
    }
  }

  function reset() {
    if (operation || capturing || audio) return;
    recording.hidden = whisper.hidden = true;
    status.textContent = error.textContent = "";
  }

  function tick() {
    if (!current() || !capturing || operation) return;
    const now = Date.now();
    const seconds = Math.floor((now - started) / 1000);
    duration.textContent = clock(Math.min(seconds, voiceLimit)) + " / " + clock(voiceLimit);
    if (seconds >= voiceLimit) return void run("finish");
    if (polling || now < nextCheck) return;
    nextCheck = now + 2000;
    const segment = started;
    polling = true;
    invoke("rehearsal_voice_running", {id}).then(running => {
      if (!running && capturing && segment === started) return run("finish");
    }).catch(() => {
      // A status check can fail while the microphone is still recording.
    }).finally(() => { polling = false; });
  }

  async function persist() {
    operation = "save";
    status.textContent = tr("Сохраняем запись…", "Saving recording…");
    sync();
    await saveTake({audio, transcript});
    audio = transcript = null;
    status.textContent = interrupted
      ? tr("Запись прервалась. Фрагмент сохранён.", "Recording interrupted. The clip was saved.")
      : tr("Запись сохранена", "Recording saved");
  }

  function cancelTranscription() {
    if (stopping || !transcribing() || !current()) return;
    // Retry opens a temporary voice session with vacancy ID 0. Wait for both IPC
    // calls to settle so a late cancellation cannot stop the next dictation.
    const session = operation === "transcribe" ? 0 : id;
    const stop = () => invoke("rehearsal_voice_cancel", {id: session}).then(() => {
      // A retry may still be decoding audio before it acquires the recorder.
      if (session === 0 && current()) retryStop = setTimeout(() => { stopping = stop(); }, 500);
      return true;
    }, cause => {
      stopping = null;
      if (current()) {
        error.textContent = providerError(cause, lang);
        sync();
      }
      return false;
    });
    stopping = stop();
    sync();
    return stopping;
  }

  async function run(command) {
    if (!current() || disabled || operation) return;
    if (command === "start") {
      if (capturing || audio || !supported()) return;
      reset();
      if (!transcriberReady()) {
        error.textContent = tr("Для диктовки нужен локальный Whisper.", "Dictation requires local Whisper.");
        whisper.hidden = !openTranscriptionSettings;
        return;
      }
    } else if (command === "finish" ? !capturing : !audio) return;
    player.stop();
    error.textContent = "";
    operation = command;
    status.textContent = command === "start" ? tr("Подключаем микрофон…", "Connecting microphone…")
      : tr("Расшифровываем на устройстве…", "Transcribing locally…");
    sync();
    try {
      if (command === "save") return await persist();
      const result = await invoke("rehearsal_voice_" + command, command === "transcribe" ? {audio} : {id});
      if (stopping && await stopping) return;
      if (!current()) {
        if (command === "start") await invoke("rehearsal_voice_cancel", {id});
        return;
      }
      status.textContent = "";
      if (command === "start") {
        capturing = true;
        started = Date.now();
        nextCheck = started + 2000;
        timer = setInterval(tick, 250);
        timer.unref?.();
        return;
      }
      if (command === "finish") {
        audio = result.audio;
        interrupted = Boolean(result.interrupted);
        if (result.error) throw result.error;
      }
      transcript = (command === "finish" ? result.text : result)?.trim();
      if (!transcript) throw new Error(tr("Речь не распознана. Проверьте запись и повторите расшифровку.",
        "No speech detected. Check the recording and retry transcription."));
      // A storage retry must never append the transcript a second time.
      onText(transcript);
      await persist();
    } catch (cause) {
      if (!current()) return;
      status.textContent = "";
      error.textContent = (operation === "save" ? tr("Запись не сохранена. ", "Recording not saved. ") : "") + providerError(cause, lang);
      if (command === "start") recording.hidden = !openRecordingSettings;
    } finally {
      if (stopping && await stopping) {
        audio = transcript = null;
        status.textContent = error.textContent = "";
      }
      clearTimeout(retryStop);
      stopping = null;
      if (command === "finish") {
        clearInterval(timer);
        capturing = false;
      }
      operation = "";
      if (current()) {
        sync();
        if (command === "start") tick();
      }
    }
  }

  function close() {
    if (closed) return;
    closed = true;
    player.stop();
    clearTimeout(retryStop);
    clearInterval(timer);
    audio = transcript = null;
    if (capturing && !operation) void invoke("rehearsal_voice_cancel", {id}).catch(() => {});
  }

  reset();
  sync();
  return {root, sync, reset, close};
}
