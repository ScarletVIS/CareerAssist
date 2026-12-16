import {providerError, providerNames} from "./ai-draft.mjs";
import {createPagination} from "./pagination.mjs";
import {vacancyAnalysisOptions} from "./vacancy-analysis.mjs";
import {catalogExamples, companyBoardExamples, scheduledProviderNames} from "./vacancy-providers.mjs";

const importsWithoutAI = provider => provider === "talanto" || Boolean(companyBoardExamples[provider]);
const keyOf = ({provider, id}) => `${provider}-${id}`;
const directoryQuery = "catalog:ats-directory";
const usesDirectory = source => Boolean(companyBoardExamples[source?.provider]) && source.query === directoryQuery;

export function scheduledQueryLabel(source, lang) {
  if (!usesDirectory(source)) return source.query;
  return lang === "en" ? "Company directory" : "Каталог компаний";
}

function node(tag, value, className) {
  const element = document.createElement(tag);
  if (value != null) element.textContent = value;
  if (className) element.className = className;
  return element;
}

function field(container, label, control) {
  const wrapper = node("label", label);
  wrapper.append(control);
  container.append(wrapper);
  return control;
}

function input(container, label, {type = "text", value = "", ...attributes} = {}) {
  const control = node("input");
  control.type = type;
  control.value = value;
  Object.assign(control, attributes);
  return field(container, label, control);
}

function button(container, label, action, className) {
  const control = node("button", label, className);
  control.type = "button";
  control.onclick = action;
  container.append(control);
  return control;
}

function detail(list, label, value) {
  const group = node("div");
  group.append(node("dt", label), node("dd", value));
  list.append(group);
}

