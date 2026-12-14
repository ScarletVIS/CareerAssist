import {providerError} from "./ai-draft.mjs";
import {vacancyAnalysisOptions} from "./vacancy-analysis.mjs";

const answerLimit = 6000;
const detailLimit = 2000;
const transcriptLimit = 100_000;
const length = value => [...value].length;
const providerNames = {codex: "OpenAI", claude: "Anthropic", ollama: "Ollama"};

export function createInterviewGeneration({invoke, makeChannel, onComplete}) {
  const tasks = new Map();

  function start(args, {vacancyTitle, company}) {
    const {id} = args;
    const existing = tasks.get(id);
    if (existing) return existing;

    const task = {phase: "starting", onProgress: null};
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
      if (tasks.get(id) === task) onComplete?.({id, failed, vacancyTitle, company});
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

function createScreeningRecorder({id, lang, tr, invoke, isCurrent, interviewBusy, openSettings,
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
  const stop = action("", stopRecording, "primary");
  const discard = action(tr("Удалить текущую запись", "Discard current recording"), () => askDelete(null));
  actions.append(settings, start, stop, discard);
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
  let loadFailed = false, message = "", deleteTarget, rowActions = [];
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
    message = "";
    error.textContent = "";
    refresh();
    try {
      await work();
    } catch (cause) {
      if (!isCurrent()) return;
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

  return {section, load, sync};
}

export async function renderInterview({content, toolbar, lang, invoke, isCurrent, id, exampleKey, back, backLabel,
  getAiPreferences, openSettings, openTranscriptionSettings, onSaved, openApplication, setDraftPending,
  setScreeningWritePending, setRecordingPending, loadExamples, interviewGeneration, onScreeningTaskComplete}) {
  const tr = (ru, en) => lang === "en" ? en : ru;
  const heading = element("h1", tr("Собеседование", "Interview"));
  if (!isCurrent()) return;
  const page = element("section", null, "interview-preparation");
  const vacancy = element("p", null, "page-context");
  vacancy.hidden = true;

  const interviewActions = element("div", null, "actions page-actions interview-actions");
  const application = action(tr("Открыть отклик", "Open application"), () => openApplication(id));
  const jumpToPreparation = action(tr("К подготовке", "Go to preparation"), () => {
    preparationTitle.focus();
    preparationTitle.scrollIntoView?.({block: "start"});
  });
  jumpToPreparation.id = "interview-jump-to-preparation";
  interviewActions.append(jumpToPreparation, application);
  const header = element("div");
  header.append(heading, vacancy);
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
  const recorder = createScreeningRecorder({id, lang, tr, invoke, isCurrent,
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

  const preparationTitle = element("h3", tr("Подготовка к собеседованию", "Interview preparation"));
  preparationTitle.tabIndex = -1;
  preparationTitle.hidden = true;
  const start = element("section", null, "card interview-start");
  const generate = action(tr("Подобрать вопросы с ИИ", "Generate questions with AI"), generateQuestions, "primary");
  generate.setAttribute("aria-describedby", "interview-ai-disclosure");
  start.append(element("p", tr(
    "ИИ подберёт вопросы по вакансии, найдёт подходящие кейсы и подготовит черновики ответов из ваших фактов.",
    "AI will suggest questions for this vacancy, find relevant cases and draft answers using your saved facts."
  )), generate);
  start.hidden = true;

  const workspace = element("div", null, "interview-workspace");
  const questions = element("ol", null, "interview-questions");
  questions.setAttribute("role", "list");
  questions.setAttribute("aria-label", tr("Вопросы собеседования", "Interview questions"));
  const editor = element("section", null, "card interview-editor");
  workspace.append(questions, editor);
  workspace.hidden = true;

  const connection = element("div", null, "interview-connection");
  const disclosure = element("small");
  disclosure.id = "interview-ai-disclosure";
  const settings = action(tr("Открыть настройки ИИ", "Open AI settings"), openSettings);
  connection.append(disclosure, settings);
  connection.hidden = true;

  const footer = element("footer", null, "interview-footer");
  const applicationHint = element("small");
  const save = action(tr("Сохранить в отклике", "Save to application"), savePreparation, "primary");
  footer.append(save, applicationHint);
  footer.hidden = true;
  const preparation = element("section", null, "interview-plan");
  preparation.append(preparationTitle, start, workspace, connection, footer);
  const columns = element("div", null, "interview-columns");
  columns.append(screening, preparation);
  page.append(status, error, retry, columns);
  content.replaceChildren(page);

  let current, savedScreening = null, items = [], savedItems = [], selected = 0, operation = "", recordingPending = false;
  let questionHeading, answerField, detailField, refine;
  const details = new Map();

  function options() {
    return vacancyAnalysisOptions(getAiPreferences());
  }

  function hasChanges() {
    return JSON.stringify(items) !== JSON.stringify(savedItems);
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
    const busy = Boolean(operation);
    const disabled = busy || recordingPending;
    const detail = details.get(selected);
    const changed = hasChanges();
    generate.disabled = disabled || !configured;
    settings.disabled = disabled;
    save.disabled = disabled || !changed;
    application.disabled = disabled;
    application.hidden = !current?.hasApplication || !openApplication;
    applicationHint.textContent = current?.hasApplication ? "" : tr(
      "Первое сохранение добавит отклик со статусом «Запланирован».",
      "Saving for the first time will create a planned application."
    );
    if (refine) refine.disabled = disabled || !configured || !detail?.trim();
    workspace.inert = busy;
    const provider = providerNames[configured?.provider];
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
    disclosure.textContent = configured ? tr(
      `При запросе ${provider} обработает данные вакансии и подходящих кейсов. При уточнении — также ваш ответ и добавленные детали.`,
      `On request, ${provider} processes the vacancy and relevant cases. When you clarify, it also receives your answer and new details.`
    ) : tr("Подключите провайдера ИИ, чтобы подобрать вопросы или уточнить ответ.",
      "Set up an AI provider to generate questions or clarify an answer.");
    settings.hidden = !openSettings || Boolean(configured);
    recorder.sync();
    setDraftPending?.(changed || hasUnsentDetails() || transcriptChanged);
  }

  function showQuestion({focus = false} = {}) {
    const item = items[selected];
    questionHeading = element("h3", item.question);
    questionHeading.id = "interview-active-question";
    questionHeading.tabIndex = -1;
    editor.setAttribute("aria-labelledby", questionHeading.id);
    questions.replaceChildren(...items.map((entry, index) => {
      const row = element("li");
      const button = action(entry.question, () => {
        if (operation || selected === index) return;
        selected = index;
        error.textContent = "";
        status.textContent = "";
        showQuestion({focus: true});
      });
      button.setAttribute("aria-current", index === selected ? "step" : "false");
      row.append(button);
      return row;
    }));

    const evidence = element("div", null, "interview-evidence");
    evidence.append(element("h4", tr("Кейсы из опыта", "Cases from your experience")));
    if (item.caseIds.length) {
      const titles = new Map(current.cases.map(entry => [entry.id, entry.title]));
      const list = element("ul", null, "interview-cases");
      for (const caseId of item.caseIds) list.append(element("li", titles.get(caseId) ??
        tr(`Кейс №${caseId} недоступен`, `Case #${caseId} unavailable`)));
      evidence.append(list);
    } else evidence.append(element("p", tr("Подходящий кейс не найден.", "No matching case found."), "company"));

    answerField = textField(tr("Ответ для собеседования", "Interview answer"), 6);
    answerField.input.value = item.answer;
    answerField.input.oninput = () => {
      items = items.map((entry, index) => index === selected ? {...entry, answer: answerField.input.value} : entry);
      status.textContent = "";
      error.textContent = "";
      sync();
    };
    editor.replaceChildren(questionHeading, evidence, answerField.label);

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
      followUp.append(element("h4", tr("Уточнение", "Follow-up")));
      detailField = textField(item.followUp, 3);
      detailField.input.value = details.get(selected) ?? "";
      detailField.input.oninput = () => {
        details.set(selected, detailField.input.value);
        error.textContent = "";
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

  function display(next, saved) {
    current = next;
    items = next.questions;
    if (saved) savedItems = next.questions;
    vacancy.textContent = [current.vacancyTitle, current.company].filter(Boolean).join(" · ");
    vacancy.hidden = interviewActions.hidden = screening.hidden = preparationTitle.hidden = false;
    connection.hidden = false;
    start.hidden = items.length > 0;
    workspace.hidden = footer.hidden = !items.length;
    if (items.length) showQuestion();
    else sync();
  }

  async function run(action, progress, work, message = status, failure = error) {
    if (operation || recordingPending || !isCurrent()) return;
    operation = action;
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
      display(next, true);
      status.textContent = "";
    });
    if (!completed) return;
    const task = interviewGeneration.get(id);
    if (task) {
      if (items.length) interviewGeneration.consume(id, task);
      else void showGeneration(task);
    }
    await recorder.load();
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
      setScreeningWritePending?.(true);
      let next;
      try {
        next = await invoke(command, args);
      } catch (cause) {
        if (withAi) screeningTaskComplete("analysis", false);
        throw cause;
      } finally {
        setScreeningWritePending?.(false);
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
    const task = interviewGeneration.start({id, ...options(), language: lang}, current);
    return showGeneration(task, {focus: true});
  }

  async function showGeneration(task, {focus = false} = {}) {
    const progress = {
      starting: tr("Подготавливаем запрос…", "Preparing the request…"),
      waiting: tr("ИИ занят. Подбор начнётся автоматически.", "AI is busy. Question generation will start automatically."),
      generating: tr("Подбираем вопросы и кейсы…", "Finding questions and relevant cases…"),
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
        display(value, false);
        status.textContent = tr("Проверьте черновики ответов перед сохранением.", "Review your draft answers before saving.");
      } finally {
        if (task.onProgress === updateProgress) task.onProgress = null;
      }
    });
    if (completed && focus) questionHeading?.focus();
  }

  async function refineAnswer() {
    const configured = options();
    const index = selected;
    const item = items[index];
    const detail = details.get(index)?.trim();
    if (!configured || !item.followUp || !detail) return;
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
      selected = oversized;
      showQuestion();
      answerField.input.focus();
      error.textContent = tr("Сократите ответ до 6 000 символов.", "Keep the interview answer under 6,000 characters.");
      return;
    }
    return run("save", tr("Сохраняем в отклике…", "Saving to the application…"), async () => {
      const next = await invoke("interview_save", {id, revision: current.revision, questions: items});
      if (!isCurrent()) return;
      display(next, true);
      status.textContent = hasUnsentDetails()
        ? tr("Вопросы и ответы сохранены. Введённое уточнение ещё не учтено.", "Questions and answers saved. The new detail has not been applied.")
        : tr("Вопросы и ответы сохранены в отклике.", "Questions and answers saved to the application.");
      await onSaved?.();
    });
  }

  const [, examples] = await Promise.all([load(), loadExamples()]);
  if (!isCurrent()) return;
  examples.className = "card interview-examples";
  const examplesTitle = examples.querySelector("h2");
  function reveal(target) {
    target.tabIndex = -1;
    target.focus({preventScroll: true});
    target.scrollIntoView({block: "start"});
  }
  page.append(examples);
  interviewActions.append(action(tr("К примерам", "Go to examples"), () => reveal(examplesTitle)));
  if (exampleKey) {
    const target = [...examples.querySelectorAll("article")].find(article => article.dataset.exampleKey === exampleKey);
    reveal(target ?? examplesTitle);
  }
}
