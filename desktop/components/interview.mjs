import {vacancyContext} from "./vacancy-navigation.mjs";
import {createEditorView} from "./interview-editor.mjs";
import {createAnswerTakes} from "./interview-takes.mjs";
import {createDictation} from "./interview-dictation.mjs";
import {createRehearsal} from "./rehearsal.mjs";
import {createAnswerReview, createDiscussion} from "./interview-review.mjs";
import {providerError, providerNames} from "./ai-draft.mjs";
import {vacancyAnalysisOptions} from "./vacancy-analysis.mjs";

const answerLimit = 6000;
const detailLimit = 2000;
const transcriptLimit = 100_000;
const length = value => [...value].length;

export function createInterviewGeneration({invoke, makeChannel, onComplete}) {
  const tasks = new Map();

  function start(args, {vacancyTitle, company}) {
    const {id} = args;
    const existing = tasks.get(id);
    if (existing) return existing;

    const task = {phase: "starting", kind: args.kind, topics: args.topics, onProgress: null};
    tasks.set(id, task);
    async function generate() {
      const onProgress = makeChannel();
      onProgress.onmessage = phase => {
        if (tasks.get(id) !== task || !task.phase) return;
        task.phase = phase;
        task.onProgress?.(phase);
      };
      return invoke("interview_generate", {...args, onProgress});
    }
    function finish(failed, value) {
      task.phase = null;
      if (tasks.get(id) === task) onComplete?.({id, kind: task.kind, failed, vacancyTitle, company});
      return {failed, value};
    }
    task.promise = generate().then(value => finish(false, value), error => finish(true, error));
    return task;
  }

  return {
    start,
    get: id => tasks.get(id),
    consume(id, task) {
      if (tasks.get(id) !== task) return false;
      return tasks.delete(id);
    },
    clear() { tasks.clear(); },
  };
}

function element(tag, value, className) {
  const node = document.createElement(tag);
  if (value != null) node.textContent = value;
  if (className) node.className = className;
  return node;
}

function action(value, run, className) {
  const node = element("button", value, className);
  node.type = "button";
  node.onclick = run;
  return node;
}

function textField(labelText, rows) {
  const label = element("label", labelText);
  const input = element("textarea");
  input.rows = rows;
  label.append(input);
  return {label, input};
}

