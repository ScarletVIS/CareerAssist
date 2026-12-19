import {directoryIcon} from "./directory-icon.mjs";
import {displayTelegramFilter, saveTelegramFilter} from "./telegram-filter.mjs";
import {providerError, providerNames} from "./ai-draft.mjs";
import {providerIcon} from "./vacancy-cards.mjs";
import {createPagination} from "./pagination.mjs";
import {vacancyAnalysisOptions} from "./vacancy-analysis.mjs";
import {catalogExamples, companyBoardExamples, scheduledProviderNames} from "./vacancy-providers.mjs";
import {appendLinkedInMode, linkedInScheduleLabel} from "./linkedin-schedule.mjs";

const importsWithoutAI = provider => ["talanto", "himalayas"].includes(provider) || Boolean(companyBoardExamples[provider]);
const keyOf = ({provider, id}) => `${provider}-${id}`;
const directoryQuery = "catalog:ats-directory";
const usesDirectory = source => Boolean(companyBoardExamples[source?.provider]) && source.query === directoryQuery;

export function scheduledQueryLabel(source, lang) {
  if (source.provider === "linkedin") return linkedInScheduleLabel(source, lang);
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

const actionIcons = {
  run: "M6 4 19 12 6 20Z",
  pause: "M8 5v14M16 5v14",
  resume: "M5 5v14M10 5l10 7-10 7Z",
  stop: "M5 5h14v14H5Z",
  settings: "M3 7h4m4 0h10M3 17h10m4 0h4M11 7a2 2 0 1 1-4 0 2 2 0 0 1 4 0M17 17a2 2 0 1 1-4 0 2 2 0 0 1 4 0",
  remove: "M3 6h18M9 6V3h6v3M5 6l1 15h12l1-15M10 10v7m4-7v7",
};

function iconButton(container, key, label, action, icon = key) {
  const control = button(container, label, action);
  control.dataset.action = key;
  control.title = label;
  control.setAttribute("aria-label", label);
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("aria-hidden", "true");
  const path = document.createElementNS("http://www.w3.org/2000/svg", "path");
  path.setAttribute("d", actionIcons[icon]);
  svg.append(path);
  control.append(svg);
  return control;
}

function detail(list, label, value) {
  const group = node("div");
  group.append(node("dt", label), node("dd", value));
  list.append(group);
}

export function renderScheduledSources({content, toolbar, lang, invoke, isCurrent, aiPreferences, settings, openSettings,
  sectionNavigation, openLinkedInInbox, onImported, onAnalysisChanged, onScanComplete, returnFocusKey, addedSourceKey}) {
  const tr = (ru, en) => lang === "en" ? en : ru;
  const title = tr("Поиск по расписанию", "Scheduled search");
  const options = vacancyAnalysisOptions(aiPreferences);
  const status = node("p", null, "scheduled-status");
  status.setAttribute("role", "status");
  const listError = node("p", null, "workspace-error");
  listError.setAttribute("role", "alert");
  const loadError = node("p", null, "workspace-error");
  loadError.setAttribute("role", "alert");
  const section = node("section", null, "scheduled-list");
  section.setAttribute("aria-label", tr("Источники", "Sources"));
  section.tabIndex = -1;
  const queues = node("div", null, "scheduled-queues");
  queues.setAttribute("role", "status");
  queues.setAttribute("aria-label", tr("Очереди источников", "Source queues"));
  const list = node("div", null, "scheduled-rows");
  const columns = [tr("Источник", "Source"), tr("Статус", "Status"), tr("Последняя проверка", "Last check"),
    tr("Следующая проверка", "Next check"), tr("Найдено", "Found"), tr("Добавлено", "Added"), tr("Действия", "Actions")];
  const header = node("div", null, "scheduled-columns");
  header.setAttribute("aria-hidden", "true");
  for (const label of columns) header.append(node("span", label));
  const pagination = createPagination({lang, label: tr("Страницы списка источников", "Source list pages"), onPageChange() {
    removalKey = undefined;
    renderRows(null);
    section.focus({preventScroll: true});
    section.scrollIntoView({block: "start"});
  }});
  section.append(queues, list, pagination.element);
  const modes = {
    active: tr("По расписанию", "Scheduled"),
    paused: tr("На паузе", "Paused"),
    stopped: tr("Остановлен", "Stopped"),
    running: tr("Идёт проверка", "Checking"),
    waitingFetch: tr("Ждёт загрузки", "Waiting to fetch"),
    waitingAnalysis: tr("Ждёт ИИ-разбора", "Waiting for AI"),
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
  let visibleRows = [];
  let rows, timer, removalKey, listRequest = 0, renderedAt = 0, editing = false, disposed = false;

  const current = () => !disposed && isCurrent();
  const errorText = cause => providerError(cause, lang);

  function aiNote(showSettings) {
    const note = node("div", null, "scheduled-note");
    const destination = providerNames[options?.provider];
    const message = !options
      ? tr("Talanto, Himalayas, Greenhouse, Lever и Ashby добавляют вакансии в коллекцию без ИИ. Для авторазбора других источников подключите ИИ.",
        "Talanto, Himalayas, Greenhouse, Lever and Ashby add vacancies to the collection without AI. Set up AI to analyze postings from other sources.")
      : options.provider !== "ollama"
        ? tr(`Для авторазбора текст объявлений отправляется в ${destination}.`,
          `Automatic analysis sends posting text to ${destination}.`)
        : tr("Текст объявлений обрабатывает локальная модель Ollama.",
          "Posting text is processed by a local Ollama model.");
    const intro = showSettings ? tr("Поиск работает, пока CareerAssist открыт. ", "Search runs while CareerAssist is open. ") : "";
    note.append(node("p", intro + message));
    if (showSettings && !options && openSettings) button(note, tr("Настроить ИИ", "Set up AI"), openSettings);
    return note;
  }

  function report(message, error = false) {
    const restore = rememberPosition();
    status.textContent = error ? "" : message;
    listError.textContent = error ? message : "";
    restore?.();
  }

  function showLoadError(message) {
    if (loadError.textContent === message) return;
    const restore = rememberPosition();
    loadError.textContent = message;
    restore?.();
  }

  async function reload() {
    if (!current() || editing) return;
    clearTimeout(timer);
    const request = ++listRequest;
    const focused = document.activeElement;
    try {
      const next = await invoke("scheduled_sources");
      if (!current() || editing || request !== listRequest) return;
      showLoadError("");
      const now = Date.now() / 1000;
      const deadlinePassed = next.some(({nextRun, blockedUntil}) =>
        [nextRun, blockedUntil].some(deadline => deadline > renderedAt && deadline <= now));
      if (deadlinePassed || JSON.stringify(rows) !== JSON.stringify(next)) {
        const returnFocus = !rows && (addedSourceKey || returnFocusKey) ? {
          key: addedSourceKey ?? returnFocusKey, action: addedSourceKey ? "settings" : "review", scroll: true,
        } : undefined;
        rows = next;
        renderRows(focused === document.activeElement ? returnFocus : undefined);
      }
    } catch (cause) {
      if (current() && !editing && request === listRequest) {
        showLoadError(errorText(cause));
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
        if (document.activeElement === document.body) section.focus({preventScroll: true});
      }
    } catch (cause) {
      if (current() && !editing) report(errorText(cause), true);
    } finally {
      mutations.delete(key);
      renderRows(removalKey === key ? {key, action: "confirm-removal"} : undefined);
      void reload();
    }
  }

  function updateQueues() {
    let fetching = 0, waitingFetch = 0, analyzing = 0, waitingAnalysis = 0;
    for (const source of rows ?? []) {
      if (!source.running) continue;
      for (const progress of [source.progress, source.analysisProgress]) switch (progress?.phase) {
        case "fetching": fetching++; break;
        case "waitingFetch": waitingFetch++; break;
        case "analyzing": analyzing++; break;
        case "waitingAnalysis": waitingAnalysis++; break;
      }
    }
    const summary = (title, active, waiting) => {
      const group = node("span");
      group.append(node("strong", title), node("span", tr(`В работе ${active} · В очереди ${waiting}`,
        `Active ${active} · Queued ${waiting}`)));
      return group;
    };
    if (fetching || waitingFetch || analyzing || waitingAnalysis) {
      queues.replaceChildren(summary(tr("Загрузка", "Fetching"), fetching, waitingFetch),
        summary(tr("ИИ-разбор", "AI analysis"), analyzing, waitingAnalysis));
    } else queues.replaceChildren();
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

  // Capture at commit time: the user may have scrolled while the request was in flight.
  function rememberPosition() {
    if (!globalThis.window?.scrollY) return;
    let anchor;
    for (const {card, key} of visibleRows) {
      const {top, bottom} = card.getBoundingClientRect();
      if (bottom <= 0) continue;
      if (top >= window.innerHeight) break;
      // A clipped row can lose its progress bar while the next heading stays visible.
      anchor = {key, top};
      if (top >= 0) break;
    }
    if (!anchor) return;
    return () => {
      const current = visibleRows.find(row => row.key === anchor.key);
      if (!current) return;
      const delta = current.card.getBoundingClientRect().top - anchor.top;
      if (delta) window.scrollBy({top: delta, behavior: "instant"});
    };
  }

  function renderRows(preferredFocus) {
    if (!current() || editing) return;
    const restore = preferredFocus === null || preferredFocus?.scroll ? undefined : rememberPosition();
    updateQueues();
    const now = renderedAt = Date.now() / 1000;
    const focused = list.contains(document.activeElement) ? document.activeElement : null;
    const focus = preferredFocus === undefined && focused ? {
      key: focused.closest("[data-source-key]")?.dataset.sourceKey,
      action: focused.dataset.action,
    } : preferredFocus;
    const focusedIndex = focus?.key ? rows?.findIndex(source => keyOf(source) === focus.key) : undefined;
    const {start, end} = pagination.update(rows?.length ?? 0, focusedIndex);
    if (!rows?.length) {
      visibleRows = [];
      list.replaceChildren(node("p", rows
        ? tr("Откройте «Каталог каналов», чтобы добавить первый источник.", "Open the channel directory to add your first source.")
        : tr("Загружаем источники…", "Loading sources…"), "empty"));
      return;
    }
    const page = rows.slice(start, end);
    const samePage = page.length === visibleRows.length &&
      page.every((source, i) => keyOf(source) === visibleRows[i].key);
    const nextRows = page.map((source, i) => {
      const key = keyOf(source);
      const telegram = source.provider === "telegram";
      const analysis = telegram && settings.telegramAnalysisEnabled(source.id);
      const blocked = source.blockedUntil > now;
      const scheduled = source.nextRun > now;
      const pending = mutations.has(key);
      const signature = JSON.stringify([source, analysis, blocked, scheduled, pending, scans.get(key), removalKey === key]);
      if (samePage && visibleRows[i].signature === signature) return visibleRows[i];
      const card = node("article", null, "scheduled-source");
      const summary = node("div", null, "scheduled-source-summary");
      const id = `scheduled-source-${key}`;
      card.dataset.sourceKey = key;
      const sourceName = scheduledProviderNames[source.provider];
      const sourceHeading = node("h2", source.name || sourceName);
      sourceHeading.id = id;
      card.setAttribute("aria-labelledby", id);
      const linkedin = source.provider === "linkedin";
      const running = scans.get(key) ?? source.running;
      const phase = source.progress?.phase;
      const waiting = running && (phase === "waitingFetch" || phase === "waitingAnalysis");
      const state = waiting ? phase : source.mode !== "active" ? source.mode
        : running ? "running" : blocked ? "blocked" : scheduled ? "active" : "due";
      const stateLabel = linkedin && state === "blocked"
        ? tr("Пауза автопоиска", "Automatic search paused") : modes[state];
      const badge = node("span", stateLabel, "scheduled-mode");
      badge.dataset.mode = state;
      const text = node("div", null, "scheduled-source-name");
      const query = telegram ? source.query.replace(/^https:\/\/t\.me\//, "@") : scheduledQueryLabel(source, lang);
      const subtitle = [source.name && !telegram && sourceName, query, displayTelegramFilter(source.filter)].filter(Boolean).join(" · ");
      text.append(sourceHeading, node("small", subtitle || tr("Свежие вакансии", "Latest vacancies")));
      summary.append(providerIcon(source.provider), text);
      const scheduleInfo = node("div", null, "scheduled-state");
      const interval = node("small", tr(`${source.interval} мин`, `${source.interval} min`));
      interval.title = tr("Интервал", "Interval");
      scheduleInfo.append(badge, interval);
      const metadata = node("dl", null, "scheduled-metadata");
      const hasHistory = source.lastError || source.pending || source.lastFound != null || source.lastAdded != null;
      detail(metadata, columns[2], source.lastRun != null
        ? formatTime(source.lastRun)
        : hasHistory ? tr("Нет данных", "No record") : tr("Ещё не запускался", "Never run"));
      let nextCheck = tr("Автозапуск отключён", "Auto-start is off");
      if (source.mode === "active") {
        if (scheduled) nextCheck = formatTime(source.nextRun);
        else if (running) nextCheck = tr("После текущей проверки", "After current check");
        else nextCheck = tr("При ближайшей проверке", "On the next scheduler tick");
      }
      detail(metadata, columns[3], nextCheck);
      detail(metadata, source.provider === "telegram" ? tr("Получено постов", "Posts fetched")
        : tr("Найдено за проверку", "Found on last check"), count(source.lastFound));
      detail(metadata, tr("Добавлено в коллекцию", "Added to collection"), count(source.lastAdded));
      const totals = node("dl", null, "scheduled-queue");
      if (source.pending) detail(totals, linkedin || importsWithoutAI(source.provider)
        ? tr("В очереди", "In queue") : tr("Ждут разбора", "Awaiting analysis"), String(source.pending));
      if (linkedin && source.pending && source.linkedinMissing != null) {
        detail(totals, tr("Ждут описания", "Awaiting descriptions"), count(source.linkedinMissing));
      }
      if (telegram) {
        interval.textContent += analysis
          ? tr(" · ИИ вкл.", " · AI on") : tr(" · ИИ выкл.", " · AI off");
      }

      const controls = node("div", null, "scheduled-source-actions");
      controls.setAttribute("role", "group");
      controls.setAttribute("aria-labelledby", id);
      const run = iconButton(controls, "run", tr("Запустить сейчас", "Run now"), () => scan(source));
      run.disabled = running || scans.has(key) || pending;
      const scheduleLabel = source.mode === "active" ? tr("Пауза", "Pause")
        : source.mode === "paused" ? tr("Возобновить", "Resume") : tr("Включить", "Enable");
      const schedule = iconButton(controls, "schedule", scheduleLabel,
        () => setMode(source, source.mode === "active" ? "paused" : "active"),
        source.mode === "active" ? "pause" : "resume");
      schedule.disabled = pending;
      if (source.mode !== "stopped" || running) {
        const stop = iconButton(controls, "stop", tr("Остановить", "Stop"), () => setMode(source, "stopped"));
        stop.disabled = pending;
      }
      const edit = iconButton(controls, "settings", tr("Настроить", "Settings"), () => renderEditor(source));
      edit.disabled = running || pending;
      if (removalKey !== key) {
        const removeButton = iconButton(controls, "remove", tr("Удалить источник", "Remove source"), () => {
          removalKey = key;
          renderRows({key, action: "confirm-removal"});
        });
        removeButton.disabled = running || pending;
      }
      card.append(summary, scheduleInfo, metadata, controls);
      if (totals.children.length) {
        const queue = node("div", null, "scheduled-extra");
        queue.append(totals);
        if (linkedin && source.pending && openLinkedInInbox) {
          const review = button(queue, tr("Просмотреть вакансии", "Review vacancies"), () => openLinkedInInbox(source.id));
          review.dataset.action = "review";
          review.disabled = pending;
        }
        card.append(queue);
      }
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
      if (running && !waiting) card.append(progressView(source.progress));
      if (running && source.analysisProgress) {
        card.append(source.analysisProgress.phase === "waitingAnalysis"
          ? node("span", tr("Ждёт ИИ-разбора", "Waiting for AI analysis"), "scheduled-mode")
          : progressView(source.analysisProgress));
      }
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
      return {key, card, signature};
    });
    // Emptying the entire list temporarily collapses the document in WebKitGTK.
    if (samePage) {
      nextRows.forEach(({card}, i) => {
        if (card !== visibleRows[i].card) visibleRows[i].card.replaceWith(card);
      });
    } else list.replaceChildren(header, ...nextRows.map(row => row.card));
    visibleRows = nextRows;
    const target = visibleRows.find(row => row.key === focus?.key)?.card;
    if (target && (preferredFocus || !target.contains(focused))) {
      const buttons = [...target.querySelectorAll("button:not(:disabled)")];
      const control = buttons.find(button => button.dataset.action === focus.action) ?? buttons[0];
      control?.focus({preventScroll: !focus.scroll});
    }
    restore?.();
  }

  function renderList({message = "", focus} = {}) {
    editing = false;
    if (sectionNavigation) sectionNavigation.hidden = false;
    toolbar.replaceChildren(node("h1", title));
    const page = node("div", null, "scheduled-page");
    page.append(aiNote(true), status, listError, loadError, section);
    content.replaceChildren(page);
    report(message);
    if (focus && !focus.key) section.focus();
    renderRows(focus);
    void reload();
  }

  function renderEditor(source) {
    editing = true;
    if (sectionNavigation) sectionNavigation.hidden = true;
    ++listRequest;
    clearTimeout(timer);
    const heading = node("h1", tr("Настройки источника", "Source settings"));
    const focus = {key: keyOf(source), action: "settings", scroll: true};
    const back = () => renderList({focus});
    toolbar.replaceChildren(heading);
    const backButton = button(toolbar, tr("К источникам", "Back to sources"), back, "section-back");
    const page = node("div", null, "scheduled-page");
    const form = createSourceForm({provider: source.provider, source, lang, settings, aiPreferences, invoke,
      isCurrent: current, back, setTelegramAnalysis, setBusy(value) { backButton.disabled = value; },
      onSourceSaved(saved) {
        updateSource(saved);
        renderList({message: tr("Настройки сохранены.", "Settings saved."), focus});
      }});
    page.append(form);
    content.replaceChildren(page);
    heading.tabIndex = -1;
    heading.focus();
  }

  renderList();
  return () => {
    disposed = true;
    clearTimeout(timer);
  };
}

// The directory chooses the provider. Existing searches keep their original provider and query.
export function createSourceForm({provider, source, lang, aiPreferences, settings, invoke,
  isCurrent, back, setTelegramAnalysis, setBusy, onSourceSaved}) {
  const tr = (ru, en) => lang === "en" ? en : ru;
  const options = vacancyAnalysisOptions(aiPreferences);
  const board = companyBoardExamples[provider];
  const telegram = provider === "telegram";
  const latest = Boolean(catalogExamples[provider]);
  const form = node("form", null, source ? "card workspace-form scheduled-edit" : "workspace-form directory-form");
  if (source) form.append(node("h2", scheduledProviderNames[provider]));
  const linkedin = provider === "linkedin" ? appendLinkedInMode(form, lang) : null;
  const directory = node("input");
  directory.type = "checkbox";
  directory.checked = Boolean(board) && (!source || usesDirectory(source));
  directory.disabled = Boolean(source);
  if (board) {
    const toggle = node("label", null, "directory-toggle");
    toggle.append(directory, node("span", tr("Искать по каталогу компаний", "Search the company directory")));
    form.append(toggle);
  }
  const query = input(form, telegram ? tr("Ссылка на публичный канал", "Public channel URL")
    : board ? tr("Страница вакансий компании", "Company job board URL")
    : tr("Запрос или ссылка на поиск", "Query or search URL"), {
    type: board || telegram ? "url" : "text", maxLength: 4096, readOnly: Boolean(source),
    value: directory.checked ? "" : source?.query ?? "",
    placeholder: board ?? catalogExamples[provider] ?? (telegram ? "https://t.me/example_jobs" : tr("Например, PHP-разработчик", "For example, PHP developer")),
  });
  const hint = node("small");
  form.append(hint);
  const error = node("p", null, "workspace-error");
  error.setAttribute("role", "alert");
  directory.onchange = () => {
    error.textContent = "";
    query.parentElement.hidden = query.disabled = directory.checked;
    query.required = !latest && !directory.checked;
    hint.textContent = directory.checked
      ? tr("Поиск загрузит каталог ats-directory с GitHub и проверит до 10 компаний за раз. Лимит вакансий общий.",
        "Each check loads ats-directory from GitHub and searches up to 10 companies with one shared job limit.")
      : source ? tr("Для другого запроса добавьте новый источник.", "Add a new source to search for something else.")
        : latest ? tr("Оставьте поле пустым, чтобы получать свежие вакансии.", "Leave blank to get the latest jobs.") : "";
    hint.hidden = !hint.textContent;
  };
  if (linkedin) {
    hint.hidden = true;
    linkedin.edit(source, query);
  } else directory.onchange();
  const filter = board || telegram ? input(form, board
    ? tr("Текст в названии, описании или локации", "Text in title, description or location")
    : tr("Слова в тексте поста", "Words in post text"), {
      value: telegram ? displayTelegramFilter(source.filter) : source?.filter ?? "", maxLength: 200,
      placeholder: telegram ? "PHP | Laravel" : tr("Например, PHP", "For example, PHP"),
    }) : null;
  if (telegram) form.append(node("small", tr("Разделяйте фразы знаком | с пробелами.",
    "Separate phrases with a space on each side of |.")));
  const name = input(form, tr("Название поиска (необязательно)", "Search name (optional)"),
    {value: source?.name ?? "", maxLength: 120, placeholder: tr("Например, Бэкенд на удалёнке", "For example, Remote backend")});
  const analyze = node("input");
  if (telegram) {
    analyze.type = "checkbox";
    analyze.checked = settings.telegramAnalysisEnabled(source.id);
    const toggle = node("label", null, "directory-toggle");
    toggle.append(analyze, node("span", tr("Автоматически разбирать посты с ИИ", "Automatically analyze posts with AI")));
    form.append(toggle);
  }
  const limits = node("div", null, "directory-pair");
  const interval = input(limits, tr("Интервал, мин", "Interval in minutes"), {
    type: "number", min: telegram ? 5 : 30, max: 10080, required: true, value: source?.interval ?? 60,
  });
  const limit = input(limits, telegram ? tr("Постов за разбор", "Posts per batch")
    : tr("Вакансий за проверку", "Maximum jobs per check"), {
    type: "number", min: 1, max: 100, required: true, value: source?.limit ?? 20,
  });
  form.append(limits);
  const note = node("div", null, "directory-note");
  const description = node("span");
  note.append(directoryIcon("info"), description);
  analyze.onchange = () => {
    const intro = tr("Поиск работает, пока CareerAssist открыт. ", "Search runs while CareerAssist is open. ");
    const info = !options && importsWithoutAI(provider)
      ? tr("Вакансии попадут в коллекцию с описанием и ссылкой.", "Matching jobs will appear in your collection with descriptions and links.")
      : !options || telegram && !analyze.checked
        ? tr("До включения авторазбора объявления останутся в локальной очереди.",
          "Postings will wait in the local queue until automatic analysis is enabled.")
        : options.provider === "ollama" ? tr("Текст объявлений обрабатывает локальная модель Ollama.",
          "A local Ollama model processes posting text.")
          : tr(`Для авторазбора текст объявлений передаётся в ${providerNames[options.provider]}.`,
            `Automatic analysis sends posting text to ${providerNames[options.provider]}.`);
    description.textContent = intro + info;
  };
  analyze.onchange();
  const save = node("button", source ? tr("Сохранить настройки", "Save settings")
    : tr("Включить автопоиск", "Enable scheduled search"), "primary");
  save.type = "submit";
  form.append(note, error);
  if (source) {
    const actions = node("div", null, "actions");
    actions.append(save);
    button(actions, tr("Отмена", "Cancel"), back);
    form.append(actions);
  } else {
    save.prepend(directoryIcon("clock"));
    form.append(save);
  }
  form.onsubmit = async event => {
    event.preventDefault();
    if (save.disabled || !isCurrent()) return;
    const criteria = directory.checked ? directoryQuery : linkedin?.select.value === "recommendations" ? "" : query.value.trim();
    if (board && !directory.checked && criteria === directoryQuery) {
      error.textContent = tr("Укажите ссылку на компанию или выберите поиск по каталогу.",
        "Enter a company URL or select the company directory.");
      query.focus();
      return;
    }
    if (query.required && !criteria) {
      query.value = "";
      query.reportValidity();
      return;
    }
    const draft = {id: source?.id ?? null, provider, name: name.value.trim(), query: criteria,
      filter: telegram ? saveTelegramFilter(filter.value, source.filter) : filter?.value.trim() ?? "",
      interval: Number(interval.value), limit: Number(limit.value)};
    if (linkedin) draft.linkedinMode = linkedin.select.value;
    const focused = document.activeElement;
    error.textContent = "";
    save.disabled = form.inert = true;
    setBusy(true);
    try {
      const saved = await invoke("save_scheduled_source", {source: draft});
      if (telegram) setTelegramAnalysis(saved.id, analyze.checked);
      if (isCurrent()) onSourceSaved(saved);
    } catch (cause) {
      if (isCurrent()) error.textContent = providerError(cause, lang);
    } finally {
      setBusy(false);
      save.disabled = form.inert = false;
      if (isCurrent() && form.isConnected && form.contains(focused)) focused.focus({preventScroll: true});
    }
  };
  return form;
}
