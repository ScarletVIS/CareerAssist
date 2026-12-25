import {bindProvider, createProviderFields, providerError, providerNames} from "./ai-draft.mjs";
import {tokenUsageCard} from "./ai-token-usage.mjs";
import {renderGmailSettings} from "./gmail.mjs";
import {button, element, field} from "./application-fields.mjs";
import {renderBrowserSetup} from "./browser-settings.mjs";
import {diagnosticLogsCard} from "./diagnostic-logs.mjs";
import {renderLinkedInSettings} from "./linkedin-account.mjs";
import {renderHhSettings} from "./hh-sync.mjs";
import {catalogExchange, catalogStatus} from "./catalog-exchange.mjs";
import {catalogV3Exchange} from "./catalog-v3-exchange.mjs";
import {text} from "../i18n.mjs";

const themes = {system: "systemTheme", light: "lightTheme", dark: "darkTheme"};
const themeKey = "careerassist.theme";
const vacancyLayoutKey = "careerassist.vacancyLayout";
const legacyAiPreferencesKey = "careerassist.aiPreferences";
const telegramAnalysisKey = "careerassist.telegramAnalysisChannels";
const aiProviders = Object.keys(providerNames);

function publicAiPreferences(data) {
  return {
    provider: aiProviders.includes(data?.provider) ? data.provider : "ollama",
    models: Object.fromEntries(aiProviders.map(id => [
      id, typeof data?.models?.[id] === "string" ? data.models[id] : "",
    ])),
  };
}

export async function openSettings(storage, root, invoke) {
  const storedTheme = storage.getItem(themeKey);
  let theme = Object.hasOwn(themes, storedTheme) ? storedTheme : "dark";
  root.dataset.theme = theme;

  let legacyAi;
  try {
    const stored = JSON.parse(storage.getItem(legacyAiPreferencesKey));
    if (aiProviders.includes(stored?.provider)) legacyAi = publicAiPreferences(stored);
  } catch { /* Ignore unreadable preferences from older versions. */ }
  let preferences = legacyAi ?? publicAiPreferences();
  let lastSavedAi;
  try {
    const saved = await invoke("load_ai_preferences", {legacy: legacyAi ?? null});
    preferences = saved ? publicAiPreferences(saved) : preferences;
    lastSavedAi = JSON.stringify(preferences);
  } catch (cause) { console.error(cause); }
  let aiPreferences = {...preferences, apiKey: ""};
  let saveQueue = Promise.resolve();
  let storedChannels;
  try { storedChannels = JSON.parse(storage.getItem(telegramAnalysisKey)); }
  catch { storedChannels = null; }
  const analysisChannels = new Set(Array.isArray(storedChannels)
    ? storedChannels.filter(id => Number.isSafeInteger(id) && id > 0) : []);
  let vacancyLayout = storage.getItem(vacancyLayoutKey) === "cards" ? "cards" : "list";

  return {
    get theme() { return theme; },
    setTheme(value) {
      if (!Object.hasOwn(themes, value)) return;
      root.dataset.theme = theme = value;
      storage.setItem(themeKey, value);
    },
    get aiPreferences() { return aiPreferences; },
    get vacancyLayout() { return vacancyLayout; },
    setVacancyLayout(value) {
      if (!["list", "cards"].includes(value) || value === vacancyLayout) return;
      vacancyLayout = value;
      try { storage.setItem(vacancyLayoutKey, value); }
      catch (cause) { console.error(cause); }
    },
    get telegramAnalysisChannels() { return [...analysisChannels]; },
    telegramAnalysisEnabled(id) { return analysisChannels.has(id); },
    setTelegramAnalysis(id, enabled) {
      if (!Number.isSafeInteger(id) || id <= 0 || analysisChannels.has(id) === enabled) return;
      if (enabled) analysisChannels.add(id);
      else analysisChannels.delete(id);
      try { storage.setItem(telegramAnalysisKey, JSON.stringify([...analysisChannels])); }
      catch (cause) { console.error(cause); }
    },
    setAiPreferences(data) {
      const preferences = publicAiPreferences(data);
      aiPreferences = {...preferences, apiKey: data.apiKey ?? ""};
      const serialized = JSON.stringify(preferences);
      const saved = saveQueue.then(async () => {
        if (serialized === lastSavedAi) return;
        await invoke("save_ai_preferences", {preferences});
        lastSavedAi = serialized;
      });
      saveQueue = saved.catch(() => {});
      return saved;
    },
  };
}

function section(heading, ...fields) {
  const card = document.createElement("section");
  card.className = "card settings-section";
  const title = document.createElement("h2");
  title.textContent = heading;
  const form = document.createElement("div");
  form.className = "workspace-form";
  form.append(...fields);
  card.append(title, form);
  return card;
}

