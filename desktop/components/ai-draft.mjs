const labels = {
  ru: {
    title: "Предложить правку с ИИ", provider: "Провайдер", model: "Имя модели",
    apiKey: "Ключ Anthropic API",
    source: "По кнопке ниже модель получит текст из поля «Текст документа».",
    codex: "Установите официальный Codex CLI и нажмите «Войти через ChatGPT». Вход сохраняется в отдельном профиле Codex для CareerAssist.",
    login: "Войти через ChatGPT", logout: "Выйти из Codex", signingOut: "Выполняется выход…", signedOut: "Вы вышли из профиля Codex для CareerAssist.",
    signingIn: "Завершите вход в браузере…", signedIn: "Вход в Codex выполнен.",
    checkingAccount: "Проверяем аккаунт Codex…", noAccount: "Вход в ChatGPT не выполнен.",
    accountEmail: "Аккаунт ChatGPT", emailUnavailable: "Вход выполнен. Codex не сообщил адрес аккаунта.",
    accountUnavailable: "Не удалось получить данные аккаунта Codex.",
    codexModel: "Модель Codex", automatic: "Автоматически", checkingModels: "Загружаем модели…",
    modelNotListed: "Сохранённой модели нет в списке для этого аккаунта.",
    claude: "Введите ключ из Claude Console и ID доступной вам модели. Запрос оплачивается по тарифу API.",
    ollama: "Запустите Ollama на этом компьютере и укажите имя установленной локальной модели из ollama list.",
    send: {codex: "Отправить в OpenAI", claude: "Отправить в Anthropic", ollama: "Передать локальной модели"},
    response: "Предложенная правка", apply: "Применить к черновику", waiting: "Готовится правка…",
    ready: "Предложение готово. Проверьте факты перед применением.",
    changed: "Черновик изменился. Можно запросить новую правку.", applied: "Правка перенесена в черновик.",
    empty: "Введите текст документа.", needModel: "Введите имя модели.", needKey: "Введите ключ Anthropic API.",
    emptyReply: "Модель вернула пустой текст.", tooLong: "Сократите текст до 32 000 символов.",
  },
  en: {
    title: "Suggest an edit with AI", provider: "Provider", model: "Model name",
    apiKey: "Anthropic API key",
    source: "The button below sends the contents of the Document text field to the selected model.",
    codex: "Install the official Codex CLI and select Sign in with ChatGPT. Codex keeps a separate sign-in profile for CareerAssist.",
    login: "Sign in with ChatGPT", logout: "Sign out of Codex", signingOut: "Signing out…", signedOut: "Signed out of the CareerAssist Codex profile.",
    signingIn: "Complete sign-in in your browser…", signedIn: "Signed in to Codex.",
    checkingAccount: "Checking Codex account…", noAccount: "Not signed in to ChatGPT.",
    accountEmail: "ChatGPT account", emailUnavailable: "Signed in. Codex did not provide an email address.",
    accountUnavailable: "Could not read the Codex account.",
    codexModel: "Codex model", automatic: "Automatic", checkingModels: "Loading models…",
    modelNotListed: "The saved model is missing from this account’s list.",
    claude: "Enter your Claude Console key and an available model ID. API billing applies.",
    ollama: "Start Ollama on this computer and enter the installed local model name shown by ollama list.",
    send: {codex: "Send to OpenAI", claude: "Send to Anthropic", ollama: "Send to local model"},
    response: "Suggested edit", apply: "Apply to draft", waiting: "Preparing an edit…",
    ready: "Suggestion ready. Check the facts before applying it.",
    changed: "The draft has changed. You can request a new suggestion.", applied: "Edit applied to draft.",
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

export function bindProvider(controls, {invoke, lang, isCurrent, aiPreferences, managePreferences = false, showAccount = false, onBusy}, onChange = () => {}) {
  const {provider, model, key, request, status, help, modelField, keyField, account, login, logout, accountStatus, codexModel} = controls;
  const t = labels[lang] ?? labels.ru;
  const names = {
    ollama: aiPreferences?.models?.ollama ?? "",
    claude: aiPreferences?.models?.claude ?? "",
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
    const choices = [new Option(t.automatic, ""), ...models.map(({id, displayName}) => new Option(displayName, id))];
    if (missing) choices.push(new Option(saved, saved));
    codexModel.select.replaceChildren(...choices);
    codexModel.select.value = saved;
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
    accountStatus.hidden = selected !== "codex";
    accountStatus.textContent = "";
    availableModels = undefined;
    showModels();
    modelStatus("");
    if (accountStatus.hidden) return;
    const relevant = () => isCurrent() && current === accountRequest;
    accountStatus.textContent = t.checkingAccount;
    try {
      const result = await invoke("ai_codex_account");
      if (relevant()) {
        accountStatus.textContent = !result.signedIn ? t.noAccount
          : result.email ? `${t.accountEmail} · ${result.email}` : t.emailUnavailable;
        if (result.signedIn && codexModel) await refreshModels(relevant);
      }
    } catch (cause) {
      if (relevant()) accountStatus.textContent = `${t.accountUnavailable} ${providerError(cause, lang)}`;
    }
  }

  function configure() {
    model.value = names[selected] ?? "";
    key.value = selected === "claude" ? claudeKey : "";
    modelField.hidden = selected === "codex";
    if (codexModel) codexModel.field.hidden = selected !== "codex";
    keyField.hidden = selected !== "claude";
    account.hidden = selected !== "codex";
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
    if (codexModel) codexModel.select.disabled = busy;
    onBusy?.(busy);
  }
  async function authenticate(command, waiting, complete) {
    if (request.disabled || selected !== "codex" || !isCurrent()) return;
    setBusy(true);
    status.textContent = waiting;
    if (showAccount) {
      ++accountRequest;
      accountStatus.textContent = "";
      availableModels = undefined;
      showModels();
      modelStatus("");
    }
    try {
      await invoke(command);
      if (isCurrent()) status.textContent = complete;
    } catch (cause) {
      if (isCurrent()) status.textContent = providerError(cause, lang);
    } finally {
      setBusy(false);
      if (isCurrent()) await refreshAccount();
    }
  }
  login.onclick = () => authenticate("ai_login_codex", t.signingIn, t.signedIn);
  logout.onclick = () => authenticate("ai_logout_codex", t.signingOut, t.signedOut);
  function options() {
    if (selected !== "codex" && !model.value.trim()) {
      status.textContent = t.needModel;
      model.focus();
      return null;
    }
    if (selected === "claude" && !key.value.trim()) {
      status.textContent = t.needKey;
      key.focus();
      return null;
    }
    return {provider:selected, model:selected === "codex" ? names.codex || null : model.value.trim(),
      apiKey:selected === "claude" ? key.value.trim() : null};
  }
  function preferences() {
    return {
      provider: selected,
      models: {
        ollama: (selected === "ollama" ? model.value : names.ollama).trim(),
        claude: (selected === "claude" ? model.value : names.claude).trim(),
        codex: names.codex,
      },
      apiKey: (selected === "claude" ? key.value : claudeKey).trim(),
    };
  }
  return {setBusy, options, preferences};
}

export function bindRewrite(controls, ctx) {
  const {invoke, lang, isCurrent} = ctx;
  const {draft, request, apply, proposal, result, status} = controls;
  const t = labels[lang] ?? labels.ru;
  let original;
  function clearResult(message = "") {
    original = undefined;
    proposal.value = "";
    result.hidden = true;
    status.textContent = message;
  }
  clearResult();
  const settings = bindProvider(controls, ctx, clearResult);
  draft.addEventListener("input", () => {
    if (original !== undefined) clearResult(t.changed);
  });
  request.onclick = async () => {
    if (request.disabled || !isCurrent()) return;
    clearResult();
    if (!draft.value.trim()) { status.textContent = t.empty; draft.focus(); return; }
    const options = settings.options();
    if (!options) return;
    if (Array.from(draft.value).length > 32_000) {
      status.textContent = t.tooLong;
      draft.focus();
      return;
    }
    const source = draft.value;
    original = source;
    settings.setBusy(true);
    status.textContent = t.waiting;
    try {
      const reply = await invoke("ai_rewrite", {...options, text:source, language:lang});
      if (!isCurrent()) return;
      if (original !== source || draft.value !== source) { clearResult(t.changed); return; }
      if (!reply?.trim()) throw new Error(t.emptyReply);
      proposal.value = reply;
      result.hidden = false;
      status.textContent = t.ready;
    } catch (cause) {
      if (isCurrent() && original === source) clearResult(providerError(cause, lang));
    } finally {
      settings.setBusy(false);
    }
  };

  apply.onclick = () => {
    if (result.hidden || !isCurrent()) return;
    if (draft.value !== original) { clearResult(t.changed); return; }
    draft.value = proposal.value;
    draft.dispatchEvent(new Event("input", {bubbles: true}));
    clearResult(t.applied);
    draft.focus();
  };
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
  for (const [id, title] of [["ollama", "Ollama · localhost"], ["codex", "OpenAI · Codex"], ["claude", "Anthropic · Claude API"]]) {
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
  const login = el("button", t.login);
  const logout = el("button", t.logout);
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

export function createAiDraft(draft, ctx) {
  const t = labels[ctx.lang] ?? labels.ru;
  const details = el("details");
  const body = el("div");
  body.className = "workspace-form";
  const controls = createProviderFields(ctx.lang);
  const result = el("div");
  const proposal = el("textarea");
  proposal.readOnly = true;
  proposal.rows = 8;
  const apply = el("button", t.apply);
  apply.type = "button";
  result.append(field(t.response, proposal), apply);
  body.append(...controls.fields, el("p", t.source), controls.request, controls.status, result);
  details.append(el("summary", t.title), body);
  bindRewrite({...controls, draft, apply, proposal, result},
    {...ctx, isCurrent: () => details.isConnected && ctx.isCurrent()});
  return details;
}