export function renderScheduledSources({content, toolbar, lang, invoke, isCurrent, aiPreferences, settings, openSettings,
  openFeeds, openLinkedInInbox, onImported, onAnalysisChanged, onScanComplete, returnFocusKey, addLinkedIn = false}) {
  const tr = (ru, en) => lang === "en" ? en : ru;
  const title = tr("Поиск по расписанию", "Scheduled search");
  const addLabel = tr("Добавить источник", "Add source");
  const options = vacancyAnalysisOptions(aiPreferences);
  const status = node("p", null, "scheduled-status");
  status.setAttribute("role", "status");
  const listError = node("p", null, "workspace-error");
  listError.setAttribute("role", "alert");
  const loadError = node("p", null, "workspace-error");
  loadError.setAttribute("role", "alert");
  const listHeading = node("h2", tr("Источники", "Sources"));
  listHeading.id = "scheduled-sources-heading";
  listHeading.tabIndex = -1;
  const list = node("div", null, "scheduled-cards");
  const pagination = createPagination({lang, label: tr("Страницы списка источников", "Source list pages"), onPageChange() {
    removalKey = undefined;
    renderRows(null);
    listHeading.focus();
  }});
  const modes = {
    active: tr("По расписанию", "Scheduled"),
    paused: tr("На паузе", "Paused"),
    stopped: tr("Остановлен", "Stopped"),
    running: tr("Идёт проверка", "Checking"),
    blocked: tr("Лимит запросов", "Rate limited"),
    due: tr("Ожидает запуска", "Waiting to start"),
  };
  const date = new Intl.DateTimeFormat(lang, {dateStyle: "short", timeStyle: "short"});
  const formatTime = seconds => {
    const time = new Date(seconds * 1000);
    return Number.isFinite(time.valueOf()) ? date.format(time) : tr("Срок неизвестен", "Time unknown");
  };
  const count = value => value == null ? "—" : String(value);
  const scans = new Map();
  const mutations = new Set();
  let rows, timer, removalKey, listRequest = 0, renderedAt = 0, editing = false, disposed = false;

  const current = () => !disposed && isCurrent();
  const errorText = cause => providerError(cause, lang);

  function aiNote(showSettings) {
    const note = node("div", null, "scheduled-note");
    const destination = providerNames[options?.provider];
    const message = !options
      ? tr("Talanto, Greenhouse, Lever и Ashby добавляют вакансии в коллекцию без ИИ. Для авторазбора других источников подключите ИИ.",
        "Talanto, Greenhouse, Lever and Ashby add vacancies to the collection without AI. Set up AI to analyze postings from other sources.")
      : options.provider !== "ollama"
        ? tr(`Для авторазбора текст объявлений отправляется в ${destination}.`,
          `Automatic analysis sends posting text to ${destination}.`)
        : tr("Текст объявлений обрабатывает локальная модель Ollama.",
          "Posting text is processed by a local Ollama model.");
    note.append(node("p", message));
    if (showSettings && !options && openSettings) button(note, tr("Настроить ИИ", "Set up AI"), openSettings);
    return note;
  }

  function report(message, error = false) {
    status.textContent = error ? "" : message;
    listError.textContent = error ? message : "";
  }

  async function reload() {
    if (!current() || editing) return;
    clearTimeout(timer);
    const request = ++listRequest;
    try {
      const next = await invoke("scheduled_sources");
      if (!current() || editing || request !== listRequest) return;
      loadError.textContent = "";
      const now = Date.now() / 1000;
      const deadlinePassed = next.some(({nextRun, blockedUntil}) =>
        [nextRun, blockedUntil].some(deadline => deadline > renderedAt && deadline <= now));
      if (deadlinePassed || JSON.stringify(rows) !== JSON.stringify(next)) {
        const returnFocus = !rows && returnFocusKey ? {key: returnFocusKey, action: "review", scroll: true} : undefined;
        rows = next;
        renderRows(returnFocus);
      }
    } catch (cause) {
      if (current() && !editing && request === listRequest) {
        const message = errorText(cause);
        if (loadError.textContent !== message) loadError.textContent = message;
        if (!rows) list.replaceChildren();
      }
    } finally {
      if (current() && !editing && request === listRequest) {
        timer = setTimeout(reload, scans.size || rows?.some(row => row.running) ? 1000 : 3000);
      }
    }
  }

  function updateSource(source) {
    const key = keyOf(source);
    rows = (rows ?? []).some(row => keyOf(row) === key)
      ? rows.map(row => keyOf(row) === key ? source : row)
      : [...(rows ?? []), source].sort((left, right) =>
        left.provider === right.provider ? left.id - right.id : left.provider.localeCompare(right.provider));
  }

  async function refreshCollection() {
    try {
      await onImported?.();
    } catch (cause) {
      if (current() && !editing) report(errorText(cause), true);
    }
  }

  function setTelegramAnalysis(id, enabled) {
    if (settings.telegramAnalysisEnabled(id) === enabled) return;
    settings.setTelegramAnalysis(id, enabled);
    void onAnalysisChanged?.();
  }

  async function setMode({provider, id}, mode) {
    const key = keyOf({provider, id});
    if (!current() || mutations.has(key)) return;
    mutations.add(key);
    renderRows();
    report("");
    try {
      updateSource(await invoke("set_scheduled_source_mode", {provider, id, mode}));
      if (mode === "stopped" && scans.has(key)) scans.set(key, false);
      if (current() && !editing) report(modes[mode]);
      if (mode === "stopped") void refreshCollection();
    } catch (cause) {
      if (current() && !editing) report(errorText(cause), true);
    } finally {
      mutations.delete(key);
      if (current() && !editing) {
        const focused = document.activeElement;
        const retainFocus = focused === document.body || focused?.closest("[data-source-key]")?.dataset.sourceKey === key;
        renderRows(retainFocus ? {key, action: "schedule"} : undefined);
        await reload();
      }
    }
  }

  async function scan(source) {
    const {provider, id} = source;
    const key = keyOf({provider, id});
    if (!current() || scans.has(key)) return;
    scans.set(key, true);
    report("");
    renderRows({key, action: "stop"});
    let completion;
    try {
      const analyzeTelegram = provider === "telegram" && settings.telegramAnalysisEnabled(id);
      const check = invoke("scan_scheduled_source", {provider, id, options, language: lang, analyzeTelegram});
      void reload();
      const result = await check;
      if (result && !result.cancelled) {
        const {source, found, imported, linkedinReady, error} = result;
        completion = {source, found, imported, linkedinReady, error};
      }
    } catch (cause) {
      const error = errorText(cause);
      if (current() && !editing && scans.get(key)) report(error, true);
      completion = {source, error};
    } finally {
      const reportCompletion = completion && scans.get(key);
      scans.delete(key);
      renderRows();
      void reload();
      if (reportCompletion) onScanComplete?.(completion);
      await refreshCollection();
    }
  }

  async function remove({provider, id}) {
    const key = keyOf({provider, id});
    if (!current() || mutations.has(key) || removalKey !== key) return;
    mutations.add(key);
    renderRows();
    report("");
    try {
      await invoke("remove_scheduled_source", {provider, id});
      if (provider === "telegram") setTelegramAnalysis(id, false);
      rows = rows.filter(row => keyOf(row) !== key);
      if (removalKey === key) removalKey = undefined;
      if (current() && !editing) {
        report(tr("Источник удалён.", "Source removed."));
        if (document.activeElement === document.body) toolbar.querySelector("button.primary")?.focus();
      }
    } catch (cause) {
      if (current() && !editing) report(errorText(cause), true);
    } finally {
      mutations.delete(key);
      renderRows(removalKey === key ? {key, action: "confirm-removal"} : undefined);
      void reload();
    }
  }

  function progressView(progress) {
    const analyzing = progress?.phase === "analyzing";
    const saving = progress?.phase === "saving";
    const total = progress?.total;
    const processed = progress?.processed ?? 0;
    let message = tr("Загружаем объявления…", "Fetching postings…");
    if (progress?.phase === "fetching" && total > 0) {
      message = tr(`Проверка компаний · ${processed} из ${total}`, `Checking companies · ${processed} of ${total}`);
    } else if (analyzing) {
      message = total > 0
        ? tr(`Разбор объявлений · ${processed} из ${total}`, `Analyzing postings · ${processed} of ${total}`)
        : tr("Разбираем объявления…", "Analyzing postings…");
    } else if (saving) {
      message = total > 0
        ? tr(`Сохранение вакансий · ${processed} из ${total}`, `Saving vacancies · ${processed} of ${total}`)
        : tr("Сохраняем вакансии…", "Saving vacancies…");
    }
    const block = node("div", null, "scheduled-progress");
    const label = node("p", message);
    label.setAttribute("role", "status");
    const bar = node("progress");
    bar.setAttribute("aria-label", message);
    if (total > 0) {
      bar.max = total;
      bar.value = processed;
    }
    block.append(label, bar);
    return block;
  }

  function renderRows(preferredFocus) {
    if (!current() || editing) return;
    const now = renderedAt = Date.now() / 1000;
    const focused = list.contains(document.activeElement) ? document.activeElement : null;
    const focus = preferredFocus === undefined && focused ? {
      key: focused.closest("[data-source-key]")?.dataset.sourceKey,
      action: focused.dataset.action,
    } : preferredFocus;
    const focusedIndex = focus?.key ? rows?.findIndex(source => keyOf(source) === focus.key) : undefined;
    const {start, end} = pagination.update(rows?.length ?? 0, focusedIndex);
    if (!rows?.length) {
      list.replaceChildren(node("p", rows
        ? tr("Добавьте источник, чтобы настроить первый поиск.", "Add a source to set up your first search.")
        : tr("Загружаем источники…", "Loading sources…"), "empty"));
      return;
    }
    let focusTarget;
    const cards = rows.slice(start, end).map(source => {
      const card = node("article", null, "card scheduled-source");
      const summary = node("div", null, "scheduled-source-summary");
      const key = keyOf(source);
      const id = `scheduled-source-${key}`;
      card.dataset.sourceKey = key;
      const sourceName = scheduledProviderNames[source.provider];
      const sourceHeading = node("h3", source.name || sourceName);
      sourceHeading.id = id;
      card.setAttribute("aria-labelledby", id);
      const linkedin = source.provider === "linkedin";
      const running = scans.get(key) ?? source.running;
      const blocked = source.blockedUntil > now;
      const scheduled = source.nextRun > now;
      const state = source.mode !== "active" ? source.mode
        : running ? "running" : blocked ? "blocked" : scheduled ? "active" : "due";
      const stateLabel = linkedin && state === "blocked"
        ? tr("Пауза автопоиска", "Automatic search paused") : modes[state];
      const badge = node("span", stateLabel, "scheduled-mode");
      badge.dataset.mode = state;
      const text = node("div", null, "scheduled-source-name");
      const subtitle = [source.name && sourceName, scheduledQueryLabel(source, lang), source.filter].filter(Boolean).join(" · ");
      text.append(sourceHeading, node("small", subtitle || tr("Свежие вакансии", "Latest vacancies")));
      summary.append(text, badge);

      const metadata = node("dl", null, "scheduled-metadata");
      detail(metadata, tr("Интервал", "Interval"), tr(`${source.interval} мин`, `${source.interval} min`));
      const hasHistory = source.lastError || source.pending || source.lastFound != null || source.lastAdded != null;
      detail(metadata, tr("Последняя проверка", "Last check"), source.lastRun != null
        ? formatTime(source.lastRun)
        : hasHistory ? tr("Нет данных", "No record") : tr("Ещё не запускался", "Never run"));
      let nextCheck = tr("Автозапуск отключён", "Auto-start is off");
      if (source.mode === "active") {
        if (scheduled) nextCheck = formatTime(source.nextRun);
        else if (running) nextCheck = tr("После текущей проверки", "After current check");
        else nextCheck = tr("При ближайшей проверке", "On the next scheduler tick");
      }
      detail(metadata, tr("Следующая проверка", "Next check"), nextCheck);
      const totals = node("dl", null, "scheduled-totals");
      detail(totals, source.provider === "telegram" ? tr("Получено постов", "Posts fetched")
        : tr("Найдено за проверку", "Found on last check"), count(source.lastFound));
      detail(totals, tr("Добавлено в коллекцию", "Added to collection"), count(source.lastAdded));
      if (source.pending) detail(totals, linkedin || importsWithoutAI(source.provider)
        ? tr("В очереди", "In queue") : tr("Ждут разбора", "Awaiting analysis"), String(source.pending));
      if (linkedin && source.pending && source.linkedinMissing != null) {
        detail(totals, tr("Ждут описания", "Awaiting descriptions"), count(source.linkedinMissing));
      }
      if (source.provider === "telegram") {
        detail(metadata, tr("Авторазбор", "Automatic analysis"), settings.telegramAnalysisEnabled(source.id)
          ? tr("Включён", "On") : tr("Выключен", "Off"));
      }

      const pending = mutations.has(key);
      const controls = node("div", null, "actions scheduled-source-actions");
      const run = button(controls, tr("Запустить сейчас", "Run now"), () => scan(source));
      run.dataset.action = "run";
      run.disabled = running || scans.has(key) || pending;
      if (linkedin && source.pending && openLinkedInInbox) {
        const review = button(controls, tr("Просмотреть вакансии", "Review vacancies"), () => openLinkedInInbox(source.id));
        review.dataset.action = "review";
        review.disabled = pending;
      }
      const scheduleLabel = source.mode === "active" ? tr("Пауза", "Pause")
        : source.mode === "paused" ? tr("Возобновить", "Resume") : tr("Включить", "Enable");
      const schedule = button(controls, scheduleLabel,
        () => setMode(source, source.mode === "active" ? "paused" : "active"));
      schedule.dataset.action = "schedule";
      schedule.disabled = pending;
      if (source.mode !== "stopped" || running) {
        const stop = button(controls, tr("Остановить", "Stop"), () => setMode(source, "stopped"));
        stop.dataset.action = "stop";
        stop.disabled = pending;
      }
      const edit = button(controls, tr("Настроить", "Settings"), () => renderEditor(source));
      edit.dataset.action = "settings";
      edit.disabled = running || pending;
      if (removalKey !== key) {
        const removeButton = button(controls, tr("Удалить источник", "Remove source"), () => {
          removalKey = key;
          renderRows({key, action: "confirm-removal"});
        });
        removeButton.dataset.action = "remove";
        removeButton.disabled = running || pending;
      }
      const facts = node("div", null, "scheduled-facts");
      facts.append(metadata, totals);
      card.append(summary, facts);
      if (blocked) {
        const until = formatTime(source.blockedUntil);
        const message = linkedin
          ? tr(`LinkedIn ограничил запросы (HTTP 429). Автопоиск и фоновая загрузка описаний приостановлены до ${until}.`,
            `Automatic checks are paused until ${until}. The LinkedIn rate limit (HTTP 429) also pauses background description downloads.`)
          : tr(`Ограничение запросов до ${until}.`, `Requests limited until ${until}.`);
        card.append(node("p", message, "scheduled-cooldown"));
      }
      if (linkedin && source.lastError?.startsWith("LinkedIn ответил HTTP 429.")) {
        if (!blocked) card.append(node("p", tr("При последней проверке LinkedIn ограничил запросы (HTTP 429). Срок ограничения истёк.",
          "LinkedIn rate-limited the last check (HTTP 429). The waiting period has ended."), "workspace-error"));
      } else if (source.lastError) card.append(node("p", errorText(source.lastError), "workspace-error"));
      if (running) card.append(progressView(source.progress));
      card.append(controls);
      if (removalKey === key) {
        const confirmation = node("div", null, "scheduled-confirmation");
        const warning = node("p", tr("Удалить источник и его очередь необработанных объявлений?",
          "Remove this source and its queue of unprocessed postings?"));
        warning.id = `${id}-remove-warning`;
        const confirm = button(confirmation, tr("Удалить", "Remove"), () => remove(source));
        confirm.setAttribute("aria-describedby", warning.id);
        confirm.dataset.action = "confirm-removal";
        confirm.disabled = running || pending;
        const cancel = button(confirmation, tr("Отмена", "Cancel"), () => {
          removalKey = undefined;
          renderRows({key, action: "remove"});
        });
        cancel.disabled = pending;
        confirmation.prepend(warning);
        card.append(confirmation);
      }
      if (focus?.key === key) {
        focusTarget = [...card.querySelectorAll("button:not(:disabled)")]
          .find(control => control.dataset.action === focus.action) ?? card.querySelector("button:not(:disabled)");
      }
      return card;
    });
    list.replaceChildren(...cards);
    focusTarget?.focus({preventScroll: !focus?.scroll});
  }

  function renderList({message = "", focus} = {}) {
    editing = false;
    const actions = node("div", null, "actions page-actions");
    if (openFeeds) button(actions, tr("Импорт из лент", "Import from feeds"), openFeeds);
    const add = button(actions, addLabel, () => renderEditor(), "primary");
    toolbar.replaceChildren(node("h1", title), actions);
    const page = node("div", null, "scheduled-page");
    const intro = node("p", tr("Поиск выполняется, пока CareerAssist открыт.", "Search runs while CareerAssist is open."),
      "scheduled-intro page-context");
    const section = node("section", null, "scheduled-list");
    section.setAttribute("aria-labelledby", listHeading.id);
    section.append(listHeading, list, pagination.element);
    page.append(intro, aiNote(true), status, listError, loadError, section);
    content.replaceChildren(page);
    report(message);
    if (focus && !focus.key) add.focus();
    renderRows(focus);
    void reload();
  }

  function renderEditor(source) {
    editing = true;
    ++listRequest;
    clearTimeout(timer);
    const heading = node("h1", source ? tr("Настройки источника", "Source settings") : addLabel);
    const back = () => renderList({focus: {key: source ? keyOf(source) : undefined, action: "settings", scroll: true}});
    toolbar.replaceChildren(heading);
    const backButton = button(toolbar, tr("К источникам", "Back to sources"), back, "section-back");

    const page = node("div", null, "scheduled-page");
    const layout = node("div", null, "scheduled-editor");
    const form = node("form", null, "card workspace-form");
    const identity = node("div", null, "workspace-fields");
    form.append(identity);
    const provider = field(identity, tr("Источник", "Source"), node("select"));
    for (const [id, name] of Object.entries(scheduledProviderNames)) {
      const option = node("option", name);
      option.value = id;
      provider.append(option);
    }
    provider.value = source?.provider ?? "linkedin";
    provider.disabled = Boolean(source);
    const name = input(identity, tr("Название источника (необязательно)", "Source name (optional)"),
      {value: source?.name, maxLength: 120});
    const criteria = node("div", null, "scheduled-criteria");
    const directory = node("input");
    directory.type = "checkbox";
    directory.checked = usesDirectory(source);
    directory.disabled = Boolean(source);
    const directoryField = node("label", null, "scheduled-auto-analysis");
    directoryField.append(directory, node("span", tr("Искать по каталогу компаний", "Search the company directory")));
    const query = node("input");
    query.type = "text";
    query.value = directory.checked ? "" : source?.query ?? "";
    query.maxLength = 4096;
    query.readOnly = Boolean(source);
    const queryLabel = node("span");
    const queryHint = node("small");
    queryHint.id = "scheduled-query-hint";
    query.setAttribute("aria-describedby", queryHint.id);
    directory.setAttribute("aria-describedby", queryHint.id);
    const queryField = node("label");
    queryField.append(queryLabel, query);
    const filter = input(criteria, "", {value: source?.filter, maxLength: 200});
    const filterLabel = node("span");
    filter.parentElement.prepend(filterLabel);
    criteria.prepend(directoryField, queryField, queryHint);
    form.append(criteria);

    const analyzeTelegram = node("input");
    analyzeTelegram.type = "checkbox";
    analyzeTelegram.checked = source?.provider === "telegram" ? settings.telegramAnalysisEnabled(source.id) : true;
    const analysisField = node("label", null, "scheduled-auto-analysis");
    analysisField.append(analyzeTelegram, node("span", tr("Автоматически разбирать посты с ИИ",
      "Automatically analyze posts with AI")));
    form.append(analysisField);

    const limits = node("div", null, "workspace-fields");
    const interval = input(limits, tr("Интервал, минуты", "Interval in minutes"), {
      type: "number", min: 30, max: 10080, required: true, value: source?.interval ?? 60,
    });
    const limit = input(limits, tr("Максимум вакансий за проверку", "Maximum jobs per check"), {
      type: "number", min: 1, max: 100, required: true, value: source?.limit ?? 20,
    });
    form.append(limits);

    const result = node("aside", null, "card scheduled-result");
    const resultText = node("p");
    result.append(node("h2", tr("После проверки", "After each check")), resultText);
    function updateAnalysisNote() {
      if (!options && importsWithoutAI(provider.value)) {
        resultText.textContent = tr("Подходящие вакансии сохранятся в разделе «Новые вакансии» вместе с описанием и ссылкой.",
          "Matching jobs will appear in New vacancies with their descriptions and links.");
      } else if (!options || (provider.value === "telegram" && !analyzeTelegram.checked)) {
        resultText.textContent = tr("Найденные объявления сохранятся в локальной очереди.",
          "New postings will wait in the local queue.");
      } else {
        resultText.textContent = tr("ИИ разберёт найденные объявления, а новые вакансии появятся в разделе «Вакансии».",
          "AI will analyze the results and add new jobs to the Vacancies section.");
      }
    }
    analyzeTelegram.onchange = updateAnalysisNote;

    function updateQuery() {
      const telegram = provider.value === "telegram";
      const boardUrl = companyBoardExamples[provider.value];
      const latest = Boolean(catalogExamples[provider.value]);
      directoryField.hidden = !boardUrl;
      queryField.hidden = query.disabled = directory.checked;
      interval.min = telegram ? 5 : 30;
      query.required = !latest && !directory.checked;
      query.type = telegram || boardUrl ? "url" : "text";
      queryLabel.textContent = telegram ? tr("Ссылка на публичный канал", "Public channel URL")
        : boardUrl ? tr("Страница вакансий компании", "Company job board URL")
        : tr("Запрос или ссылка на поиск", "Query or search URL");
      query.placeholder = boardUrl ?? (telegram ? "https://t.me/example_jobs" : "PHP backend");
      queryHint.textContent = directory.checked
        ? tr("CareerAssist загружает каталог ats-directory с GitHub только во время поиска. За одну проверку приложение обходит до 10 компаний по очереди. Лимит вакансий общий.",
          "CareerAssist loads ats-directory from GitHub only during a check. Each check covers up to 10 companies in rotation, with one job limit across all companies.")
        : source
          ? tr("Для другого запроса добавьте новый источник.", "Add a new source to search for something else.")
          : latest
            ? tr("Оставьте поле пустым, чтобы искать свежие вакансии.", "Leave blank to search for the latest vacancies.")
            : "";
      queryHint.hidden = !queryHint.textContent;
      filterLabel.textContent = boardUrl
        ? tr("Текст в названии, описании или локации (необязательно)", "Text in title, description or location (optional)")
        : tr("Слова в тексте поста (необязательно)", "Words in post text (optional)");
      filter.parentElement.hidden = !telegram && !boardUrl;
      analysisField.hidden = !telegram;
      updateAnalysisNote();
    }
    const actions = node("div", null, "actions import-decisions");
    const save = node("button", source ? tr("Сохранить настройки", "Save settings") : addLabel, "primary");
    save.type = "submit";
    actions.append(save);
    button(actions, tr("Отмена", "Cancel"), back);
    const formError = node("p", null, "workspace-error");
    formError.setAttribute("role", "alert");
    form.append(formError, actions);
    provider.onchange = () => {
      directory.checked = false;
      formError.textContent = "";
      updateQuery();
    };
    directory.onchange = () => {
      formError.textContent = "";
      updateQuery();
    };
    updateQuery();
    form.onsubmit = async event => {
      event.preventDefault();
      if (save.disabled || !current()) return;
      const criteria = directory.checked ? directoryQuery : query.value.trim();
      if (companyBoardExamples[provider.value] && !directory.checked && criteria === directoryQuery) {
        formError.textContent = tr("Укажите ссылку на компанию или выберите поиск по каталогу.",
          "Enter a company URL or select the company directory.");
        query.focus();
        return;
      }
      if (query.required && !criteria) {
        query.value = "";
        query.reportValidity();
        return;
      }
      const draft = {id: source?.id ?? null, provider: provider.value, name: name.value.trim(), query: criteria,
        filter: filter.parentElement.hidden ? "" : filter.value.trim(),
        interval: Number(interval.value), limit: Number(limit.value)};
      const focused = document.activeElement;
      formError.textContent = "";
      save.disabled = backButton.disabled = form.inert = true;
      try {
        const saved = await invoke("save_scheduled_source", {source: draft});
        if (saved.provider === "telegram") setTelegramAnalysis(saved.id, analyzeTelegram.checked);
        if (!current()) return;
        updateSource(saved);
        renderList({message: source ? tr("Настройки сохранены.", "Settings saved.")
          : tr("Источник добавлен.", "Source added."), focus: {key: keyOf(saved), action: "settings", scroll: true}});
      } catch (cause) {
        if (current()) formError.textContent = errorText(cause);
      } finally {
        if (current() && form.isConnected) {
          save.disabled = backButton.disabled = form.inert = false;
          if (form.contains(focused)) focused.focus({preventScroll: true});
        }
      }
    };

    layout.append(form, result);
    if (options) page.append(aiNote(false));
    page.append(layout);
    content.replaceChildren(page);
    heading.tabIndex = -1;
    heading.focus();
  }

  if (addLinkedIn) renderEditor();
  else renderList();
  return () => {
    disposed = true;
    clearTimeout(timer);
  };
}