function selectField(id, title, options, value, onChange) {
  const label = document.createElement("label");
  label.textContent = title;
  const select = document.createElement("select");
  select.id = id;
  for (const [optionValue, name, lang] of options) {
    const option = new Option(name, optionValue);
    if (lang) option.lang = lang;
    select.add(option);
  }
  select.value = value;
  select.onchange = () => onChange(select.value);
  label.append(select);
  return label;
}

function recordingSettings({lang, invoke, isCurrent, focusRecording}) {
  const tr = (ru, en) => lang === "en" ? en : ru;
  const checking = tr("Проверяем компоненты записи…", "Checking recording tools…");
  const status = element("p", checking);
  status.id = "settings-recording-status";
  status.setAttribute("aria-live", "polite");
  status.setAttribute("aria-atomic", "true");
  const error = element("p", null, "workspace-error");
  error.setAttribute("role", "alert");
  error.hidden = true;
  const actions = element("div", null, "actions");
  const install = button(tr("Установить компоненты записи", "Install recording tools"), () => refresh(true));
  install.className = "primary";
  install.hidden = true;
  install.setAttribute("aria-describedby", status.id);
  const check = button(tr("Проверить снова", "Check again"), () => refresh());
  check.setAttribute("aria-describedby", status.id);
  actions.append(install, check);
  const card = section(tr("Запись звонка", "Call recording"), status, actions, error);
  card.className += " settings-recording";
  const title = card.querySelector("h2");
  title.tabIndex = -1;
  const installing = tr("Устанавливаем компоненты записи…", "Installing recording tools…");
  const issues = {
    installing,
    server: tr("Запустите PulseAudio или службу pipewire-pulse и повторите проверку.",
      "Start PulseAudio or the pipewire-pulse service and check again."),
    devices: tr("Проверьте микрофон и устройство вывода звука по умолчанию.",
      "Check your default microphone and audio output device."),
    ffmpeg: tr("Установите FFmpeg с поддержкой PulseAudio.", "Install FFmpeg with PulseAudio support."),
    tools: tr("Проверьте, что pactl и ffmpeg запускаются из PATH.",
      "Check that pactl and ffmpeg can run from your PATH."),
  };
  function describe({issue, missingPackages, canInstall}) {
    if (issue) return issues[issue];
    if (!missingPackages.length) return tr("Всё готово к записи звонка.", "Ready to record calls.");
    const packages = missingPackages.join(", ");
    if (canInstall) {
      const names = packages.replace("pulseaudio-utils", "pulseaudio-utils (pactl)");
      return tr(`Для записи нужно установить ${names}. Система может запросить пароль администратора.`,
        `Recording requires ${names}. Your system may ask for an administrator password.`);
    }
    const tools = missingPackages.map(name => name === "pulseaudio-utils" ? "pactl" : name).join(", ");
    return tr(`Установите ${tools} через менеджер пакетов вашей системы и повторите проверку. В Debian и Ubuntu нужны пакеты ${packages}.`,
      `Install ${tools} with your system package manager and check again. On Debian and Ubuntu, use ${packages}.`);
  }

  let poll;
  async function refresh(installingNow = false) {
    if (check.disabled || !isCurrent() || (installingNow && install.hidden)) return;
    clearTimeout(poll);
    check.disabled = install.disabled = true;
    error.hidden = true;
    const previous = status.textContent;
    status.textContent = installingNow ? installing : checking;
    try {
      const next = await invoke(installingNow ? "interview_recording_install" : "interview_recording_setup");
      if (!isCurrent()) return;
      card.hidden = !next.supported;
      if (card.hidden) return;
      install.hidden = !next.canInstall;
      status.textContent = describe(next);
      if (next.issue === "installing") poll = setTimeout(() => refresh(), 1500);
    } catch (cause) {
      if (!isCurrent()) return;
      status.textContent = installingNow ? previous : "";
      if (!installingNow) install.hidden = true;
      error.textContent = providerError(cause, lang);
      error.hidden = false;
    } finally {
      check.disabled = install.disabled = false;
    }
  }
  function activate(panel) {
    void refresh();
    if (focusRecording) {
      focusRecording = false;
      queueMicrotask(() => {
        if (!isCurrent() || panel.hidden || card.hidden) return;
        title.focus();
        title.scrollIntoView({block: "start"});
      });
    }
  }
  return {card, activate};
}

