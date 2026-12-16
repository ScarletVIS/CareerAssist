import {configuredProviderOptions, providerError} from "./ai-draft.mjs";
import {setSelectOptions, setSelectDisabled} from "./paged-select.mjs";

// Keep chat choices separate from the models used for background tasks.
export function createChatModel(invoke, getPreferences, onChange) {
  const field = document.createElement("label");
  field.className = "experience-chat-model";
  const name = document.createElement("span");
  const select = document.createElement("select");
  const input = document.createElement("input");
  input.spellcheck = false;
  input.autocomplete = "off";
  input.maxLength = 200;
  field.append(name, select, input);
  const status = document.createElement("small");
  status.setAttribute("role", "status");
  status.className = "experience-chat-model-status";
  let request = 0, provider, configured, override, loading = false, missingModel, warning;
  select.onchange = input.oninput = () => {
    override = provider === "codex" ? select.value : input.value;
    if (missingModel) status.textContent = override === missingModel ? warning : "";
    onChange();
  };

  async function activate(lang) {
    const current = ++request;
    const prefs = getPreferences();
    const saved = prefs?.models?.[prefs.provider]?.trim() ?? "";
    if (provider !== prefs?.provider || configured !== saved) override = undefined;
    provider = prefs?.provider;
    configured = saved;
    const automatic = lang === "en" ? "Automatic" : "Автоматически";
    const label = lang === "en" ? "Chat model" : "Модель чата";
    warning = lang === "en" ? "Model missing from the account’s list." : "Модели нет в списке аккаунта.";
    name.textContent = {codex:"Codex", claudeCode:"Claude Code", claude:"Claude API", ollama:"Ollama"}[provider];
    field.hidden = !provider;
    input.hidden = provider === "codex";
    if (provider !== "codex") setSelectOptions(select, [], {lang, label});
    select.hidden = !input.hidden;
    input.setAttribute("aria-label", label);
    select.setAttribute("aria-label", label);
    status.textContent = "";
    missingModel = "";
    loading = false;
    if (provider !== "codex") {
      input.value = override ?? saved;
      input.placeholder = provider === "claudeCode" ? automatic : lang === "en" ? "Model ID" : "ID модели";
      return;
    }
    const render = models => {
      const preferred = ["gpt-6.3-astra", "gpt-6.2-astra"].find(id => models.some(m => m.id === id));
      const value = override ?? (saved || preferred || "");
      const choices = [["", automatic], ...models.map(m => [m.id, m.displayName || m.id])];
      if (value && !models.some(m => m.id === value)) choices.push([value, value]);
      setSelectOptions(select, choices, {value, lang, label});
    };
    render([]);
    loading = true;
    status.textContent = lang === "en" ? "Loading models…" : "Загружаем модели…";
    try {
      const models = await invoke("ai_codex_models");
      if (current !== request) return;
      render(models);
      missingModel = models.some(m => m.id === select.value) ? "" : select.value;
      status.textContent = missingModel ? warning : "";
    } catch (cause) {
      if (current === request) status.textContent = providerError(cause, lang);
    } finally {
      if (current === request) {
        loading = false;
        onChange();
      }
    }
  }

  function options() {
    const prefs = getPreferences();
    if (!provider || provider !== prefs?.provider) return null;
    const model = provider === "codex" ? select.value : input.value;
    return configuredProviderOptions({...prefs, models:{[provider]:model}});
  }

  function setBusy(busy) {
    setSelectDisabled(select, busy || loading);
    input.disabled = busy;
  }
  return {field, status, activate, options, setBusy, get loading() { return loading; }};
}
