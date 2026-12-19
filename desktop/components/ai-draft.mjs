import {setSelectOptions, setSelectDisabled} from "./paged-select.mjs";
import {documentEdit} from "./document-edit.mjs";
import {restoreInterest} from "./application-interest.mjs";
import {readingButton} from "./document-reading.mjs";

export const providerNames = {ollama: "Ollama", codex: "OpenAI", claudeCode: "Anthropic", claude: "Anthropic"};

const accountCommands = {
  codex: {account: "ai_codex_account", login: "ai_login_codex", logout: "ai_logout_codex"},
  claudeCode: {account: "ai_claude_code_account", login: "ai_login_claude_code", logout: "ai_logout_claude_code"},
};

const labels = {
  ru: {
    title: "Предложить правку с ИИ", provider: "Провайдер", model: "Имя модели",
    apiKey: "Ключ Anthropic API",
    codex: "Установите официальный Codex CLI и нажмите «Войти через ChatGPT». Вход сохраняется в отдельном профиле Codex для CareerAssist.",
    claudeCode: "CareerAssist запускает установленный Claude Code. Войдите через Claude Code в отдельный профиль для CareerAssist. API-ключ не нужен. Можно указать имя или ID модели либо оставить поле пустым.",
    signingOut: "Выполняется выход…", signingIn: "Завершите вход в браузере…",
    accounts: {
      codex: {
        login: "Войти через ChatGPT", logout: "Выйти из Codex", signedOut: "Вы вышли из профиля Codex для CareerAssist.",
        signedIn: "Вход в Codex выполнен.", checkingAccount: "Проверяем аккаунт Codex…", noAccount: "Вход в ChatGPT не выполнен.",
        accountEmail: "Аккаунт ChatGPT", emailUnavailable: "Вход выполнен. Codex не сообщил адрес аккаунта.",
        accountUnavailable: "Не удалось получить данные аккаунта Codex.",
      },
      claudeCode: {
        login: "Войти через Claude Code", logout: "Выйти из Claude Code", signedOut: "Вы вышли из профиля Claude Code для CareerAssist.",
        signedIn: "Вход в Claude Code выполнен.", checkingAccount: "Проверяем аккаунт Claude Code…", noAccount: "Вход в Claude Code не выполнен.",
        accountEmail: "Аккаунт Claude Code", emailUnavailable: "Вход выполнен. Claude Code не сообщил адрес аккаунта.",
        accountUnavailable: "Не удалось получить данные аккаунта Claude Code.",
      },
    },
    codexModel: "Модель Codex", automatic: "Автоматически", checkingModels: "Загружаем модели…",
    modelNotListed: "Сохранённой модели нет в списке для этого аккаунта.",
    claude: "Введите ключ из Claude Console и ID доступной вам модели. Запрос оплачивается по тарифу API.",
    ollama: "Запустите Ollama на этом компьютере и укажите имя установленной локальной модели из ollama list.",
    send: {codex: "Отправить в OpenAI", claude: "Отправить в Anthropic", claudeCode: "Отправить в Anthropic", ollama: "Передать локальной модели"},
    response: "Предложенная правка", apply: "Применить к черновику", dismiss: "Удалить предложение", waiting: "Готовится правка…",
    ready: "Предложение готово. Проверьте факты перед применением.",
    unchanged: "ИИ вернул текст без изменений. Применять правку не нужно.",
    partial: "Часть правок готова. В следующих фрагментах сохранён исходный текст.",
    rejected: "Не удалось подготовить правку. Черновик остался без изменений.",
    reasons: {
      structure: "Не удалось сопоставить ответ с разделами резюме.",
      number: "Числа в ответе не совпадают с исходным текстом.",
      notes: "В ответ попали рабочие заметки.",
      attachment: "ИИ упомянул неподтверждённое вложение.",
      technology: "ИИ перенёс технологию из другого кейса.",
      context: "В ответе потерялись важные детали или изменилась связь между ними.",
    },
    changed: "Черновик изменился. Можно запросить новую правку.", applied: "Правка перенесена в черновик.",
    setup: "Подключите провайдера в разделе «Настройки» → «ИИ и расшифровка».",
    empty: "Введите текст документа.", needModel: "Введите имя модели.", needKey: "Введите ключ Anthropic API.",
    emptyReply: "Модель вернула пустой текст.", tooLong: "Сократите текст до 32 000 символов.",
  },
  en: {
    title: "Suggest an edit with AI", provider: "Provider", model: "Model name",
    apiKey: "Anthropic API key",
    codex: "Install the official Codex CLI and select Sign in with ChatGPT. Codex keeps a separate sign-in profile for CareerAssist.",
    claudeCode: "CareerAssist runs the installed Claude Code CLI. Sign in through Claude Code using a separate profile for CareerAssist. No API key is required. Enter a model alias or ID, or leave the field blank.",
    signingOut: "Signing out…", signingIn: "Complete sign-in in your browser…",
    accounts: {
      codex: {
        login: "Sign in with ChatGPT", logout: "Sign out of Codex", signedOut: "Signed out of the CareerAssist Codex profile.",
        signedIn: "Signed in to Codex.", checkingAccount: "Checking Codex account…", noAccount: "Not signed in to ChatGPT.",
        accountEmail: "ChatGPT account", emailUnavailable: "Signed in. Codex did not provide an email address.",
        accountUnavailable: "Could not read the Codex account.",
      },
      claudeCode: {
        login: "Sign in with Claude Code", logout: "Sign out of Claude Code", signedOut: "Signed out of the CareerAssist Claude Code profile.",
        signedIn: "Signed in to Claude Code.", checkingAccount: "Checking Claude Code account…", noAccount: "Not signed in to Claude Code.",
        accountEmail: "Claude Code account", emailUnavailable: "Signed in. Claude Code did not provide an email address.",
        accountUnavailable: "Could not read the Claude Code account.",
      },
    },
    codexModel: "Codex model", automatic: "Automatic", checkingModels: "Loading models…",
    modelNotListed: "The saved model is missing from this account’s list.",
    claude: "Enter your Claude Console key and an available model ID. API billing applies.",
    ollama: "Start Ollama on this computer and enter the installed local model name shown by ollama list.",
    send: {codex: "Send to OpenAI", claude: "Send to Anthropic", claudeCode: "Send to Anthropic", ollama: "Send to local model"},
    response: "Suggested edit", apply: "Apply to draft", dismiss: "Discard suggestion", waiting: "Preparing an edit…",
    ready: "Suggestion ready. Check the facts before applying it.",
    unchanged: "The AI returned the original text. There are no changes to apply.",
    partial: "Some edits are ready. These sections kept their original wording.",
    rejected: "No edits could be applied. Your draft is unchanged.",
    reasons: {
      structure: "The response could not be matched to the résumé sections.",
      number: "Numbers in the response differ from the draft.",
      notes: "The response included internal work notes.",
      attachment: "The AI mentioned an unconfirmed attachment.",
      technology: "The AI moved a technology from another case.",
      context: "The response lost important details or changed how they relate.",
    },
    changed: "The draft has changed. You can request a new suggestion.", applied: "Edit applied to draft.",
    setup: "Connect a provider under Settings → AI and transcription.",
    empty: "Enter document text.", needModel: "Enter a model name.", needKey: "Enter your Anthropic API key.",
    emptyReply: "The model returned an empty response.", tooLong: "Shorten the draft to 32,000 characters.",
  },
};