function transcriptionSettings({lang, invoke, isCurrent, focusTranscription, onWhisperInstallComplete, panel}) {
  const t = key => text(lang, key);
  const status = document.createElement("p");
  status.setAttribute("role", "status");
  const ready = document.createElement("p");
  ready.className = "settings-whisper-ready";
  ready.setAttribute("role", "status");
  ready.hidden = true;
  const error = document.createElement("p");
  error.className = "workspace-error";
  error.setAttribute("role", "alert");
  error.hidden = true;
  const help = document.createElement("p");
  help.textContent = t("whisperPathHelp");
  const save = button("saveWhisperSettings", saveSettings, "primary");
  const retry = button("retryWhisperSettings", load);
  const install = button("installWhisper", installWhisper, "primary");
  const installHelp = document.createElement("p");
  installHelp.id = "settings-whisper-install-help";
  installHelp.textContent = t("whisperInstallHelp");
  install.setAttribute("aria-describedby", installHelp.id);
  const installActions = document.createElement("div");
  installActions.className = "actions settings-whisper-install";
  installActions.hidden = true;
  installActions.append(install, installHelp);
  const progress = document.createElement("progress");
  progress.className = "settings-whisper-progress";
  progress.setAttribute("aria-label", t("installingWhisper"));
  progress.hidden = true;
  const manual = document.createElement("div");
  manual.className = "workspace-form settings-whisper-manual";
  manual.hidden = true;
  const command = pathField("executable", "whisperExecutable", "chooseWhisperExecutable");
  const model = pathField("model", "whisperModelPath", "chooseWhisperModel");
  const saveActions = document.createElement("div");
  saveActions.className = "actions";
  saveActions.append(save);
  manual.append(help, command.field, model.field, saveActions);
  const card = section(t("transcriptionSettings"), ready, installActions, progress, status, error, retry, manual);
  const title = card.querySelector("h2");
  title.id = "settings-whisper-title";
  title.tabIndex = -1;
  const inputs = [command.input, command.choose, model.input, model.choose, save, retry, install];
  let busy = false;
  let saved;
  let loadFailed = false;
  let installFailed = false;
  let installing = false;

  function button(label, handler, className) {
    const element = document.createElement("button");
    element.type = "button";
    element.textContent = t(label);
    element.onclick = handler;
    if (className) element.className = className;
    return element;
  }

  function pathField(kind, labelKey, chooseKey) {
    const label = document.createElement("label");
    label.textContent = t(labelKey);
    const input = document.createElement("input");
    input.id = `settings-whisper-${kind}`;
    input.type = "text";
    input.spellcheck = false;
    input.oninput = () => {
      status.textContent = "";
      sync();
    };
    const choose = button(chooseKey, () => run(async () => {
      const value = await invoke("interview_whisper_choose", {kind});
      if (value && isCurrent()) input.value = value;
    }));
    const field = document.createElement("div");
    field.className = "settings-whisper-path";
    label.append(input);
    field.append(label, choose);
    return {input, choose, field};
  }

  function sync() {
    for (const input of inputs) input.disabled = busy;
    save.disabled = busy || !saved || (!loadFailed && command.input.value === (saved.executablePath ?? "")
      && model.input.value === (saved.modelPath ?? ""));
    install.textContent = t(installFailed ? "retryWhisperInstall" : "installWhisper");
    progress.hidden = !installing;
  }

  async function run(work) {
    if (busy || !isCurrent()) return;
    busy = true;
    error.hidden = true;
    status.textContent = "";
    sync();
    try {
      await work();
    } catch (cause) {
      if (!isCurrent()) return;
      error.textContent = providerError(cause, lang);
      error.hidden = false;
    } finally {
      busy = false;
      if (isCurrent()) sync();
    }
  }

  function show(next) {
    saved = next;
    card.hidden = !next.supported;
    installActions.hidden = !next.installSupported || Boolean(next.managedInstalled);
    ready.hidden = !next.configured;
    ready.textContent = next.configured ? t("whisperReady") : "";
    manual.hidden = !next.supported;
    command.input.value = next.executablePath ?? "";
    model.input.value = next.modelPath ?? "";
  }

  function installWhisper() {
    if (install.disabled || installActions.hidden) return;
    return run(async () => {
      installing = true;
      installFailed = false;
      status.textContent = t("installingWhisper");
      sync();
      let next;
      try {
        next = await invoke("interview_whisper_install");
      } catch (cause) {
        installFailed = true;
        onWhisperInstallComplete?.(false);
        throw cause;
      } finally {
        installing = false;
        status.textContent = "";
      }
      onWhisperInstallComplete?.(true);
      if (!isCurrent()) return;
      loadFailed = false;
      retry.hidden = true;
      show(next);
      if (!panel.hidden) title.focus();
    });
  }

  async function load() {
    retry.hidden = true;
    await run(async () => {
      status.textContent = t("loadingWhisperSettings");
      try {
        const next = await invoke("interview_whisper_get");
        if (!isCurrent()) return;
        loadFailed = false;
        show(next);
      } catch (cause) {
        if (isCurrent()) {
          loadFailed = true;
          if (!saved) show({supported: true});
        }
        throw cause;
      } finally {
        if (isCurrent()) status.textContent = "";
      }
    });
    if (!isCurrent()) return;
    retry.hidden = !loadFailed;
    if (focusTranscription && !card.hidden && !panel.hidden) {
      focusTranscription = false;
      title.focus();
      title.scrollIntoView({block: "start"});
    }
  }

  function saveSettings() {
    if (save.disabled) return;
    return run(async () => {
      const next = await invoke("interview_whisper_save", {
        executablePath: command.input.value.trim() ? command.input.value : null,
        modelPath: model.input.value.trim() ? model.input.value : null,
      });
      if (!isCurrent()) return;
      loadFailed = false;
      retry.hidden = true;
      show(next);
      status.textContent = t("whisperSettingsSaved");
    });
  }

  void load();
  return card;
}

