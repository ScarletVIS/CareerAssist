import {bindProvider, createProviderFields, providerError, providerNames} from "./ai-draft.mjs";
import {renderGmailSettings} from "./gmail.mjs";
import {element} from "./application-fields.mjs";
import {renderBrowserSetup} from "./browser-settings.mjs";
import {renderLinkedInSettings} from "./linkedin-account.mjs";
import {renderHhSettings} from "./hh-sync.mjs";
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
  const storedTheme = storage.getItem(themeKey);
  let theme = Object.hasOwn(themes, storedTheme) ? storedTheme : "system";
  let vacancyLayout = storage.getItem(vacancyLayoutKey) === "cards" ? "cards" : "list";
  root.dataset.theme = theme;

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

function transcriptionSettings({lang, invoke, isCurrent, focusTranscription, onWhisperInstallComplete}) {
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
  const manual = document.createElement("details");
  manual.className = "settings-whisper-manual";
  manual.hidden = true;
  const manualTitle = document.createElement("summary");
  manualTitle.textContent = t("whisperManualSetup");
  const controls = document.createElement("div");
  controls.className = "workspace-form";
  manual.append(manualTitle, controls);
  const command = pathField("executable", "whisperExecutable", "chooseWhisperExecutable");
  const model = pathField("model", "whisperModelPath", "chooseWhisperModel");
  const saveActions = document.createElement("div");
  saveActions.className = "actions";
  saveActions.append(save);
  controls.append(help, command.field, model.field, saveActions);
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
    if (!saved || loadFailed) manual.open = !next.installSupported || loadFailed;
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
      manual.open = false;
      title.focus();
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
    if (focusTranscription && !card.hidden) {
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

export async function renderSettings({toolbar, content, lang, invoke, isCurrent, settings, onLanguageChange,
  focusTranscription, onWhisperInstallComplete, focusGmail, syncGmail, openGmail,
  focusHh, registerHhRefresh, onHhChange, openTracker, focusLinkedIn, openLinkedInSearch, openLinkedInIntake}) {
  const t = key => text(lang, key);
  const heading = document.createElement("h1");
  heading.textContent = t("settings");
  toolbar.append(heading);
  content.className = "settings-page";

  const themeOptions = Object.entries(themes).map(([id, name]) => [id, t(name)]);
  const languages = [["ru", "Русский", "ru"], ["en", "English", "en"]];
  const languageField = selectField("settings-language", t("language"), languages, lang, onLanguageChange);
  const languageSelect = languageField.querySelector("select");
  const appearance = section(t("appearance"),
    selectField("settings-theme", t("theme"), themeOptions, settings.theme, settings.setTheme),
    languageField);
  appearance.className += " settings-appearance";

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
        await settings.setAiPreferences(provider.preferences());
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
  content.append(appearance, transcriptionSettings({lang, invoke, isCurrent, focusTranscription, onWhisperInstallComplete}),
    section(t("aiConnection"), ...controls.fields, keyHelp, help, actions, status), gmail, platforms);
  renderBrowserSetup({content: setup, lang, invoke, isCurrent});
  void renderHhSettings({content: hh, lang, invoke, isCurrent, registerHhRefresh, onHhChange, openTracker});
  void renderLinkedInSettings({content: linkedIn, lang, invoke, isCurrent, openLinkedInSearch, openLinkedInIntake});
  if ((focusHh || focusLinkedIn) && isCurrent()) {
    const target = focusLinkedIn ? linkedInTitle : hhTitle;
    target.focus();
    target.scrollIntoView({block: "start"});
  }
  const refreshGmail = await renderGmailSettings({content: gmail.querySelector("div"), lang, invoke, isCurrent,
    sync: syncGmail, openReplies: openGmail});
  if (focusGmail && isCurrent()) {
    gmailTitle.focus();
    gmailTitle.scrollIntoView({block: "start"});
  }
  return refreshGmail;
}