function createScreeningRecorder({id, lang, tr, invoke, isCurrent, interviewBusy, openSettings, openRecordingSettings,
  onPending, onTranscript, onRecordingSaved, onTranscriptionComplete}) {
  const section = element("section", null, "interview-recording");
  const heading = element("h4", tr("Запись звонка", "Record the call"));
  heading.id = "interview-recording-heading";
  section.setAttribute("aria-labelledby", heading.id);
  const help = element("small");
  help.id = "interview-recording-help";
  const setup = element("small", tr(
    "Запись можно сохранить сейчас, а Whisper настроить перед расшифровкой.",
    "Save an audio recording now and set up Whisper before transcribing it."
  ));
  setup.id = "interview-recording-setup";
  const status = element("p", null, "interview-status");
  status.id = "interview-recording-status";
  status.setAttribute("role", "status");
  const error = element("p", null, "workspace-error");
  error.id = "interview-recording-error";
  error.setAttribute("role", "alert");

  const actions = element("div", null, "actions");
  const settings = action(tr("Настроить расшифровку", "Set up transcription"), () => openSettings?.());
  settings.setAttribute("aria-describedby", setup.id);
  const start = action(tr("Начать запись", "Start recording"), startRecording);
  start.setAttribute("aria-describedby", help.id);
  const recordingSettings = action(tr("Настроить запись", "Set up recording"), () => openRecordingSettings?.());
  recordingSettings.setAttribute("aria-describedby", error.id);
  const stop = action("", stopRecording, "primary");
  const discard = action(tr("Удалить текущую запись", "Discard current recording"), () => askDelete(null));
  actions.append(settings, start, recordingSettings, stop, discard);
  const retry = action(tr("Повторить проверку записи", "Retry recording setup check"), load);

  const list = element("ul", null, "interview-recording-list");
  list.setAttribute("aria-label", tr("Сохранённые аудиозаписи", "Saved audio recordings"));

  const dialog = element("dialog", null, "interview-recording-discard");
  const question = element("h2", tr("Удалить аудиозапись?", "Delete the recording?"));
  question.id = "interview-recording-discard-heading";
  dialog.setAttribute("aria-labelledby", question.id);
  const warning = element("p", tr("Аудиозапись будет удалена из отклика.", "The audio recording will be removed from the application."));
  warning.id = "interview-recording-discard-warning";
  dialog.setAttribute("aria-describedby", warning.id);
  const keep = action(tr("Оставить запись", "Keep recording"), () => dialog.close());
  const confirm = action(tr("Удалить аудиозапись", "Delete audio recording"), removeRecording);
  const confirmation = element("footer", null, "actions");
  confirmation.append(keep, confirm);
  dialog.append(question, warning, confirmation);
  section.append(heading, help, setup, actions, status, error, retry, list, dialog);

  const dateFormatter = new Intl.DateTimeFormat(lang, {dateStyle: "medium", timeStyle: "short"});
  const phaseStatus = {
    recording: tr("Идёт запись", "Recording in progress"),
    ready: tr("Запись завершена. Сохраните её в отклике.", "Recording finished. Save it to the application."),
    transcribing: tr("Расшифровываем запись…", "Transcribing the recording…"),
  };
  const operationStatus = {
    start: tr("Подключаем источники звука…", "Connecting audio sources…"),
    save: tr("Сохраняем запись…", "Saving the recording…"),
    transcribe: phaseStatus.transcribing,
    delete: tr("Удаляем запись…", "Deleting the recording…"),
  };
  let state, operation = "", pending = false, timer, generation = 0;
  let loadFailed = false, startFailed = false, message = "", deleteTarget, rowActions = [];
  const phase = () => state?.phase ?? "idle";
  const recordings = () => state?.recordings ?? [];

  function showState(next) {
    const previous = recordings();
    state = next;
    const items = recordings();
    if (items === previous) return;
    rowActions = [];
    list.replaceChildren(...items.map(recording => {
      const row = element("li", null, "interview-recording-row");
      const date = new Date(recording.createdAt * 1000);
      const when = dateFormatter.format(date);
      const time = element("time", when);
      time.id = `interview-recording-date-${recording.id}`;
      time.dateTime = date.toISOString();
      const info = element("div", null, "interview-recording-info");
      info.append(time);
      if (recording.interrupted) info.append(element("small", tr("Запись прервана", "Recording interrupted")));

      const transcribe = action(tr("Расшифровать", "Transcribe"), () => {
        if (!transcribe.disabled) return transcribeRecording(recording.id);
      });
      const exportFile = action(tr("Сохранить WAV…", "Save WAV…"), () => {
        if (!exportFile.disabled) return exportRecording(recording.id);
      });
      const remove = action(tr("Удалить", "Delete"), () => {
        if (!remove.disabled) askDelete(recording.id);
      });
      transcribe.setAttribute("aria-describedby", state.transcriberReady ? time.id : `${time.id} ${setup.id}`);
      exportFile.setAttribute("aria-describedby", time.id);
      remove.setAttribute("aria-describedby", time.id);
      const controls = element("div", null, "actions");
      controls.append(transcribe, exportFile, remove);
      row.append(info, controls);
      rowActions.push({transcribe, exportFile, remove});
      return row;
    }));
  }

  function sync() {
    const progress = Boolean(operation);
    const disabled = progress || interviewBusy();
    const current = phase();
    const idle = current === "idle";
    const capturing = current === "recording";
    const ready = current === "ready";
    const supported = Boolean(state?.supported);
    const needsSetup = supported && idle && !state.transcriberReady;
    actions.hidden = !supported;
    settings.hidden = !needsSetup || !openSettings;
    settings.disabled = disabled;
    setup.hidden = !needsSetup;
    start.hidden = !idle;
    start.disabled = disabled || !supported;
    recordingSettings.hidden = !startFailed || !idle || !supported || !openRecordingSettings;
    recordingSettings.disabled = disabled;
    stop.hidden = !capturing && !ready;
    stop.disabled = disabled || stop.hidden;
    stop.textContent = ready ? tr("Сохранить запись", "Save recording")
      : tr("Остановить и сохранить запись", "Stop and save recording");
    discard.hidden = !capturing && !ready;
    discard.disabled = disabled;
    retry.hidden = !loadFailed;
    retry.disabled = disabled;
    list.hidden = !recordings().length;
    for (const {transcribe, exportFile, remove} of rowActions) {
      transcribe.disabled = disabled || !idle || !state.transcriberReady;
      exportFile.disabled = disabled || !idle;
      remove.disabled = disabled || !idle;
    }
    help.textContent = supported ? tr(
      "Записываются микрофон и весь звук устройства вывода по умолчанию. Предупредите участников звонка перед началом записи.",
      "The microphone and all audio from the default output are recorded. Tell the other participants before starting."
    ) : state ? tr("Автоматическая запись звонка доступна на Linux.", "Automatic call recording is available on Linux.") : "";
    status.className = capturing && !progress ? "interview-status interview-recording-live" : "interview-status";
    const availability = !state && !loadFailed ? tr("Проверяем доступность записи…", "Checking recording availability…") : "";
    const currentStatus = ready && state.interrupted ? tr(
      "Запись прервалась. Можно сохранить получившийся фрагмент.",
      "Recording was interrupted. You can save the captured portion."
    ) : phaseStatus[current];
    status.textContent = operationStatus[operation] ?? currentStatus ?? (availability || message);
  }

  function refresh() {
    sync();
    const nextPending = Boolean(operation) || phase() !== "idle";
    if (pending !== nextPending) {
      pending = nextPending;
      onPending(pending);
    }
    clearTimeout(timer);
    if (!operation && (phase() === "recording" || phase() === "transcribing")) {
      timer = setTimeout(checkActive, 2000);
      timer.unref?.();
    }
  }

  async function readState() {
    const at = generation;
    const next = await invoke("interview_recording_get", {id});
    if (isCurrent() && at === generation) showState(next);
  }

  async function checkActive() {
    if (!isCurrent() || operation) return;
    const at = generation;
    const prior = phase();
    try {
      await readState();
    } catch {
      // Keep showing the last known phase while the native state is temporarily unavailable.
    }
    if (!isCurrent() || at !== generation) return;
    if (prior === "recording" && phase() === "idle") {
      error.textContent = tr("Запись остановилась. Аудио недоступно.", "Recording stopped. No audio is available.");
    }
    refresh();
  }

  async function load() {
    loadFailed = false;
    error.textContent = "";
    refresh();
    try {
      await readState();
    } catch (cause) {
      if (!isCurrent()) return;
      loadFailed = true;
      error.textContent = providerError(cause, lang);
    }
    if (isCurrent()) refresh();
  }

  async function run(name, work) {
    if (operation || interviewBusy() || !isCurrent()) return;
    generation++;
    operation = name;
    startFailed = false;
    message = "";
    error.textContent = "";
    refresh();
    try {
      await work();
    } catch (cause) {
      if (!isCurrent()) return;
      startFailed = name === "start";
      error.textContent = providerError(cause, lang);
      await readState().catch(() => {});
    } finally {
      operation = "";
      if (isCurrent()) refresh();
    }
  }

  function startRecording() {
    if (start.disabled || start.hidden) return;
    return run("start", async () => {
      await invoke("interview_recording_start", {id});
      if (isCurrent()) showState({...state, phase: "recording"});
    });
  }

  function stopRecording() {
    if (stop.disabled || stop.hidden) return;
    return run("save", async () => {
      const saved = await invoke("interview_recording_stop", {id});
      if (!isCurrent()) return;
      showState({...state, phase: "idle", interrupted: false, recordings: [saved, ...recordings()]});
      message = tr("Аудиозапись сохранена в отклике.", "Recording saved to the application.");
      onRecordingSaved();
    });
  }

  function transcribeRecording(recordingId) {
    return run("transcribe", async () => {
      let result;
      try {
        result = await invoke("interview_recording_transcribe", {id, recordingId});
      } catch (cause) {
        onTranscriptionComplete(false);
        throw cause;
      }
      onTranscriptionComplete(true);
      if (!isCurrent()) return;
      onTranscript(result);
      message = tr("Расшифровка добавлена в поле текста.", "The transcription was added to the text field.");
    });
  }

  function exportRecording(recordingId) {
    return run("export", async () => {
      if (await invoke("interview_recording_export", {id, recordingId})) {
        message = tr("Файл WAV сохранён.", "WAV file saved.");
      }
    });
  }

  function askDelete(recordingId) {
    if (operation || interviewBusy()) return;
    deleteTarget = recordingId;
    warning.textContent = recordingId === null
      ? tr("Текущая запись будет удалена.", "The current recording will be discarded.")
      : tr("Аудиозапись будет удалена из отклика.", "The audio recording will be removed from the application.");
    dialog.showModal();
    keep.focus();
  }

  function removeRecording() {
    if (!dialog.open) return;
    dialog.close();
    const recordingId = deleteTarget;
    return run("delete", async () => {
      if (recordingId === null) {
        await invoke("interview_recording_discard", {id});
        if (isCurrent()) showState({...state, phase: "idle", interrupted: false});
      } else {
        await invoke("interview_recording_delete", {id, recordingId});
        if (isCurrent()) showState({...state, recordings: recordings().filter(item => item.id !== recordingId)});
      }
      message = tr("Аудиозапись удалена.", "Recording deleted.");
    });
  }

  return {section, load, sync, supported: () => Boolean(state?.supported), transcriberReady: () => Boolean(state?.transcriberReady)};
}