function performanceSettings({lang, invoke, isCurrent}) {
  const tr = (ru, en) => lang === "en" ? en : ru;
  const help = element("p", tr(
    "Загрузка вакансий и ИИ-разбор идут в отдельных очередях. Лимиты действуют для ручных и автоматических проверок источников. Уже начатые задачи завершатся.",
    "Downloads and AI analysis run in separate queues. Limits apply to manual and scheduled source checks. Tasks already in progress will finish."));
  const status = element("p");
  status.setAttribute("role", "status");
  const error = element("div", null, "workspace-error");
  error.setAttribute("role", "alert");
  const form = element("form", null, "workspace-form");
  const fields = element("div", null, "settings-limit-fields");
  const inputs = [
    ["fetch", tr("Одновременных загрузок", "Concurrent downloads"), 1, 8],
    ["analysis", tr("Одновременных ИИ-разборов", "Concurrent AI analyses"), 1, 4],
    ["telegramDelayMs", tr("Пауза между запусками запросов к Telegram, мс", "Minimum time between Telegram request starts, ms"), 100, 60000],
  ].map(([name, caption, min, max]) => field(fields, `${caption} (${min}–${max})`, "input",
    {id: "settings-limit-" + name, name, type: "number", min, max, step: 1, required: true}));
  const save = element("button", tr("Сохранить лимиты", "Save limits"), "primary");
  save.type = "submit";
  const retry = button(tr("Загрузить повторно", "Retry loading"), () => request());
  form.append(fields, save);
  const card = section(tr("Поиск вакансий", "Job search"), help, form, error, retry, status);
  let saved;
  let busy = false;

  function update() {
    save.disabled = busy || !saved || inputs.every(input => Number(input.value) === saved[input.name]);
    for (const input of inputs) input.disabled = busy;
    retry.hidden = busy || Boolean(saved);
    form.hidden = !saved;
  }

  async function request(limits) {
    if (busy || !isCurrent()) return;
    busy = true;
    update();
    error.textContent = "";
    status.textContent = limits ? tr("Сохраняем…", "Saving…") : tr("Загружаем лимиты…", "Loading limits…");
    try {
      const result = limits ? await invoke("set_search_limits", {limits}) : await invoke("search_limits");
      if (!isCurrent()) return;
      saved = result;
      for (const input of inputs) input.value = String(saved[input.name]);
      status.textContent = limits ? tr("Лимиты сохранены.", "Limits saved.") : "";
    } catch (cause) {
      if (!isCurrent()) return;
      status.textContent = "";
      error.textContent = providerError(cause, lang);
    } finally {
      busy = false;
      if (isCurrent()) update();
    }
  }

  form.oninput = () => {
    error.textContent = status.textContent = "";
    update();
  };
  form.onsubmit = event => {
    event.preventDefault();
    if (save.disabled) return;
    return request(Object.fromEntries(inputs.map(input => [input.name, Number(input.value)])));
  };
  void request();
  return card;
}

