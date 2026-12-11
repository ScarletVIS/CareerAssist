import {bindProvider, createProviderFields, providerError} from "./ai-draft.mjs";
import {text} from "../i18n.mjs";

const themes = {system: "systemTheme", light: "lightTheme", dark: "darkTheme"};
const themeKey = "careerassist.theme";
const vacancyLayoutKey = "careerassist.vacancyLayout";
const aiPreferencesKey = "careerassist.aiPreferences";
const telegramAnalysisKey = "careerassist.telegramAnalysisChannels";

function publicAiPreferences(data) {
  return {
    provider: ["ollama", "codex", "claude"].includes(data?.provider) ? data.provider : "ollama",
    models: {
      ollama: typeof data?.models?.ollama === "string" ? data.models.ollama : "",
      claude: typeof data?.models?.claude === "string" ? data.models.claude : "",
    },
  };
}

export function openSettings(storage, root) {
  let storedAi;
  try { storedAi = JSON.parse(storage.getItem(aiPreferencesKey)); }
  catch { storedAi = null; }
  const savedAi = publicAiPreferences(storedAi);
  let lastSavedAi = JSON.stringify(savedAi);
  let aiPreferences = {...savedAi, apiKey: ""};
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
      if (serialized !== lastSavedAi) {
        storage.setItem(aiPreferencesKey, serialized);
        lastSavedAi = serialized;
      }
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

export function renderSettings({toolbar, content, lang, invoke, isCurrent, settings, onLanguageChange}) {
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

  const controls = createProviderFields(lang);
  const {request, status} = controls;
  request.textContent = t("checkAi");
  const keyHelp = document.createElement("p");
  keyHelp.id = "settings-ai-key-help";
  keyHelp.textContent = t("aiKeySession");
  controls.key.setAttribute("aria-describedby", keyHelp.id);
  const provider = bindProvider(controls,
    {invoke, lang, isCurrent, aiPreferences: settings.aiPreferences, managePreferences: true, showAccount: true,
      onBusy: busy => { languageSelect.disabled = busy; }},
    () => {
      keyHelp.hidden = controls.keyField.hidden;
      try {
        settings.setAiPreferences(provider.preferences());
        status.textContent = "";
      } catch {
        status.textContent = t("settingsSaveFailed");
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
  content.append(appearance, section(t("aiConnection"), ...controls.fields, keyHelp, help, actions, status));
}