export function providerError(cause, lang) {
  const message = cause instanceof Error ? cause.message : String(cause);
  const [ru, en] = message.split(" / ");
  if (en && /[А-Яа-яЁё]/u.test(ru)) return lang === "en" ? en : ru;
  return message;
}

export function configuredProviderOptions(preferences) {
  const provider = preferences?.provider;
  const model = preferences?.models?.[provider]?.trim();
  if (provider === "codex" || provider === "claudeCode") return model ? {provider, model} : {provider};
  if (provider === "ollama" && model) return {provider, model};
  const apiKey = preferences?.apiKey?.trim();
  if (provider === "claude" && model && apiKey) return {provider, model, apiKey};
  return null;
}

export function bindProvider(controls, {invoke, lang, isCurrent, aiPreferences, managePreferences = false, showAccount = false, onBusy}, onChange = () => {}) {
  const {provider, model, key, request, status, help, modelField, keyField, account, login, logout, accountStatus, codexModel} = controls;
  const t = labels[lang] ?? labels.ru;
  const names = {
    ollama: aiPreferences?.models?.ollama ?? "",
    claude: aiPreferences?.models?.claude ?? "",
    claudeCode: aiPreferences?.models?.claudeCode ?? "",
    codex: aiPreferences?.models?.codex?.trim() ?? "",
  };
  let claudeKey = aiPreferences?.apiKey ?? "";
  let selected = aiPreferences?.provider ?? provider.value;
  let accountRequest = 0;
  let availableModels;
  provider.value = selected;

  function showModels() {
    if (!codexModel) return;
    const models = availableModels ?? [];
    const saved = names.codex;
    const missing = saved && !models.some(item => item.id === saved);
    const choices = [["", t.automatic], ...models.map(({id, displayName}) => [id, displayName])];
    if (missing) choices.push([saved, saved]);
    setSelectOptions(codexModel.select, choices, {lang, value: saved, label: t.codexModel});
    if (availableModels) modelStatus(missing ? t.modelNotListed : "");
  }

  function modelStatus(message) {
    if (!codexModel) return;
    codexModel.status.hidden = !message;
    codexModel.status.textContent = message;
  }

  async function refreshModels(relevant) {
    modelStatus(t.checkingModels);
    try {
      const models = await invoke("ai_codex_models");
      if (!relevant()) return;
      availableModels = models;
      showModels();
    } catch (cause) {
      if (relevant()) modelStatus(providerError(cause, lang));
    }
  }

  async function refreshAccount() {
    if (!showAccount) return;
    const current = ++accountRequest;
    const messages = t.accounts[selected];
    accountStatus.hidden = !messages;
    accountStatus.textContent = "";
    availableModels = undefined;
    showModels();
    modelStatus("");
    if (accountStatus.hidden) return;
    const relevant = () => isCurrent() && current === accountRequest;
    accountStatus.textContent = messages.checkingAccount;
    try {
      const result = await invoke(accountCommands[selected].account);
      if (relevant()) {
        accountStatus.textContent = !result.signedIn ? messages.noAccount
          : result.email ? `${messages.accountEmail} · ${result.email}` : messages.emailUnavailable;
        if (selected === "codex" && result.signedIn && codexModel) await refreshModels(relevant);
      }
    } catch (cause) {
      if (relevant()) accountStatus.textContent = `${messages.accountUnavailable} ${providerError(cause, lang)}`;
    }
  }

  function configure() {
    model.value = names[selected] ?? "";
    key.value = selected === "claude" ? claudeKey : "";
    modelField.hidden = selected === "codex";
    if (codexModel) codexModel.field.hidden = selected !== "codex";
    keyField.hidden = selected !== "claude";
    const messages = t.accounts[selected];
    account.hidden = !messages;
    if (messages) {
      login.textContent = messages.login;
      logout.textContent = messages.logout;
    }
    model.placeholder = selected === "claudeCode" ? t.automatic : "";
    help.textContent = t[selected];
    if (!managePreferences) request.textContent = t.send[selected];
    refreshAccount();
  }
  configure();
  provider.onchange = () => {
    if (selected !== "codex") names[selected] = model.value;
    if (managePreferences && selected === "claude") claudeKey = key.value;
    selected = provider.value;
    configure();
    onChange();
  };
  model.oninput = () => onChange();
  if (codexModel) codexModel.select.onchange = () => {
    names.codex = codexModel.select.value;
    showModels();
    onChange();
  };
  if (managePreferences) key.oninput = () => onChange();

  function setBusy(busy) {
    for (const control of [request, provider, model, key, login, logout]) control.disabled = busy;
    if (codexModel) setSelectDisabled(codexModel.select, busy);
    onBusy?.(busy);
  }
  async function authenticate(action) {
    const commands = accountCommands[selected];
    if (request.disabled || !commands || !isCurrent()) return;
    const messages = t.accounts[selected];
    setBusy(true);
    status.textContent = action === "login" ? t.signingIn : t.signingOut;
    if (showAccount) {
      ++accountRequest;
      accountStatus.textContent = "";
      availableModels = undefined;
      showModels();
      modelStatus("");
    }
    try {
      await invoke(commands[action]);
      if (isCurrent()) status.textContent = action === "login" ? messages.signedIn : messages.signedOut;
    } catch (cause) {
      if (isCurrent()) status.textContent = providerError(cause, lang);
    } finally {
      setBusy(false);
      if (isCurrent()) await refreshAccount();
    }
  }
  login.onclick = () => authenticate("login");
  logout.onclick = () => authenticate("logout");
  function options() {
    if (!accountCommands[selected] && !model.value.trim()) {
      status.textContent = t.needModel;
      model.focus();
      return null;
    }
    if (selected === "claude" && !key.value.trim()) {
      status.textContent = t.needKey;
      key.focus();
      return null;
    }
    return {provider:selected, model:(selected === "codex" ? names.codex : model.value.trim()) || null,
      apiKey:selected === "claude" ? key.value.trim() : null};
  }
  function preferences() {
    return {
      provider: selected,
      models: {
        ollama: (selected === "ollama" ? model.value : names.ollama).trim(),
        claude: (selected === "claude" ? model.value : names.claude).trim(),
        claudeCode: (selected === "claudeCode" ? model.value : names.claudeCode).trim(),
        codex: names.codex,
      },
      apiKey: (selected === "claude" ? key.value : claudeKey).trim(),
    };
  }
  return {setBusy, options, preferences};
}