function settingsTabs(content, lang, initial, {createPerformance, refreshAi, refreshLogs}) {
  const tr = (ru, en) => lang === "en" ? en : ru;
  const bar = element("div", null, "section-navigation settings-tabs");
  bar.setAttribute("role", "tablist");
  bar.setAttribute("aria-label", text(lang, "settings"));
  content.append(bar);
  const tabs = [
    ["general", tr("Общие", "General")],
    ["connections", tr("Подключения", "Connections")],
    ["ai", tr("ИИ и расшифровка", "AI and transcription")],
    ["performance", tr("Производительность", "Performance")],
    ["logs", tr("Логи", "Logs")],
  ].map(([id, caption], index) => {
    const tab = button(caption, () => select(index));
    const panel = element("div", null, "settings-panel settings-" + id);
    tab.id = "settings-tab-" + id;
    panel.id = "settings-panel-" + id;
    tab.setAttribute("role", "tab");
    tab.setAttribute("aria-controls", panel.id);
    panel.setAttribute("role", "tabpanel");
    panel.setAttribute("aria-labelledby", tab.id);
    tab.onkeydown = event => {
      const next = {Home: 0, End: tabs.length - 1, ArrowRight: (index + 1) % tabs.length,
        ArrowLeft: (index + tabs.length - 1) % tabs.length}[event.key];
      if (next == null || event.altKey || event.ctrlKey || event.metaKey) return;
      event.preventDefault();
      select(next);
      tabs[next].tab.focus();
    };
    bar.append(tab);
    content.append(panel);
    return {id, tab, panel};
  });
  function select(index, errorMessage) {
    // Keep the forms mounted so changing tabs never resets an edit or restarts a sign-in.
    tabs.forEach(({tab, panel}, i) => {
      tab.setAttribute("aria-selected", String(i === index));
      tab.tabIndex = i === index ? 0 : -1;
      panel.hidden = i !== index;
    });
    const {id, panel} = tabs[index];
    if (id === "performance" && !panel.children.length) panel.append(createPerformance());
    if (id === "ai") refreshAi(panel);
    if (id === "logs") void refreshLogs(errorMessage);
  }
  function openLogs(errorMessage) {
    const index = tabs.findIndex(({id}) => id === "logs");
    select(index, errorMessage);
    tabs[index].tab.focus();
    tabs[index].tab.scrollIntoView({block: "start"});
  }
  select(tabs.findIndex(({id}) => id === initial));
  return {openLogs, ...Object.fromEntries(tabs.map(({id, panel}) => [id, panel]))};
}

