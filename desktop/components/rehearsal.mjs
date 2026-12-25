import {providerError, providerNames} from "./ai-draft.mjs";
import {createRehearsalView} from "./rehearsal-view.mjs";
import {createVoicePlayer, clock, joinVoice, voiceLimit} from "./rehearsal-voice.mjs";

export function createRehearsal({id, lang, tr, element, action, invoke, options, isCurrent,
  onState, openSettings, openRecordingSettings, openTranscriptionSettings, supported, transcriberReady}) {
  const view = createRehearsalView({tr, lang, element, action, onAction});
  const modes = new Map([
    ["hr", tr("HR-скрининг", "HR screening")],
    ["technical", tr("Техническое интервью", "Technical interview")],
    ["strict", tr("Строгое интервью", "Strict interview")],
    ["free", tr("Свободная подготовка", "Free practice")],
    ["debrief", tr("После собеседования", "Interview debrief")],
  ]);
  const drafts = new Map();
  let sessions = [], session = null, loaded = false, busy = false, recording = false, paused = false;
  let checking = false, lastCheck = 0, interrupted = false;
  let timer, elapsed = 0, since = 0, voice, mode = "hr";
  const status = element("p", null, "rehearsal-status");
  status.setAttribute("role", "status");
  const error = element("p", null, "workspace-error");
  error.setAttribute("role", "alert");
  const player = createVoicePlayer({tr, onError: message => { error.textContent = message; }});
  const compose = element("div", null, "rehearsal-compose");
  const setup = element("div", null, "rehearsal-setup");
  const choices = element("div", null, "rehearsal-choices");
  const modeButtons = [];
  const title = element("input");
  title.placeholder = tr("Название диалога (необязательно)", "Chat title (optional)");
  title.setAttribute("aria-label", title.placeholder);
  title.maxLength = 100;
  title.oninput = sync;
  const hint = element("p");
  for (const [key, label] of modes) {
    const button = action(label, () => { changeMode(key); sync(); });
    modeButtons.push(button);
    choices.append(button);
  }
  function changeMode(key) {
    mode = key;
    modeButtons.forEach((button, i) => button.setAttribute("aria-pressed", String([...modes.keys()][i] === key)));
    hint.textContent = {
      hr: tr("Пройдите скрининг с вопросами по вакансии и разбором каждого ответа.", "Practice vacancy-specific questions with feedback after each answer."),
      technical: tr("Разберите задачи по стеку вакансии и объясните свои решения.", "Work through technical questions and explain your decisions."),
      strict: tr("Отвечайте без подсказок. Запросите общий разбор в конце.", "Answer without hints. Ask for a review at the end."),
      free: tr("Задайте свой вопрос или выберите тему для подготовки.", "Ask a question or choose a topic to practice."),
      debrief: tr("Расскажите, что спросили на встрече, и подготовьтесь к следующему этапу.", "Discuss questions from your interview and prepare for the next round."),
    }[key];
  }
  changeMode(mode);
  const start = action(tr("Начать репетицию", "Start rehearsal"), () => submit(), "primary");
  setup.append(element("h3", tr("Что будем тренировать?", "What would you like to practice?")), choices, hint, title, start);

  const quick = element("div", null, "rehearsal-quick");
  const help = action(tr("Не знаю, помоги", "I need help"), () => submit(help.textContent));
  const retry = action(tr("Попробую ещё раз", "Try again"), () => submit(tr("Повтори вопрос, я попробую ещё раз.", "Repeat the question. I'll try again.")));
  const next = action(tr("Дальше", "Next"), () => submit(tr("Задай следующий вопрос.", "Ask the next question.")));
  const finish = action(tr("Итоговый разбор", "Final review"), () => submit(finish.textContent, true));
  quick.append(help, retry, next, finish);

  const entry = element("div", null, "rehearsal-entry");
  const input = element("textarea");
  input.rows = 2;
  input.placeholder = tr("Ответьте или задайте свой вопрос…", "Answer or ask a question…");
  input.setAttribute("aria-label", input.placeholder);
  input.oninput = sync;
  input.onkeydown = event => {
    if (event.key === "Enter" && !event.isComposing && !event.shiftKey) {
      event.preventDefault();
      if (!send.disabled) void submit();
    }
  };
  const actions = element("div", null, "rehearsal-row");
  const context = element("label", null, "rehearsal-profile");
  const profile = element("input");
  profile.type = "checkbox";
  context.append(profile, element("span", tr("Профиль и опыт", "Profile and experience")));
  const mic = action(tr("Записать", "Record"), () => capture("start"), "rehearsal-mic");
  mic.title = tr("Только микрофон, до 10 минут", "Microphone only, up to 10 minutes");
  const send = action(tr("Отправить", "Send"), () => submit(), "primary");
  actions.append(context, mic, send);

  const preview = element("div", null, "rehearsal-row rehearsal-preview");
  const listen = action(tr("Слушать", "Play"), () => player.play(listen, () => voice.audio));
  const duration = element("small");
  const transcribe = action(tr("Расшифровать повторно", "Retry transcription"), retryTranscript);
  const detach = action(tr("Убрать аудио", "Remove audio"), () => {
    player.stop();
    voice = null;
    whisper.hidden = true;
    error.textContent = "";
    sync();
  });
  preview.append(listen, duration, transcribe, detach);
  entry.append(preview, input, actions);
  const live = element("div", null, "rehearsal-row rehearsal-live");
  const time = element("strong");
  const pause = action("", () => capture(paused ? "resume" : "pause"));
  const done = action(tr("Готово", "Done"), () => capture("finish"), "primary");
  const cancel = action(tr("Отменить запись", "Cancel recording"), () => capture("cancel"));
  live.append(time, pause, done, cancel);
  const info = element("small");
  const settings = action(tr("Открыть настройки ИИ", "Open AI settings"), openSettings);
  const audioSettings = action(tr("Настроить микрофон", "Recording settings"), openRecordingSettings);
  const manual = element("small", tr("Без Whisper текст голосового нужно ввести вручную.", "Without Whisper, type the transcript yourself."));
  const whisper = action(tr("Настроить Whisper", "Set up Whisper"), openTranscriptionSettings);
  const reload = action(tr("Загрузить историю", "Load history"), load);
  audioSettings.hidden = whisper.hidden = true;
  compose.append(quick, status, error, reload, audioSettings, manual, whisper, live, entry, info, settings);
  view.footer.append(compose);

  const dialog = element("dialog", null, "rehearsal-confirm");
  const warning = element("h2", tr("Удалить репетицию?", "Delete this rehearsal?"));
  warning.id = "rehearsal-delete-title";
  dialog.setAttribute("aria-labelledby", warning.id);
  const keep = action(tr("Отмена", "Cancel"), () => dialog.close());
  const confirm = action(tr("Удалить", "Delete"), remove);
  const confirmation = element("div", null, "actions");
  confirmation.append(keep, confirm);
  dialog.append(warning, element("p", tr("Переписка, голосовые и карта ответов этого диалога будут удалены.",
    "This chat, its voice messages and answer map will be deleted.")), confirmation);
  view.root.append(dialog);

  function flags() {
    return {busy: busy || recording, canPractice: !input.value.trim() && !voice};
  }

  function sync() {
    const configured = options();
    const {busy: locked, canPractice} = flags();
    const tooLong = [...input.value].length > 16000;
    const draftKey = session?.id ?? null;
    if (canPractice && (session || !title.value.trim())) drafts.delete(draftKey);
    else drafts.set(draftKey, {text: input.value, voice, title: title.value, mode});
    view.sync({...flags(), canPractice: canPractice && Boolean(configured), offline: !configured});
    manual.hidden = !loaded || !supported() || transcriberReady() || recording || Boolean(voice) || !configured;
    whisper.hidden = manual.hidden || !openTranscriptionSettings || !canPractice;
    input.disabled = !configured;
    setup.inert = locked;
    start.disabled = locked || !loaded || !configured;
    start.hidden = !canPractice;
    reload.hidden = loaded || busy;
    input.readOnly = locked;
    input.setAttribute("aria-invalid", String(tooLong));
    send.disabled = locked || !loaded || !configured || tooLong || !input.value.trim();
    profile.disabled = locked;
    settings.hidden = Boolean(configured);
    settings.disabled = locked;
    mic.hidden = !supported();
    mic.disabled = locked || !loaded || !configured || voice?.seconds >= voiceLimit || Boolean(voice?.retry);
    mic.textContent = voice ? tr("Договорить", "Continue recording") : tr("Записать", "Record");
    live.hidden = !recording;
    entry.hidden = recording || !loaded;
    pause.textContent = paused ? tr("Продолжить", "Resume") : tr("Пауза", "Pause");
    for (const button of [pause, done, cancel, listen, detach, transcribe, audioSettings, whisper]) button.disabled = busy;
    preview.hidden = !voice;
    if (voice) duration.textContent = clock(voice.seconds) + tr(" · Проверьте текст", " · Check the text");
    transcribe.hidden = !voice?.retry;
    quick.hidden = !session || locked || !canPractice || !configured;
    help.hidden = session?.mode === "strict";
    const provider = providerNames[configured?.provider];
    info.textContent = tooLong ? tr("Сократите текст до 16 000 символов.", "Shorten your message to 16,000 characters.")
      : !configured ? tr("Подключите ИИ для репетиции.", "Connect AI to rehearse.")
      : tr(`${provider} получит вакансию и текст диалога. Аудио остаётся на устройстве.`,
        `${provider} receives the vacancy and chat text. Audio stays on this device.`);
    onState({busy, recording, draft: drafts.size > 0});
  }

  function render() {
    view.render({sessions: sessions.map(s => ({...s, draft: drafts.has(s.id)})), session, ...flags()});
    if (!session && loaded) view.body.append(setup);
    sync();
  }

  function select(next) {
    session = next;
    const draft = drafts.get(next?.id ?? null);
    input.value = draft?.text ?? "";
    voice = draft?.voice;
    title.value = draft?.title ?? "";
    profile.checked = false;
    audioSettings.hidden = whisper.hidden = true;
    if (!next) changeMode(draft?.mode ?? "hr");
    render();
  }

  async function run(message, work) {
    if (!isCurrent() || busy) return;
    busy = true;
    player.stop();
    status.textContent = message;
    error.textContent = "";
    sync();
    try {
      await work();
    } catch (cause) {
      if (isCurrent()) error.textContent = providerError(cause, lang);
    } finally {
      busy = false;
      if (isCurrent()) {
        status.textContent = "";
        sync();
      }
    }
  }

  async function load() {
    if (loaded) return;
    await run(tr("Открываем историю…", "Loading history…"), async () => {
      sessions = await invoke("rehearsal_list", {id});
      const latest = sessions.length ? await invoke("rehearsal_get", {id, sessionId: sessions[0].id}) : null;
      loaded = true;
      select(latest);
    });
  }

  function submit(text = input.value.trim(), finish = false) {
    const configured = options();
    if (busy || recording || !configured || !loaded || (session && !text)) return;
    const message = {id, sessionId: session?.id, revision: session?.revision, mode: session?.mode ?? mode,
      title: session?.title ?? (title.value.trim() || modes.get(mode)), text, finish, audio: voice?.audio,
      includeProfile: profile.checked, ...configured, language: lang};
    return run(tr("ИИ готовит ответ…", "Waiting for AI…"), async () => {
      const next = await invoke("rehearsal_send", {message});
      drafts.delete(session?.id ?? null);
      session = next;
      const {id: key, mode, title, updatedAt, turns} = next;
      sessions = [{id: key, mode, title, updatedAt, count: turns.length}, ...sessions.filter(item => item.id !== key)];
      input.value = "";
      voice = null;
      whisper.hidden = audioSettings.hidden = true;
      render();
      input.focus();
    });
  }

  function remove() {
    dialog.close();
    return run(tr("Удаляем…", "Deleting…"), async () => {
      await invoke("rehearsal_delete", {id, sessionId: session.id, revision: session.revision});
      drafts.delete(session.id);
      sessions = sessions.filter(item => item.id !== session.id);
      select(null);
    });
  }

  function onAction(name, value) {
    if (busy || recording) return;
    if (name === "play") return player.play(value.button, () => invoke("rehearsal_audio", {id, sessionId: session.id, index: value.index}));
    player.stop();
    if (name === "new") {
      error.textContent = "";
      select(null);
      title.focus();
    } else if (name === "select") {
      return run(tr("Открываем диалог…", "Opening chat…"), async () => {
        select(await invoke("rehearsal_get", {id, sessionId: value}));
      });
    } else if (name === "delete") {
      dialog.showModal();
      keep.focus();
    } else if (name === "bookmark") {
      return run("", async () => {
        session = await invoke("rehearsal_bookmark", {id, sessionId: session.id, revision: session.revision,
          index: value, saved: !session.turns[value].saved});
        render();
      });
    } else if (flags().canPractice) {
      const card = session.turns[value].reply.card;
      if (name === "practice") return submit(tr("Задай мне снова этот вопрос. ", "Ask me this question again. ") + card.question);
      if (name === "short") return submit(tr("Как ответить короче? ", "How can I shorten this answer? ") + card.brief);
    }
  }

  function tick() {
    const seconds = (voice?.seconds ?? 0) + Math.floor((elapsed + (paused ? 0 : Date.now() - since)) / 1000);
    time.textContent = clock(Math.min(seconds, voiceLimit)) + " / 10:00";
    if (busy || !recording || paused) return;
    if (seconds >= voiceLimit) return void capture("finish");
    if (!checking && Date.now() - lastCheck >= 2000) {
      const segment = since;
      lastCheck = Date.now();
      checking = true;
      invoke("rehearsal_voice_running", {id}).then(running => {
        if (!running && recording && !busy && !paused && since === segment) void capture("finish");
      }).catch(() => { /* Stop and cancel remain available after a transient status error. */ })
        .finally(() => { checking = false; });
    }
  }

  function capture(command) {
    if (busy || (command === "start") === recording) return;
    const progress = command === "finish" ? tr("Расшифровываем на устройстве…", "Transcribing locally…") : "";
    return run(progress, async () => {
      audioSettings.hidden = true;
      try {
        const result = await invoke("rehearsal_voice_" + command, {id});
        if (command === "finish") {
          const retry = result.error && transcriberReady() ? result.audio : null;
          voice = {...joinVoice(voice, result), retry};
          input.value = [input.value.trimEnd(), result.text].filter(Boolean).join("\n");
          if (result.error) {
            error.textContent = providerError(result.error, lang) + (retry
              ? tr(" Введите текст вручную или повторите расшифровку.", " Type the text or retry transcription.")
              : tr(" Введите текст вручную.", " Type the text manually."));
          } else if (voice.clipped) {
            error.textContent = tr("Сохранены первые 10 минут записи.", "Only the first 10 minutes of audio were kept.");
          }
          if (interrupted || result.interrupted) error.textContent = tr(
            "Запись прервалась. Проверьте сохранённый фрагмент. ", "Recording was interrupted. Check the captured audio. ") + error.textContent;
        } else if (command === "start") {
          interrupted = false;
          recording = true;
          paused = false;
          elapsed = 0;
          lastCheck = since = Date.now();
          tick();
          timer = setInterval(tick, 250);
          timer.unref?.();
        } else if (command === "pause") {
          interrupted ||= Boolean(result);
          if (result) error.textContent = tr("Запись прервалась. Можно продолжить.", "Recording was interrupted. You can resume.");
          elapsed += Date.now() - since;
          paused = true;
        } else if (command === "resume") {
          paused = false;
          lastCheck = since = Date.now();
        }
      } catch (cause) {
        if (command === "start") audioSettings.hidden = !openRecordingSettings;
        throw cause;
      } finally {
        if (command === "finish" || command === "cancel") {
          clearInterval(timer);
          recording = paused = false;
          sync();
          input.focus();
        }
      }
    });
  }

  function retryTranscript() {
    return run(tr("Расшифровываем на устройстве…", "Transcribing locally…"), async () => {
      const text = await invoke("rehearsal_voice_transcribe", {audio: voice.retry});
      input.value = [input.value.trimEnd(), text].filter(Boolean).join("\n");
      voice.retry = null;
    });
  }

  function close() {
    player.stop();
    view.close();
    if (dialog.open) dialog.close();
  }

  return {root: view.root, load, close, sync};
}