export async function renderInterview({content, toolbar, lang, invoke, isCurrent, id, exampleKey, initialSection, back, backLabel,
  getAiPreferences, openSettings, openTranscriptionSettings, openRecordingSettings, onSaved, openApplication, openVacancy, openCompany, setDraftPending,
  setInterviewWritePending, setRecordingPending, registerInterviewClose, loadExamples, interviewGeneration, onScreeningTaskComplete}) {
  const tr = (ru, en) => lang === "en" ? en : ru;
  const heading = element("h1", tr("Собеседование", "Interview"));
  if (!isCurrent()) return;
  const page = element("section", null, "interview-preparation");

  const interviewActions = element("div", null, "actions page-actions interview-actions");
  const application = action(tr("В трекер", "View in tracker"), () => openApplication(id));
  interviewActions.append(application);
  const header = element("div");
  header.append(heading);
  interviewActions.hidden = true;
  toolbar.replaceChildren(action(backLabel ?? tr("К вакансии", "Back to vacancy"), back, "section-back"),
    header, interviewActions);

  const status = element("p", tr("Открываем подготовку…", "Loading preparation…"), "interview-status");
  status.setAttribute("role", "status");
  const error = element("p", null, "workspace-error");
  error.setAttribute("role", "alert");
  const retry = action(tr("Повторить загрузку", "Retry loading"), load);
  retry.hidden = true;

  const screening = element("section", null, "card interview-screening");
  const screeningTitle = element("h3", tr("HR-скрининг", "HR screening"));
  screeningTitle.id = "interview-screening-title";
  screeningTitle.tabIndex = -1;
  screening.setAttribute("aria-labelledby", screeningTitle.id);
  const transcript = textField(tr("Текст HR-скрининга", "HR screening transcript"), 6);
  transcript.input.placeholder = tr("Запишите беседу текстом или вставьте расшифровку.", "Type your notes or paste a transcript.");
  const screeningStatus = element("p", null, "interview-status");
  screeningStatus.id = "interview-screening-status";
  screeningStatus.setAttribute("role", "status");
  const screeningError = element("p", null, "workspace-error");
  screeningError.id = "interview-screening-error";
  screeningError.setAttribute("role", "alert");
  const transcriptLimitHint = element("small", null, "interview-transcript-limit");
  transcriptLimitHint.id = "interview-transcript-limit";
  transcript.input.setAttribute("aria-describedby", transcriptLimitHint.id);
  const screeningDisclosure = element("small");
  screeningDisclosure.id = "interview-screening-disclosure";
  const screeningApplicationHint = element("small", tr(
    "При первом сохранении появится отклик со статусом «Запланирован».",
    "Saving for the first time creates a planned application."
  ));
  const saveTranscript = action(tr("Сохранить текст", "Save transcript"), () => submitScreening(false));
  const analyze = action(tr("Проанализировать с ИИ", "Analyze with AI"), () => submitScreening(true), "primary");
  analyze.setAttribute("aria-describedby", screeningDisclosure.id);
  const screeningSettings = action(tr("Настроить ИИ для анализа", "Set up AI for analysis"), openSettings);
  const screeningActions = element("div", null, "actions");
  screeningActions.append(saveTranscript, analyze, screeningSettings);
  const screeningResult = element("section", null, "interview-screening-result");
  const screeningResultHeading = element("h4", tr("Анализ скрининга", "Screening analysis"));
  screeningResultHeading.id = "interview-screening-analysis";
  screeningResult.setAttribute("aria-labelledby", screeningResultHeading.id);
  const staleResult = element("small", tr(
    "Текст изменился. Запустите анализ, чтобы получить результат для новой версии.",
    "The transcript has changed. Run the analysis for the new version."
  ));
  const recorder = createScreeningRecorder({id, lang, tr, invoke, isCurrent, openRecordingSettings,
    openSettings: openTranscriptionSettings ?? openSettings,
    interviewBusy: () => Boolean(operation),
    onPending(pending) {
      recordingPending = pending;
      setRecordingPending?.(pending);
      sync();
    },
    onTranscript(result) {
      const previous = transcript.input.value.trimEnd();
      transcript.input.value = previous.trim() ? `${previous}\n\n${result}` : result;
      transcript.input.oninput();
      transcript.input.focus();
    },
    onRecordingSaved() {
      current = {...current, hasApplication: true};
      void onSaved?.();
    },
    onTranscriptionComplete: succeeded => screeningTaskComplete("transcription", succeeded),
  });
  screening.append(screeningTitle, recorder.section, transcript.label, transcriptLimitHint, screeningActions, screeningDisclosure,
    screeningApplicationHint, screeningStatus, screeningError, staleResult, screeningResult);
  screening.hidden = true;

  const navigation = element("nav", null, "view-switch interview-navigation");
  navigation.setAttribute("aria-label", heading.textContent);
  navigation.hidden = true;
  const sections = new Map();
  function addSection(key, title) {
    const button = action(title, () => {
      if (button.disabled || section === key) return;
      return switchSection(key);
    });
    button.id = `interview-section-${key}`;
    sections.set(key, button);
    navigation.append(button);
  }
  addSection("rehearsal", tr("Репетиция", "Rehearsal"));
  addSection("experience", tr("Опыт", "Experience"));
  addSection("technical", tr("Стек и архитектура", "Stack and architecture"));
  addSection("screening", screeningTitle.textContent);

  const start = element("section", null, "card interview-start");
  const startTitle = element("h3");
  const intro = element("p");
  const topics = textField(tr("На чём сделать акцент (необязательно)", "Topics to focus on (optional)"), 2);
  topics.input.maxLength = 300;
  topics.input.oninput = () => { error.textContent = ""; };
  topics.input.placeholder = tr("Например, индексы, целостность данных, транзакции, блокировки, Laravel, архитектура",
    "For example, indexes, data integrity, transactions, locking, Laravel, architecture");
  const generate = action("", generateQuestions, "primary");
  generate.setAttribute("aria-describedby", "interview-ai-disclosure interview-save-hint");
  const applicationHint = element("small");
  applicationHint.id = "interview-save-hint";
  start.append(startTitle, intro, topics.label, generate, applicationHint);

  const workspace = element("div", null, "interview-workspace");
  const practice = element("div", null, "interview-practice");
  const questions = element("ol", null, "interview-questions");
  questions.setAttribute("role", "list");
  questions.setAttribute("aria-label", tr("Вопросы собеседования", "Interview questions"));
  const editor = element("section", null, "interview-editor");
  practice.append(editor);
  workspace.append(questions, practice);

  const connection = element("div", null, "interview-connection");
  const disclosure = element("small");
  disclosure.id = "interview-ai-disclosure";
  const settings = action(tr("Открыть настройки ИИ", "Open AI settings"), openSettings);
  connection.append(disclosure, settings);

  const footer = element("footer", null, "interview-footer");
  const saveState = element("small");
  saveState.setAttribute("aria-live", "polite");
  const save = action(tr("Сохранить ответы", "Save answers"), savePreparation, "primary");
  footer.append(saveState, save);
  const preparation = element("section", null, "interview-plan");
  preparation.hidden = true;
  preparation.append(start, workspace, connection);
  page.append(navigation, status, error, retry, preparation, screening);
  content.replaceChildren(page);

  let current, savedScreening = null, items = [], savedItems = [], selected = 0, operation = "", recordingPending = false;
  let questionHeading, answerField, detailField, refine, examples, reviewPanel;
  let section = initialSection;
  let rehearsal, rehearsalBusy = false, rehearsalDraft = false;
  let dictating = false;
  const takes = createAnswerTakes({id, lang, tr, invoke, isCurrent, options, openSettings,
    onDelete(recordingId) {
      current.answerRecordings = current.answerRecordings.filter(row => row.recordingId !== recordingId);
      dictation.reset();
    },
    onBusy(deleting) {
      operation = deleting ? "delete-take" : "";
      setInterviewWritePending?.(deleting);
      sync();
    },
  });
  function bindTakes() {
    const rows = (current.answerRecordings ?? []).filter(row => row.index === selected);
    takes.bind(rows, discussion.recordingPath);
  }
  const dictation = createDictation({id, lang, tr, element, action, invoke, isCurrent, openRecordingSettings,
    openTranscriptionSettings, supported: recorder.supported, transcriberReady: recorder.transcriberReady,
    onPending(pending) {
      dictating = pending;
      setRecordingPending?.(pending);
      sync();
    },
    async saveTake({audio, transcript}) {
      // The recording and verbatim transcript are independent of later edits to the draft.
      const saved = await invoke("interview_take_save", {id, revision: current.revision, index: selected,
        path: discussion.recordingPath, audio, transcript});
      if (!isCurrent()) return;
      current.answerRecordings = [saved, ...(current.answerRecordings ?? [])];
      bindTakes();
    },
    onText(text) {
      const {input} = answerField;
      input.value += (input.value.trim() ? "\n\n" : "") + text;
      input.oninput();
      input.focus({preventScroll: true});
      input.setSelectionRange(input.value.length, input.value.length);
      input.scrollTop = input.scrollHeight;
    },
  });
  const view = createEditorView({page, workspace, questions, tr, lang, dictation});
  registerInterviewClose?.(() => {
    dictation.close();
    takes.close();
    rehearsal?.close();
  });

  function openRehearsal() {
    if (!rehearsal) {
      rehearsal = createRehearsal({id, lang, tr, element, action, invoke, options, isCurrent,
        openSettings, openRecordingSettings, openTranscriptionSettings, supported: recorder.supported, transcriberReady: recorder.transcriberReady,
        onState({busy, recording, draft}) {
          if (!isCurrent()) return;
          rehearsalBusy = busy || recording;
          rehearsalDraft = draft;
          setInterviewWritePending?.(busy || operation === "review" || operation === "screening");
          setRecordingPending?.(recordingPending || recording);
          sync();
        },
      });
      page.append(rehearsal.root);
    }
    rehearsal.root.hidden = false;
    return rehearsal.load();
  }
  const kindOf = item => item.kind ?? "experience";
  const positions = new Map();
  const details = new Map();
  const activeFollowUps = new Map();
  const replyDrafts = new Map();
  let discussion;
  function otherDraft() {
    for (const [key, draft] of replyDrafts) {
      if (workspace.hidden || (key !== discussion?.key && (discussion?.prompt || draft.index !== selected))) return draft;
    }
  }

  function goToDraft({index, prompt}) {
    const kind = kindOf(items[index]);
    activeFollowUps.set(index, prompt);
    positions.set(kind, index);
    switchSection(kind);
    answerField.input.focus();
  }
  const resumeDraft = action(tr("К черновику", "Resume draft"), () => goToDraft(otherDraft()));
  footer.append(resumeDraft);

  function switchSection(key) {
    if (dictating) return;
    if (section !== key) {
      takes.stop();
      view.reset();
    }
    section = key;
    error.textContent = status.textContent = "";
    for (const [name, button] of sections) button.setAttribute("aria-pressed", String(name === key));
    screening.hidden = key !== "screening";
    if (examples) examples.hidden = key !== "examples";
    preparation.hidden = key !== "experience" && key !== "technical";
    if (key === "rehearsal") return openRehearsal();
    if (rehearsal) {
      rehearsal.close();
      rehearsal.root.hidden = true;
    }
    if (preparation.hidden) return;
    selected = positions.get(key) ?? items.findIndex(item => kindOf(item) === key);
    const technical = key === "technical";
    start.hidden = selected !== -1;
    workspace.hidden = !start.hidden;
    (start.hidden ? practice : start).append(footer);
    if (start.hidden) {
      showQuestion();
      return;
    }
    startTitle.textContent = technical ? tr("Разберите технологии из вакансии", "Practice the vacancy’s tech stack")
      : tr("Подготовьте рассказ о своей работе", "Practice discussing your experience");
    intro.textContent = technical ? tr(
      "ИИ подберёт 6–8 вопросов по требованиям вакансии. Попробуйте ответить сами, затем откройте подсказку для самопроверки.",
      "AI will prepare 6–8 questions based on the job requirements. Try answering first, then reveal a suggested answer."
    ) : tr(
      "ИИ подберёт 3–5 вопросов по вакансии и составит ответы по вашим кейсам. Если фактов не хватит, можно будет добавить детали.",
      "AI will prepare 3–5 questions for this vacancy and draft answers from your cases. You can fill in missing details."
    );
    topics.label.hidden = !technical;
    generate.textContent = technical ? tr("Подобрать вопросы по стеку", "Generate technical questions")
      : tr("Подобрать вопросы с ИИ", "Generate questions with AI");
    sync();
  }

  function options() {
    return vacancyAnalysisOptions(getAiPreferences());
  }

  function hasUnsentDetails() {
    return [...details.values()].some(text => text.trim());
  }

  transcript.input.oninput = () => {
    screeningStatus.textContent = "";
    screeningError.textContent = "";
    sync();
  };

  function showScreening(next) {
    savedScreening = next;
    transcript.input.value = next?.transcript ?? "";
    screeningResult.replaceChildren(screeningResultHeading);
    if (!next?.analysis) return;
    const {analysis} = next;
    screeningResult.append(element("p", analysis.summary));
    for (const [field, title] of [
      ["questions", tr("Вопросы HR", "Recruiter questions")],
      ["agreements", tr("Условия и договорённости", "Terms and agreements")],
      ["improvements", tr("Что улучшить в ответах", "How to improve your answers")],
      ["nextSteps", tr("Следующие шаги", "Next steps")],
    ]) {
      if (!analysis[field].length) continue;
      const list = element("ul");
      for (const item of analysis[field]) list.append(element("li", item));
      screeningResult.append(element("h5", title), list);
    }
  }

  function sync() {
    const configured = options();
    const busy = Boolean(operation) || rehearsalBusy;
    const disabled = busy || recordingPending || dictating;
    takes.sync(disabled);
    const detail = details.get(selected);
    const changes = items.map((item, index) => item !== savedItems[index]
      && JSON.stringify(item) !== JSON.stringify(savedItems[index]));
    const changed = changes.some(Boolean);
    const unsent = hasUnsentDetails();
    for (const [key, button] of sections) button.disabled = busy || dictating || (recordingPending && key !== "screening");
    generate.disabled = disabled || !configured || changed;
    topics.input.readOnly = busy;
    settings.disabled = disabled;
    save.disabled = disabled || !changed;
    save.hidden = !changed;
    const hasReplies = replyDrafts.size > 0;
    footer.hidden = !changed && !hasReplies && workspace.hidden;
    resumeDraft.hidden = !otherDraft();
    resumeDraft.disabled = disabled;
    const resetsThread = savedItems.some((item, index) => item.turns?.length && !items[index].turns?.length);
    saveState.textContent = resetsThread
      ? tr("При сохранении удалятся уточнения к изменённым ответам.", "Saving will remove the follow-ups for edited answers.")
      : changed ? (workspace.hidden
      ? tr("Сохраните правки перед подбором новых вопросов.", "Save your edits before generating more questions.")
      : tr("Есть несохранённые ответы", "Unsaved answers"))
      : hasReplies ? tr("Ответ на уточняющий вопрос ещё не отправлен.", "A follow-up answer has not been submitted.")
      : unsent ? tr("Уточнение ещё не учтено и не сохранено.", "The new detail has not been applied or saved.")
      : tr("Сохранено в отклике", "Saved to application");
    application.disabled = disabled;
    application.hidden = !current?.hasApplication || !openApplication;
    applicationHint.textContent = current?.hasApplication
      ? tr("Вопросы сохранятся в отклике автоматически.", "Questions are saved to the application automatically.")
      : tr("Вопросы сохранятся автоматически. В трекере появится отклик со статусом «Запланирован».",
        "Questions are saved automatically. A planned application will be added to the tracker.");
    if (refine) refine.disabled = disabled || !configured || !detail?.trim() || answerField.input.readOnly;
    // Keep review progress and errors available to assistive technology.
    const reviewing = operation === "review";
    workspace.inert = busy && !reviewing;
    questions.inert = reviewing || dictating;
    for (const child of editor.children) {
      child.inert = reviewing ? child !== reviewPanel?.section
        : dictating && child !== answerField?.label && child.className !== "interview-input-tools";
    }
    const provider = providerNames[configured?.provider];
    if (reviewPanel && items[selected]) {
      reviewPanel.sync(items[selected], provider, disabled);
      view.sync(busy || recordingPending);
      const recorded = new Set(current.answerRecordings?.map(take => take.index));
      for (const row of questions.children) {
        const entry = items[row.questionIndex];
        const dirty = changes[row.questionIndex];
        const state = dirty ? tr("Черновик", "Draft")
          : entry.review ? tr("Проверено", "Reviewed")
          : entry.answer.trim() ? tr("Есть ответ", "Answered") : "";
        row.answerStatus.textContent = recorded.has(row.questionIndex)
          ? [state, tr("Есть запись", "Recorded")].filter(Boolean).join(" · ")
          : state || tr("Без ответа", "Unanswered");
      }
      if (!discussion.prompt) {
        reviewPanel.resetNotice.hidden = !(savedItems[selected].turns?.length && !items[selected].turns?.length);
        if (answerField.input.readOnly) reviewPanel.check.disabled = true;
      }
    }
    const draft = transcript.input.value.trim();
    const transcriptChanged = draft !== (savedScreening?.transcript ?? "");
    const oversized = length(draft) > transcriptLimit;
    const canSubmit = !disabled && Boolean(draft) && !oversized;
    transcript.input.readOnly = busy;
    transcript.input.setAttribute("aria-invalid", String(oversized));
    saveTranscript.disabled = !canSubmit || !transcriptChanged;
    analyze.disabled = !canSubmit || !configured;
    screeningSettings.hidden = !openSettings || Boolean(configured);
    screeningSettings.disabled = disabled;
    screeningApplicationHint.hidden = !transcriptChanged || current?.hasApplication;
    transcriptLimitHint.textContent = oversized
      ? tr("Сократите текст до 100 000 символов.", "Shorten the transcript to 100,000 characters.") : "";
    screeningResult.hidden = !savedScreening?.analysis || transcriptChanged;
    staleResult.hidden = !savedScreening?.analysis || !transcriptChanged;
    screeningDisclosure.textContent = configured ? tr(
      `По кнопке анализа ${provider} получит текст скрининга, название вакансии и компанию.`,
      `When you request analysis, ${provider} receives the transcript, job title, and company.`
    ) : tr("Сохранение текста работает локально. Для анализа подключите провайдера ИИ.",
      "The transcript is saved locally. Set up an AI provider to analyze it.");
    connection.hidden = start.hidden && !refine && Boolean(configured);
    disclosure.textContent = !configured
      ? tr("Подключите ИИ для подбора вопросов, проверки и уточнения ответов.",
        "Set up AI to generate questions, review answers and apply clarifications.")
      : section === "technical" ? tr(
        `При подборе ${provider} получит вакансию и указанные темы. Ваши кейсы останутся на устройстве.`,
        `For technical questions, ${provider} receives the vacancy and the topics you enter. Your cases stay on this device.`
      ) : tr(
        `При запросе ${provider} обработает данные вакансии и подходящих кейсов. При уточнении — также ваш ответ и добавленные детали.`,
        `On request, ${provider} processes the vacancy and relevant cases. When you clarify, it also receives your answer and new details.`
      );
    settings.hidden = !openSettings || Boolean(configured);
    recorder.sync();
    setDraftPending?.(changed || unsent || hasReplies || transcriptChanged || rehearsalDraft);
  }

  function showQuestion({focus = false, showReview = false} = {}) {
    const item = items[selected];
    function open(prompt) {
      if (operation || dictating) return;
      if (prompt) activeFollowUps.set(selected, {parent: prompt.parent, question: prompt.question});
      else activeFollowUps.delete(selected);
      error.textContent = status.textContent = "";
      showQuestion({focus: true});
    }
    discussion = createDiscussion({tr, item: savedItems[selected], index: selected, active: activeFollowUps, drafts: replyDrafts, open});
    bindTakes();
    questionHeading = element("h3", discussion.prompt?.question ?? item.question);
    questionHeading.id = "interview-active-question";
    questionHeading.tabIndex = -1;
    editor.setAttribute("aria-labelledby", questionHeading.id);
    const indices = items.flatMap((entry, index) => kindOf(entry) === section ? [index] : []);
    const position = indices.indexOf(selected);
    function select(index) {
      if (operation || dictating || index == null) return;
      if (selected === index) {
        if (discussion.prompt) open(null);
        return;
      }
      selected = index;
      positions.set(section, index);
      error.textContent = status.textContent = "";
      showQuestion({focus: true});
    }
    questions.replaceChildren(...indices.map((index, at) => {
      const entry = items[index];
      const row = element("li");
      const button = action("", () => select(index));
      row.questionIndex = index;
      row.answerStatus = element("small");
      button.append(element("span", entry.topic || entry.question), row.answerStatus);
      button.title = entry.question;
      button.setAttribute("aria-label", `${at + 1}. ${entry.question}`);
      button.setAttribute("aria-current", index === selected ? "step" : "false");
      row.append(button);
      return row;
    }));

    const controls = element("div", null, "interview-steps");
    const previous = action(tr("Назад", "Previous"), () => select(indices[position - 1]));
    const next = action(tr("Далее", "Next"), () => select(indices[position + 1]));
    previous.disabled = position === 0;
    next.disabled = position === indices.length - 1;
    controls.append(element("span", tr(`Вопрос ${position + 1} из ${indices.length}`, `Question ${position + 1} of ${indices.length}`)),
      previous, next);
    const bindField = steps => view.bind({steps, field: answerField, review: reviewPanel,
      pick: at => select(indices[at]), showReview});
    editor.replaceChildren(controls);
    if (discussion.prompt) {
      refine = detailField = null;
      const path = discussion.navigation();
      editor.replaceChildren(...path, questionHeading);
      answerField = textField(tr("Ответ на уточняющий вопрос", "Follow-up answer"), 4);
      answerField.input.value = discussion.turn?.answer ?? discussion.draft;
      answerField.input.readOnly = Boolean(discussion.turn);
      answerField.input.placeholder = tr("Продолжите ответ с учётом предыдущего вопроса…", "Build on your previous answer…");
      reviewPanel = createAnswerReview({tr, input: answerField.input, submit: reviewAnswer, discussion, limit: detailLimit});
      reviewPanel.render(discussion.turn?.review);
      const clearDraft = action(tr("Очистить черновик", "Clear draft"), () => {
        answerField.input.value = "";
        answerField.input.oninput();
        answerField.input.focus();
      }, "interview-draft-action");
      clearDraft.hidden = !discussion.draft;
      answerField.input.oninput = () => {
        discussion.updateDraft(answerField.input.value);
        clearDraft.hidden = !answerField.input.value;
        status.textContent = error.textContent = reviewPanel.error.textContent = "";
        sync();
      };
      editor.append(bindField(path[0]), answerField.label, takes.root, reviewPanel.section, clearDraft);
      sync();
      if (focus) {
        (discussion.turn ? questionHeading : answerField.input).focus({preventScroll: true});
        editor.scrollIntoView({block: "start"});
      }
      return;
    }
    if (item.topic) editor.append(element("strong", item.topic, "interview-topic"));
    editor.append(questionHeading);
    if (item.caseIds.length) {
      const titles = new Map(current.cases.map(entry => [entry.id, entry.title]));
      const list = element("ul", null, "interview-cases");
      for (const caseId of item.caseIds) list.append(element("li", titles.get(caseId) ??
        tr(`Кейс №${caseId} недоступен`, `Case #${caseId} unavailable`)));
      list.setAttribute("aria-label", tr("Кейсы из опыта", "Cases from your experience"));
      editor.append(list);
    }

    answerField = textField(tr("Ответ для собеседования", "Interview answer"), 5);
    answerField.input.placeholder = section === "technical"
      ? tr("Объясните решение своими словами…", "Explain the solution in your own words…")
      : tr("Что вы сделали и к какому результату это привело?", "What did you do and what was the outcome?");
    answerField.input.value = item.answer;
    const pendingReply = [...replyDrafts.values()].find(draft => draft.index === selected);
    answerField.input.readOnly = Boolean(pendingReply);
    if (pendingReply) {
      editor.append(element("small", tr("Чтобы изменить основной ответ, сначала отправьте или очистите черновик уточнения.",
        "Submit or clear your follow-up draft before editing the main answer.")),
        action(tr("Вернуться к черновику", "Open draft"), () => goToDraft(pendingReply), "interview-draft-action"));
    }
    reviewPanel = createAnswerReview({tr, input: answerField.input, submit: reviewAnswer, discussion, limit: answerLimit});
    reviewPanel.render(item.review);
    const resetNotice = element("div", null, "interview-review-actions");
    resetNotice.append(element("small", tr("Сохранение или проверка нового ответа удалит прежний разбор и всю ветку уточнений.",
      "Saving or reviewing this edit will remove the previous review and all its follow-ups.")),
      action(tr("Отменить правку", "Undo answer edit"), () => {
        items = items.map((entry, at) => at === selected ? savedItems[at] : entry);
        showQuestion({focus: true});
      }));
    reviewPanel.resetNotice = resetNotice;
    answerField.input.oninput = () => {
      let updated = {...item, answer: answerField.input.value};
      const saved = savedItems[selected];
      delete updated.review;
      delete updated.turns;
      if (saved.review && saved.answer === updated.answer
          && JSON.stringify(saved.clarifications) === JSON.stringify(item.clarifications)) {
        updated = saved;
      }
      if (updated.review !== items[selected].review) {
        // Keep feedback readable alongside edits without offering obsolete follow-ups.
        const stale = !updated.review && view.isReviewing();
        reviewPanel.render(stale ? saved.review : updated.review, stale);
      }
      items = items.map((entry, index) => index === selected ? updated : entry);
      status.textContent = error.textContent = reviewPanel.error.textContent = "";
      sync();
    };
    editor.append(bindField(controls), answerField.label, takes.root, resetNotice, reviewPanel.section);
    if (item.referenceAnswer) {
      const reference = element("div", null, "interview-reference");
      reference.id = "interview-reference";
      reference.hidden = true;
      reference.append(element("p", item.referenceAnswer),
        element("small", tr("Подготовлено ИИ. Проверьте детали.", "AI-generated. Check the details.")));
      const toggle = action(tr("Подсказка для самопроверки", "Suggested answer"), () => {
        reference.hidden = !reference.hidden;
        toggle.setAttribute("aria-expanded", String(!reference.hidden));
      }, "interview-reveal");
      toggle.setAttribute("aria-controls", reference.id);
      toggle.setAttribute("aria-expanded", "false");
      editor.append(toggle, reference);
    }

    if (item.clarifications?.length) {
      const history = element("dl", null, "interview-clarifications");
      for (const entry of item.clarifications) {
        history.append(element("dt", entry.question), element("dd", entry.answer));
      }
      editor.append(history);
    }

    refine = detailField = null;
    if (item.followUp) {
      const followUp = element("section", null, "interview-follow-up");
      followUp.append(element("h4", tr("Уточнение по опыту", "Clarify your experience")));
      detailField = textField(item.followUp, 3);
      detailField.input.value = details.get(selected) ?? "";
      detailField.input.oninput = () => {
        details.set(selected, detailField.input.value);
        status.textContent = error.textContent = "";
        sync();
      };
      refine = action(tr("Учесть уточнение с ИИ", "Refine with AI"), refineAnswer);
      refine.setAttribute("aria-describedby", "interview-ai-disclosure");
      followUp.append(detailField.label, refine);
      editor.append(followUp);
    }
    sync();
    if (focus) questionHeading.focus();
  }

  function display(next, key = section) {
    current = next;
    items = savedItems = next.questions;
    header.replaceChildren(heading, vacancyContext({id, title: current.vacancyTitle, company: current.company}, {openVacancy, openCompany}));
    interviewActions.hidden = navigation.hidden = false;
    switchSection(key ?? (items.length ? kindOf(items[0]) : "experience"));
  }

  async function run(action, progress, work, message = status, failure = error) {
    if (operation || recordingPending || dictating || !isCurrent()) return;
    operation = action;
    const writing = action === "screening" || action === "review";
    if (writing) setInterviewWritePending?.(true);
    message.textContent = progress;
    failure.textContent = "";
    sync();
    try {
      await work();
      return isCurrent();
    } catch (cause) {
      if (isCurrent()) {
        failure.textContent = providerError(cause, lang);
        message.textContent = "";
        if (action === "load") retry.hidden = false;
      }
    } finally {
      if (writing) setInterviewWritePending?.(false);
      operation = "";
      if (isCurrent()) sync();
    }
  }

  async function load() {
    retry.hidden = true;
    const completed = await run("load", tr("Открываем подготовку…", "Loading preparation…"), async () => {
      const next = await invoke("interview_get", {id});
      if (!isCurrent()) return;
      showScreening(next.screening ?? null);
      const task = interviewGeneration.get(id);
      if (task?.topics) topics.input.value = task.topics;
      display(next, task?.kind ?? section);
    });
    if (!completed) return;
    const task = interviewGeneration.get(id);
    if (task) {
      if (items.some(item => kindOf(item) === task.kind)) interviewGeneration.consume(id, task);
      else void showGeneration(task);
    }
    await recorder.load();
    if (isCurrent()) {
      rehearsal?.sync();
      sync();
    }
  }

  function screeningTaskComplete(kind, succeeded) {
    const {vacancyTitle, company} = current;
    onScreeningTaskComplete?.({kind, succeeded, vacancyTitle, company});
  }

  function submitScreening(withAi) {
    if ((withAi ? analyze : saveTranscript).disabled) return;
    const args = {id, revision: savedScreening?.revision ?? null, transcript: transcript.input.value.trim()};
    const command = withAi ? "interview_screening_analyze" : "interview_screening_save";
    if (withAi) Object.assign(args, options(), {language: lang});
    const progress = withAi ? tr("Анализируем скрининг…", "Analyzing the screening…")
      : tr("Сохраняем текст…", "Saving the transcript…");
    return run("screening", progress, async () => {
      let next;
      try {
        next = await invoke(command, args);
      } catch (cause) {
        if (withAi) screeningTaskComplete("analysis", false);
        throw cause;
      }
      if (withAi) screeningTaskComplete("analysis", true);
      if (!isCurrent()) return;
      showScreening(next);
      current = {...current, hasApplication: true};
      screeningStatus.textContent = withAi ? tr("Текст и анализ сохранены.", "Transcript and analysis saved.")
        : tr("Текст сохранён.", "Transcript saved.");
      sync();
      await onSaved?.();
    }, screeningStatus, screeningError);
  }

  function generateQuestions() {
    if (generate.disabled || !isCurrent()) return;
    const args = {id, ...options(), language: lang, kind: section, revision: current.revision};
    if (section === "technical") args.topics = topics.input.value.trim();
    const task = interviewGeneration.start(args, current);
    return showGeneration(task, {focus: true});
  }

  async function showGeneration(task, {focus = false} = {}) {
    const progress = {
      starting: tr("Подготавливаем запрос…", "Preparing the request…"),
      waiting: tr("ИИ занят. Подбор начнётся автоматически.", "AI is busy. Question generation will start automatically."),
      generating: tr("Подбираем вопросы…", "Finding questions…"),
    };
    const updateProgress = phase => {
      if (isCurrent()) status.textContent = progress[phase];
    };
    const completed = await run("generate", progress[task.phase] ?? "", async () => {
      task.onProgress = updateProgress;
      try {
        const {failed, value} = await task.promise;
        if (!isCurrent()) return;
        if (!interviewGeneration.consume(id, task)) {
          status.textContent = "";
          return;
        }
        if (failed) throw value;
        display(value, task.kind);
      } finally {
        if (task.onProgress === updateProgress) task.onProgress = null;
      }
    });
    if (completed && focus) questionHeading?.focus();
  }

  async function reviewAnswer() {
    const configured = options();
    if (reviewPanel.check.disabled || !configured) return;
    const index = selected;
    const reply = discussion.prompt;
    const item = {...items[index]};
    delete item.review;
    delete item.turns;
    const command = reply ? "interview_review_follow_up" : "interview_review";
    const payload = reply ? discussion.submission(answerField.input.value) : {item};
    const completed = await run("review", tr("Проверяем ответ…", "Reviewing answer…"), async () => {
      const next = await invoke(command, {
        id, revision: current.revision, index, ...payload, ...configured, language: lang,
      });
      if (!isCurrent()) return;
      if (reply) discussion.updateDraft("");
      // Only this question was committed. Keep local drafts on the other questions.
      current = next;
      savedItems = next.questions;
      items = items.map((entry, at) => at === index ? savedItems[at] : entry);
      showQuestion({showReview: true});
    }, reviewPanel.progress, reviewPanel.error);
    if (completed) {
      view.reveal();
    } else if (isCurrent() && reviewPanel.error.textContent) {
      reviewPanel.error.focus();
    }
  }

  async function refineAnswer() {
    const configured = options();
    const index = selected;
    const item = items[index];
    const detail = details.get(index)?.trim();
    if (!configured || refine.disabled || !item.followUp || !detail) return;
    if (length(detail) > detailLimit || length(item.answer) > answerLimit) {
      error.textContent = length(detail) > detailLimit
        ? tr("Сократите уточнение до 2 000 символов.", "Keep the new detail under 2,000 characters.")
        : tr("Сократите ответ до 6 000 символов.", "Keep the interview answer under 6,000 characters.");
      return;
    }
    const completed = await run("refine", tr("Уточняем ответ…", "Refining your answer…"), async () => {
      const updated = await invoke("interview_refine", {id, item, detail, ...configured, language: lang});
      if (!isCurrent()) return;
      items = items.map((entry, at) => at === index ? updated : entry);
      details.delete(index);
      showQuestion();
      status.textContent = tr("Черновик ответа обновлён.", "Draft answer updated.");
    });
    if (completed) answerField.input.focus();
  }

  function savePreparation() {
    if (save.disabled) return;
    const oversized = items.findIndex(item => length(item.answer) > answerLimit);
    if (oversized !== -1) {
      const kind = kindOf(items[oversized]);
      positions.set(kind, oversized);
      switchSection(kind);
      answerField.input.focus();
      error.textContent = tr("Сократите ответ до 6 000 символов.", "Keep the interview answer under 6,000 characters.");
      return;
    }
    return run("save", tr("Сохраняем в отклике…", "Saving to the application…"), async () => {
      const next = await invoke("interview_save", {id, revision: current.revision, questions: items});
      if (!isCurrent()) return;
      display(next);
      status.textContent = replyDrafts.size
        ? tr("Основные ответы сохранены. Черновики уточнений останутся в этом окне до проверки.", "Main answers saved. Follow-up drafts stay in this window until reviewed.")
        : hasUnsentDetails()
        ? tr("Вопросы и ответы сохранены. Введённое уточнение ещё не учтено.", "Questions and answers saved. The new detail has not been applied.")
        : tr("Вопросы и ответы сохранены в отклике.", "Questions and answers saved to the application.");
      await onSaved?.();
    });
  }

  const [, reportExamples] = await Promise.all([load(), loadExamples()]);
  examples = reportExamples;
  if (!isCurrent()) return;
  examples.className = "card interview-examples";

  function reveal(target) {
    target.tabIndex = -1;
    target.focus({preventScroll: true});
    target.scrollIntoView({block: "start"});
  }
  examples.hidden = true;
  page.append(examples);
  addSection("examples", tr("Примеры", "Examples"));
  sync();
  if (exampleKey && current) {
    switchSection("examples");
    const target = [...examples.querySelectorAll("article")].find(article => article.dataset.exampleKey === exampleKey);
    reveal(target ?? examples.querySelector("h2"));
  }
}