function careerAssistSettings({lang, invoke, isCurrent}) {
  const tr = (ru, en) => lang === "en" ? en : ru;
  const state = catalogV3Exchange(invoke);
  const status = element("p");
  status.setAttribute("role", "status");
  const error = element("p", null, "workspace-error");
  error.setAttribute("role", "alert");
  const help = element("p");
  help.id = "careerassist-exchange-help";
  let checking = false, checkFailed = false;
  const access = button("", () => {
    if (state.connected || state.remembered || state.signingIn) return state.logout();
    return checkFailed ? check() : state.login(lang);
  });
  const toggle = button("", () => {
    if (state.automatic) return state.setExchange(false);
    if (checkFailed || state.remembered && !state.connected) return check();
    if (state.connected) return state.setExchange(true);
  });
  toggle.setAttribute("aria-describedby", help.id);
  const card = section("CareerAssist", help, access, toggle, status, error);
  card.className += " settings-jobassist";

  async function check() {
    checking = true;
    checkFailed = false;
    refresh();
    try {
      await state.refresh();
      card.hidden = !state.available;
    } catch {
      checkFailed = true;
    } finally {
      checking = false;
      refresh();
      if (isCurrent()) catalogExchange(invoke).changed?.();
    }
  }

  function refresh() {
    if (!isCurrent()) return;
    const {connected, signingIn, remembered, changing, automatic, running, result} = state;
    const offline = !connected && remembered;
    const retry = tr("Повторить проверку", "Retry connection");
    access.disabled = checking || changing;
    access.textContent = signingIn ? tr("Отменить вход", "Cancel sign-in")
      : connected || remembered ? tr("Выйти", "Sign out")
      : checkFailed ? retry : tr("Авторизоваться в CareerAssist", "Sign in to CareerAssist");
    access.className = connected || remembered || signingIn ? "" : "primary";
    toggle.disabled = checking || changing || signingIn || (!connected && !offline);
    toggle.textContent = automatic ? tr("Отключить обмен вакансиями", "Disable vacancy exchange")
      : offline || (checkFailed && connected) ? retry
      : tr("Включить обмен вакансиями", "Enable vacancy exchange");
    toggle.className = (connected && !automatic) || offline ? "primary" : "";
    help.textContent = connected ? tr(
      "Каждые 5 минут CareerAssist получает вакансии и автоматически публикует новые результаты поиска по расписанию с hh.ru, Greenhouse и Lever. Делитесь только разрешёнными объявлениями без контактов и личных данных. При закрытии приложения обмен остановится.",
      "Every 5 minutes, CareerAssist imports new vacancies and shares new scheduled search results from hh.ru, Greenhouse and Lever without manual review. Only share listings you have permission to publish and that contain no personal data. Exchange stops when you close the app.")
      : tr("Войдите, чтобы обмениваться вакансиями с другими пользователями.",
        "Sign in to exchange vacancies with other users.");
    status.textContent = checking ? tr("Проверяем подключение…", "Checking connection…")
      : signingIn ? tr("Подтвердите вход в браузере.", "Confirm sign-in in your browser.")
      : offline ? tr("Не удалось проверить сохранённый вход. Проверьте сеть и доступ к системному хранилищу.",
        "Could not verify your saved sign-in. Check your connection and system keychain.")
      : automatic && running ? tr("Идёт синхронизация…", "Syncing…")
      : automatic && result ? tr(`Добавлено вакансий — ${result.imported}, опубликовано — ${result.published}.`,
        `Vacancies imported — ${result.imported}, published — ${result.published}.`)
      : connected && !remembered ? tr("Вход действует до закрытия приложения. Не удалось сохранить его на устройстве.",
        "Sign-in lasts until you close the app. It could not be saved on this device.") : "";
    const errors = {
      unauthorized: tr("Сеанс истёк. Войдите снова.", "Session expired. Sign in again."),
      login_failed: tr("Не удалось войти через сайт. Попробуйте снова.", "Website sign-in failed. Try again."),
      login_timeout: tr("Время входа истекло. Попробуйте снова.", "Sign-in timed out. Try again."),
      login_cancelled: tr("Вход отменён.", "Sign-in cancelled."),
      stop_failed: tr("Автообмен остановлен на устройстве. Не удалось подтвердить отключение на сайте.",
        "Automatic exchange stopped on this device. The site did not confirm disconnection."),
      storage: tr("Не удалось удалить сохранённый вход. Отключите приложение в аккаунте на сайте.",
        "Could not remove the saved sign-in. Disconnect this app from your account on the website."),
      logout_unconfirmed: tr("Вы вышли на устройстве. Проверьте подключение в аккаунте на сайте.",
        "Signed out locally. Check connected apps in your account on the website."),
      consent_required: tr("Включите обмен вакансиями снова.", "Enable vacancy exchange again."),
      v2_active: tr("Сначала остановите обмен jobAssist в настройках.", "Stop jobAssist exchange in Settings first."),
      cursor_expired: tr("Обмен остановлен. Включите его снова.",
        "Exchange stopped. Enable it again."),
      rate_limited: tr("Слишком много запросов. Подождите пять минут.", "Too many requests. Wait five minutes."),
    };
    error.textContent = checkFailed ? tr("Не удалось проверить подключение.", "Could not check the connection.")
      : !state.error ? "" : errors[state.error] || (state.automatic
      ? tr("Не удалось синхронизировать. Повторим через пять минут.", "Sync failed. Retrying in five minutes.")
      : tr("Не удалось выполнить запрос. Попробуйте снова.", "Request failed. Try again."));
  }
  state.changed = () => {
    checkFailed = false;
    refresh();
  };
  return {card, ready: check()};
}