function el(tag, value) {
  const item = document.createElement(tag);
  if (value !== undefined) item.textContent = value;
  return item;
}
function field(title, input) {
  const label = el("label", title);
  label.append(input);
  return label;
}

export function createProviderFields(lang, showCodexModel = false) {
  const t = labels[lang] ?? labels.ru;
  const provider = el("select");
  for (const [id, title] of [["ollama", "Ollama · localhost"], ["codex", "OpenAI · Codex"],
    ["claudeCode", "Anthropic · Claude Code"], ["claude", "Anthropic · Claude API"]]) {
    provider.add(new Option(title, id));
  }
  const model = el("input");
  const key = el("input");
  key.type = "password";
  for (const input of [model, key]) {
    input.autocomplete = "off";
    input.spellcheck = false;
    input.addEventListener("keydown", event => {
      if (event.key === "Enter") event.preventDefault();
    });
  }
  const keyField = field(t.apiKey, key);
  const modelField = field(t.model, model);
  const help = el("p");
  const login = el("button");
  const logout = el("button");
  login.type = logout.type = "button";
  const account = el("div");
  account.className = "actions";
  account.append(login, logout);
  const accountStatus = el("p");
  accountStatus.className = "codex-account";
  accountStatus.setAttribute("role", "status");
  accountStatus.hidden = true;
  const request = el("button");
  request.type = "button";
  const status = el("p");
  status.setAttribute("role", "status");
  const fields = [field(t.provider, provider), help, accountStatus, account, modelField, keyField];
  let codexModel;
  if (showCodexModel) {
    const select = el("select");
    const modelStatus = el("small");
    modelStatus.id = "settings-codex-model-status";
    modelStatus.hidden = true;
    modelStatus.setAttribute("role", "status");
    select.setAttribute("aria-describedby", modelStatus.id);
    const pickerField = field(t.codexModel, select);
    codexModel = {select, field:pickerField, status:modelStatus};
    fields.push(pickerField, modelStatus);
  }
  return {provider, model, key, account, login, logout, modelField, keyField, help, request, status, accountStatus,
    codexModel, fields};
}