function jobAssistSettings({lang, invoke, isCurrent, openJobAssist, careerAssist}) {
  const tr = (ru, en) => lang === "en" ? en : ru;
  const exchange = catalogExchange(invoke);
  const account = element("strong");
  account.setAttribute("role", "status");
  const help = element("p");
  help.id = "jobassist-exchange-help";
  const actions = element("div", null, "actions");
  const status = element("p");
  status.setAttribute("role", "status");
  const error = element("p", null, "workspace-error");
  error.setAttribute("role", "alert");
  const connect = button(tr("Подключить jobAssist", "Connect jobAssist"), () => exchange.signInViaWebsite(lang));
  connect.className = "primary";
  const cancel = button(tr("Отменить вход", "Cancel sign-in"), exchange.cancelLogin);
  const toggle = button("", () => exchange.enabled ? exchange.stop() : exchange.enable());
  toggle.setAttribute("aria-describedby", help.id);
  const sync = button(tr("Синхронизировать сейчас", "Sync now"), exchange.sync);
  const catalog = button(tr("Открыть каталог", "Open catalog"), openJobAssist);
  const disconnect = button(tr("Отключить jobAssist", "Disconnect jobAssist"), exchange.signOut);
  const retry = button(tr("Проверить подключение", "Retry loading connection"), () => exchange.restore());
  actions.append(connect, cancel, retry, toggle, sync, catalog, disconnect);
  const card = section("jobAssist", account, help, actions, status, error);
  card.className += " settings-legacy-jobassist";
  function refresh() {
    if (!isCurrent()) return;
    const {connected, enabled, email} = catalogStatus(invoke);
    const waiting = Boolean(exchange.loginAttempt);
    account.textContent = exchange.restoring ? tr("Проверяем подключение…", "Loading connection…")
      : exchange.restoreError ? tr("Не удалось проверить подключение", "Could not load connection")
      : exchange.signingOut ? tr("Отключаем jobAssist…", "Disconnecting jobAssist…")
      : waiting ? tr("Завершите вход в браузере", "Finish signing in in your browser")
      : connected ? email || tr("Аккаунт подключён", "Connected")
      : tr("Вход не выполнен", "Signed out");
    help.textContent = connected ? tr(
      "При включённом обмене каждые 5 минут CareerAssist загружает вакансии из каталога и публикует на сайте новые вакансии из вашей коллекции. Название, компанию, описание и ссылку увидят все пользователи сайта.",
      "With exchange enabled, CareerAssist imports jobs every 5 minutes and shares new jobs from your collection. All site users can see the title, company, description and link.")
      : text(lang, "jobAssistHelp");
    // Keep existing v2 accounts manageable until sign-out.
    card.hidden = !careerAssist.hidden && !connected && !waiting && !exchange.restoreError && !exchange.signingOut && !exchange.error;
    connect.hidden = !careerAssist.hidden || connected || waiting || Boolean(exchange.restoreError);
    retry.hidden = !exchange.restoreError;
    connect.disabled = exchange.signingOut || exchange.restoring;
    catalog.disabled = disconnect.disabled = exchange.signingOut;
    cancel.hidden = !waiting;
    catalog.hidden = toggle.hidden = disconnect.hidden = !connected;
    toggle.disabled = exchange.signingOut || (!enabled && exchange.running);
    toggle.textContent = enabled ? tr("Выключить обмен", "Disable exchange") : tr("Включить обмен", "Enable exchange");
    sync.hidden = !enabled;
    sync.disabled = exchange.running;
    const when = exchange.lastSync && new Date(exchange.lastSync).toLocaleString(lang);
    status.textContent = !connected ? "" : exchange.running ? tr("Идёт синхронизация…", "Syncing…")
      : when ? tr(`Последняя синхронизация — ${when}.`, `Last synced ${when}.`)
      : tr("Синхронизаций пока не было.", "No syncs yet.");
    const cause = exchange.restoreError || exchange.loginError || exchange.error;
    error.textContent = cause ? providerError(cause, lang) : "";
  }
  exchange.changed = refresh;
  refresh();
  return card;
}

export async function renderSettings({toolbar, content, lang, invoke, isCurrent, settings, onLanguageChange, onAnalysisChanged,
  focusAi, focusRecording, onBackup, onCheckUpdates,
  focusTranscription, onWhisperInstallComplete, focusGmail, syncGmail, openGmail, focusJobAssist, openJobAssist,
  focusHh, registerHhRefresh, onHhChange, openTracker, focusLinkedIn, openLinkedInSearch, openLinkedInIntake}) {
  const t = key => text(lang, key);
  const tr = (ru, en) => lang === "en" ? en : ru;
  const heading = document.createElement("h1");
  heading.textContent = t("settings");
  toolbar.append(heading);
  content.className = "settings-page";
  const initial = focusGmail || focusHh || focusLinkedIn || focusJobAssist ? "connections"
    : focusAi || focusTranscription || focusRecording ? "ai" : "general";
  const usage = tokenUsageCard({lang, invoke, isCurrent});
  const recording = recordingSettings({lang, invoke, isCurrent, focusRecording});
  const diagnostics = diagnosticLogsCard({lang, invoke, isCurrent});
  const {general, connections, ai, logs, openLogs} = settingsTabs(content, lang, initial, {
    createPerformance: () => performanceSettings({lang, invoke, isCurrent}),
    refreshAi(panel) {
      void usage.refresh();
      recording.activate(panel);
    },
    refreshLogs: diagnostics.refresh,
  });
  logs.append(diagnostics.card);

  const themeOptions = Object.entries(themes).map(([id, name]) => [id, t(name)]);
  const languages = [["ru", "Русский", "ru"], ["en", "English", "en"]];
  const languageField = selectField("settings-language", t("language"), languages, lang, onLanguageChange);
  const languageSelect = languageField.querySelector("select");
  const appearance = section(t("appearance"),
    selectField("settings-theme", t("theme"), themeOptions, settings.theme, settings.setTheme),
    languageField);
  appearance.className += " settings-appearance";
  general.append(appearance);
  const maintenance = element("section", null, "card settings-maintenance");
  for (const [title, description, caption, action] of [
    [t("backups"), t("backupHelp"), tr("Управление копиями", "Manage backups"), onBackup],
    [t("updates"), tr("Узнайте, доступна ли новая версия приложения.", "See if a newer version of CareerAssist is available."),
      t("checkUpdates"), onCheckUpdates],
  ]) {
    const row = element("div", null, "settings-action");
    const info = element("div");
    info.append(element("h2", title), element("p", description));
    row.append(info, button(caption, action));
    maintenance.append(row);
  }
  general.append(maintenance);

  const controls = createProviderFields(lang, true);
  const {request, status} = controls;
  request.textContent = t("checkAi");
  const keyHelp = document.createElement("p");
  keyHelp.id = "settings-ai-key-help";
  keyHelp.textContent = t("aiKeySession");
  controls.key.setAttribute("aria-describedby", keyHelp.id);
  let saveRequest = 0;
  const provider = bindProvider(controls,
    {invoke, lang, isCurrent, aiPreferences: settings.aiPreferences, managePreferences: true, showAccount: true,
      onBusy: busy => { languageSelect.disabled = busy; }},
    async () => {
      const current = ++saveRequest;
      keyHelp.hidden = controls.keyField.hidden;
      status.textContent = "";
      try {
        const saved = settings.setAiPreferences(provider.preferences());
        onAnalysisChanged?.();
        await saved;
      } catch {
        if (current === saveRequest && isCurrent()) status.textContent = t("settingsSaveFailed");
      }
    });
  keyHelp.hidden = controls.keyField.hidden;

  request.onclick = async () => {
    if (request.disabled || !isCurrent()) return;
    const options = provider.options();
    if (!options) return;
    provider.setBusy(true);
    status.textContent = t("checkingAi");
    try {
      await invoke("ai_test_connection", options);
      if (isCurrent()) status.textContent = t("aiConnected");
    } catch (cause) {
      if (isCurrent()) status.textContent = providerError(cause, lang);
    } finally {
      provider.setBusy(false);
      if (isCurrent() && !ai.hidden) void usage.refresh();
    }
  };
  const help = document.createElement("p");
  help.textContent = t("checkAiHelp");
  const actions = document.createElement("div");
  actions.className = "actions";
  actions.append(request);
  const gmail = section("Gmail");
  gmail.className += " settings-gmail";
  const gmailTitle = gmail.querySelector("h2");
  gmailTitle.id = "settings-gmail-title";
  gmailTitle.tabIndex = -1;
  const {card: careerAssist, ready: exchangeReady} = careerAssistSettings({lang, invoke, isCurrent});
  const jobAssist = jobAssistSettings({lang, invoke, isCurrent, openJobAssist, careerAssist});
  const platforms = section(lang === "en" ? "Job sites" : "Площадки");
  platforms.className += " settings-platforms";
  const sites = platforms.querySelector("div");
  const hh = element("section", null, "hh-account");
  const hhTitle = element("h3", "hh.ru");
  hhTitle.id = "settings-hh-title";
  hhTitle.tabIndex = -1;
  hh.append(hhTitle);
  const linkedIn = element("section", null, "settings-linkedin");
  const linkedInTitle = element("h3", "LinkedIn");
  linkedInTitle.id = "settings-linkedin-title";
  linkedInTitle.tabIndex = -1;
  linkedIn.append(linkedInTitle);
  const setup = element("div", null, "browser-setup");
  sites.append(setup, hh, linkedIn);
  connections.append(careerAssist, jobAssist, gmail, platforms);
  ai.append(recording.card, section(t("aiConnection"), ...controls.fields, keyHelp, help, actions, status),
    transcriptionSettings({lang, invoke, isCurrent, focusTranscription, onWhisperInstallComplete, panel: ai}),
    usage.card);
  renderBrowserSetup({content: setup, lang, invoke, isCurrent, openLogs});
  void renderHhSettings({content: hh, lang, invoke, isCurrent, registerHhRefresh, onHhChange, openTracker});
  void renderLinkedInSettings({content: linkedIn, lang, invoke, isCurrent, openLinkedInSearch, openLinkedInIntake});
  if (focusJobAssist) void exchangeReady.then(() => {
    if (!isCurrent() || connections.hidden) return;
    const target = (jobAssist.hidden ? careerAssist : jobAssist).querySelector("h2");
    target.tabIndex = -1;
    target.focus();
    target.scrollIntoView({block: "start"});
  });
  if ((focusHh || focusLinkedIn) && isCurrent()) {
    const target = focusLinkedIn ? linkedInTitle : hhTitle;
    target.focus();
    target.scrollIntoView({block: "start"});
  }
  const refreshGmail = await renderGmailSettings({content: gmail.querySelector("div"), lang, invoke, isCurrent,
    sync: syncGmail, openReplies: openGmail});
  if (focusGmail && isCurrent() && !connections.hidden) {
    gmailTitle.focus();
    gmailTitle.scrollIntoView({block: "start"});
  }
  return refreshGmail;
}