export function createRewriteState(body, proposal = "", issues = []) {
  return {original: proposal ? body : undefined, proposal, issues, pending: false, message: "", error: false, events: new EventTarget()};
}

function reviewMessage(state, t) {
  if (state.message) return state.message;
  if (!state.issues.length) return state.proposal ? t.ready : "";
  const summary = state.proposal ? t.partial : t.rejected;
  const groups = new Map();
  for (const {title, reason} of state.issues) {
    if (!groups.has(reason)) groups.set(reason, []);
    if (title) groups.get(reason).push(title);
  }
  const lines = [summary];
  for (const [reason, titles] of groups) {
    const detail = Object.hasOwn(t.reasons, reason) ? t.reasons[reason] : t.reasons.structure;
    lines.push(titles.length ? `• ${titles.join(", ")} — ${detail}` : detail);
  }
  return lines.join("\n");
}

export function createAiDraft(draft, ctx, state) {
  const {invoke, lang, isCurrent, aiPreferences, signal, onInput, onChange, onPreview} = ctx;
  const t = labels[lang] ?? labels.ru;
  const actions = el("div");
  actions.className = "actions document-ai-actions";
  const request = el("button", t.title);
  request.type = "button";
  const status = el("p");
  status.setAttribute("role", "status");
  status.tabIndex = -1;
  status.setAttribute("aria-atomic", "true");
  actions.append(request, status);
  const result = el("section");
  result.className = "document-ai-proposal";
  const proposal = el("div");
  proposal.className = "document-prose";
  proposal.tabIndex = 0;
  proposal.setAttribute("role", "region");
  proposal.setAttribute("aria-label", t.response);
  const apply = el("button", t.apply);
  apply.type = "button";
  const dismiss = el("button", t.dismiss);
  dismiss.type = "button";
  const resultActions = el("div");
  resultActions.className = "actions";
  resultActions.append(apply, dismiss, readingButton(() => state.proposal, {
    kind: ctx.kind ?? "text", lang, title: t.response, sources: ctx.sources,
  }));
  result.append(el("h3", t.response), proposal, resultActions);

  function render() {
    if (!isCurrent()) return;
    request.disabled = apply.disabled = dismiss.disabled = state.pending;
    request.textContent = state.pending ? t.waiting : t.title;
    const message = reviewMessage(state, t);
    status.setAttribute("data-state", state.error ? "error" : state.issues.length ? "warning" : "info");
    if (status.textContent !== message) status.textContent = message;
    if (proposal.textContent !== state.proposal) proposal.textContent = state.proposal;
    result.hidden = !state.proposal;
    onPreview?.(!result.hidden);
  }
  function publish() {
    onChange?.();
    state.events.dispatchEvent(new Event("change"));
  }
  function clear(message = "") {
    state.original = undefined;
    state.proposal = "";
    state.issues = [];
    state.message = message;
    state.error = false;
  }
  function showMessage(message, focusDraft = false) {
    state.message = message;
    publish();
    if (focusDraft) draft.focus();
  }

  state.events.addEventListener("change", render, {signal});
  render();
  draft.addEventListener("input", () => {
    if (!isCurrent()) return;
    onInput?.(draft.value);
    if (state.original !== undefined) clear(t.changed);
    publish();
  }, {signal});
  async function requestEdit() {
    if (state.pending || !isCurrent()) return;
    clear();
    if (!draft.value.trim()) { showMessage(t.empty, true); return; }
    if (Array.from(draft.value).length > 32_000) { showMessage(t.tooLong, true); return; }
    const options = configuredProviderOptions(aiPreferences);
    if (!options) { showMessage(t.setup); return; }
    const source = draft.value;
    state.original = source;
    state.pending = true;
    showMessage(t.waiting);
    try {
      const edit = documentEdit(source, ctx.kind, ctx.sources);
      const args = {model: null, apiKey: null, ...options, text: edit.text, language: lang};
      if (ctx.kind === "letter") args.kind = "letter";
      const reply = await invoke("ai_rewrite", args);
      if (state.original !== source) return;
      if (!reply?.trim()) throw new Error(t.emptyReply);
      const review = edit.review(reply);
      const letter = ctx.kind === "letter" && ctx.job;
      const revised = letter ? restoreInterest(source, review.text, ctx.job, lang) : review.text;
      const changed = letter ? revised.trim().replace(/\s+/gu, " ") !== source.trim().replace(/\s+/gu, " ") : review.changed;
      state.proposal = changed ? revised : "";
      state.issues = review.issues;
      state.message = changed || review.issues.length ? "" : t.unchanged;
    } catch (cause) {
      if (state.original === source) {
        state.error = true;
        state.message = providerError(cause, lang);
      }
    } finally {
      state.pending = false;
      publish();
      // The editor can move when the preview opens. Avoid moving the caret
      // or scrolling away from another control the user has navigated to.
      const doc = draft.ownerDocument;
      if (isCurrent() && state.original === source && doc &&
          [request, status, doc.body].includes(doc.activeElement)) {
        status.scrollIntoView({block: "nearest"});
      }
    }
  }
  request.onclick = requestEdit;
  apply.onclick = () => {
    if (!state.proposal || state.pending || !isCurrent()) return;
    if (draft.value !== state.original) { clear(t.changed); publish(); return; }
    draft.value = state.proposal;
    clear(t.applied);
    draft.dispatchEvent(new Event("input", {bubbles: true}));
    draft.focus();
  };
  dismiss.onclick = () => {
    if (!isCurrent() || !state.proposal || state.pending) return;
    clear();
    publish();
    request.focus();
  };
  return {actions, result, requestEdit, status, proposal};
}
