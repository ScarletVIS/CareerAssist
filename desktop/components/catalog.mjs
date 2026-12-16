import {catalogExchange, defaultSite, importVacancy, needsSignIn} from "./catalog-exchange.mjs";

const labels = {
  ru: {
    catalog: "Обмен вакансиями с jobAssist", back: "К настройкам", previous: "Назад", next: "Дальше",
    page: "Страница", empty: "На этой странице нет общих вакансий.", preview: "Посмотреть вакансию",
    returnToList: "К списку", required: "Обязательные навыки, по одному на строку",
    add: "Добавить в мои вакансии", missing: "Добавьте хотя бы один навык для сопоставления.",
    loading: "Загружаем вакансии…",
    opening: "Открываем вакансию…", saving: "Сохраняем в коллекцию…", source: "Источник",
    logout: "Выйти из jobAssist",
    existing: "Уже в коллекции", open: "Открыть в коллекции", link: "Связать и открыть",
    match: "В коллекции найдена такая же вакансия. Сохраним связь с jobAssist, ваши правки и отклики останутся без изменений.",
  },
  en: {
    catalog: "jobAssist vacancy exchange", back: "Back to settings", previous: "Previous", next: "Next",
    page: "Page", empty: "No shared vacancies on this page.", preview: "View vacancy",
    returnToList: "Back to results", required: "Required skills, one per line",
    add: "Add to my vacancies", missing: "Add at least one skill for matching.",
    loading: "Loading vacancies…",
    opening: "Opening vacancy…", saving: "Saving to collection…", source: "Source",
    logout: "Sign out of jobAssist",
    existing: "Already in collection", open: "Open in collection", link: "Link and open",
    match: "This vacancy matches an existing local record. Linking it to jobAssist keeps your edits and applications intact.",
  },
};

function el(tag, text, className) {
  const element = document.createElement(tag);
  if (text != null) element.textContent = text;
  if (className) element.className = className;
  return element;
}

function button(title, action, className) {
  const element = el("button", title, className);
  element.type = "button";
  element.onclick = action;
  return element;
}

function field(parent, title, input) {
  const label = el("label", title);
  label.append(input);
  parent.append(label);
  return input;
}

function errorText(cause, lang) {
  const text = cause instanceof Error ? cause.message : String(cause);
  const [ru, en] = text.split(" / ");
  if (en && /[А-Яа-яЁё]/u.test(ru)) return lang === "en" ? en : ru;
  return text;
}

export async function renderCatalog({invoke, lang, content, toolbar, isCurrent, back, afterImport, afterBatchImport, onBatchComplete}) {
  const exchange = catalogExchange(invoke);
  const account = exchange.account;
  if (!account || exchange.signingOut) return back();
  const {email, sessionId} = account;
  const connected = () => isCurrent() && exchange.account === account;
  const t = labels[lang] ?? labels.ru;
  const tr = (ru, en) => lang === "en" ? en : ru;
  const panel = el("section", null, "catalog-panel");
  const status = el("p", null, "import-status");
  status.setAttribute("role", "status");
  const error = el("p", "", "workspace-error");
  error.setAttribute("role", "alert");
  toolbar.replaceChildren(el("h1", t.catalog), button(t.back, back, "section-back"));
  content.replaceChildren(status, error, panel);
  const publicationDrafts = new Map();
  let page = null, busy = false;
  let publicationGeneration = 0;

  function screen(...children) {
    ++publicationGeneration;
    panel.replaceChildren(...children);
    error.textContent = "";
    status.textContent = "";
  }

  async function perform(message, operation) {
    if (busy || !isCurrent()) return;
    busy = true;
    panel.inert = true;
    status.textContent = message;
    error.textContent = "";
    try {
      return await operation();
    } catch (cause) {
      if (!expired(cause) && connected()) error.textContent = errorText(cause, lang);
    } finally {
      busy = false;
      panel.inert = false;
      status.textContent = "";
    }
  }

  function submit(form, caption, handler, secondary) {
    const action = el("button", caption, "primary");
    action.type = "submit";
    const actions = el("div", null, "actions import-decisions");
    actions.append(action);
    if (secondary) actions.append(secondary);
    form.append(actions);
    form.onsubmit = event => { event.preventDefault(); return handler(); };
  }

  function expired(cause) {
    // A request can finish in Settings, or after another account signed in.
    if (exchange.account !== account || !needsSignIn(cause)) return false;
    if (exchange.signingOut) return true;
    exchange.error = cause;
    exchange.disconnect();
    return true;
  }

  async function loadPage(number) {
    const result = await invoke("catalog_list", {sessionId, page: number});
    if (!connected()) return;
    page = result;
    showList();
  }

  function refreshList(number) {
    // Never fall back to pre-import flags if a refresh fails.
    page = null;
    showList();
    return perform(t.loading, () => loadPage(number));
  }

  function exchangeControls(share) {
    const box = el("section", null, "card workspace-form catalog-exchange");
    const name = tr("Двусторонний обмен", "Two-way exchange");
    const actions = el("div", null, "catalog-connection");
    const toggle = button("", () => exchange.enabled ? exchange.stop() : exchange.enable());
    toggle.setAttribute("role", "switch");
    toggle.setAttribute("aria-label", name);
    toggle.setAttribute("aria-describedby", "exchange-info");
    const sync = button(tr("Синхронизировать сейчас", "Sync now"), () => exchange.sync());
    const info = el("p", tr(
      "Каждые 5 минут загружаем общие вакансии с навыками. Новые вакансии, которые вы добавите вручную или импортируете после включения, увидят все пользователи сайта. Публикуются название, компания, описание и ссылка. Профиль, резюме и отклики остаются на устройстве.",
      "Every 5 minutes, import shared vacancies with skills. All site users will see vacancies you add manually or import after enabling exchange, including the title, company, description and link. Your profile, résumés and applications stay on this device."));
    info.id = "exchange-info";
    const manual = el("small", tr("Чтобы отредактировать и отправить вакансии вручную, сначала выключите обмен.",
      "Disable exchange before editing and sharing vacancies manually."));
    const summary = el("p");
    summary.setAttribute("role", "status");
    const warning = el("p", "", "workspace-error");
    warning.setAttribute("role", "alert");
    const buttons = el("div", null, "actions");
    buttons.append(sync, toggle);
    actions.append(el("h2", name), buttons);
    box.append(actions, info, el("small", tr(
      "Действует до выхода, закрытия приложения или истечения сеанса. Старые вакансии и очередь поиска автоматически не публикуются.",
      "Ends on sign-out, app close or session expiry. Existing jobs and the scheduled search inbox are never posted automatically.")), summary, manual, warning);
    const serial = publicationGeneration;
    exchange.changed = (initial = false) => {
      if (!isCurrent()) return;
      if (!connected()) {
        exchange.changed = null;
        publicationDrafts.clear();
        return back();
      }
      panel.inert = busy || exchange.signingOut;
      toggle.textContent = exchange.enabled ? tr("Выключить обмен", "Disable exchange") : tr("Включить обмен", "Enable exchange");
      toggle.setAttribute("aria-checked", String(exchange.enabled));
      toggle.disabled = !exchange.enabled && exchange.running;
      share.disabled = exchange.enabled || exchange.running;
      manual.hidden = !share.disabled;
      sync.hidden = !exchange.enabled;
      sync.disabled = exchange.running;
      const result = exchange.result;
      summary.textContent = exchange.running ? tr("Идёт обмен…", "Syncing…")
        : !exchange.enabled ? tr("Обмен выключен", "Exchange disabled")
        : result ? [tr("Добавлено", "Added") + " " + result.added, tr("Опубликовано", "Published") + " " + result.published,
          tr("Без навыков", "Missing skills") + " " + result.skipped, tr("Ошибки", "Errors") + " " + result.failed].join("  ·  ") : "";
      warning.textContent = exchange.error ? errorText(exchange.error, lang) : "";
      if (!initial && !exchange.running && exchange.enabled && result && (result.added || result.published)
          && serial === publicationGeneration && !busy) void refreshList(page?.page ?? 1);
    };
    exchange.changed(true);
    return box;
  }

  function showList() {
    const controls = el("div", null, "actions");
    const share = button(tr("Поделиться вакансиями", "Share vacancies"), async () => {
      if (exchange.enabled || exchange.running || !connected()) return;
      const serial = ++publicationGeneration;
      const active = () => connected() && serial === publicationGeneration && !exchange.enabled;
      try {
        const {renderPublication} = await import("./publication.mjs");
        if (active()) await renderPublication({site:defaultSite, email, sessionId, lang, invoke, content:panel, drafts:publicationDrafts,
          isCurrent:active, expired, back:changed => {
            publicationDrafts.clear();
            return changed ? refreshList(1) : showList();
          }});
      } catch (cause) { if (!expired(cause) && active()) error.textContent = errorText(cause, lang); }
    }, "primary");
    controls.append(share);
    const connection = el("div", null, "catalog-connection");
    connection.append(el("p", [email, defaultSite].filter(Boolean).join(" · "), "page-context"), button(t.logout, exchange.signOut));
    screen(connection);
    panel.append(exchangeControls(share), controls);
    if (!page) {
      controls.append(button(tr("Загрузить вакансии", "Load vacancies"), () => perform(t.loading, () => loadPage(1))));
      return;
    }
    controls.append(button(tr("Импорт со всех страниц", "Import from all pages"),
      () => perform(t.loading, prepareBatch)));
    const cards = el("div", null, "import-cards");
    panel.append(cards);
    if (!page.items.length) cards.append(el("p", t.empty, "empty"));
    for (const row of page.items) {
      const card = el("article", null, "card catalog-entry");
      if (row.company) card.append(el("p", row.company, "company"));
      card.append(el("h3", row.title), el("small", "jobAssist #" + row.id));
      if (row.localId != null) card.append(el("strong", t.existing));
      if (row.linked && row.localId != null) card.append(openLocal(row.localId));
      else card.append(button(t.preview, () => perform(t.opening, async () => {
        const entry = await invoke("catalog_detail", {sessionId,id:row.id});
        if (connected()) showPreview(entry);
      })));
      cards.append(card);
    }
    const pagination = el("div", null, "actions catalog-pagination");
    const previous = button(t.previous, () => perform(t.loading, () => loadPage(page.page - 1)));
    const next = button(t.next, () => perform(t.loading, () => loadPage(page.page + 1)));
    previous.disabled = page.page <= 1;
    next.disabled = page.page >= page.lastPage;
    pagination.append(previous, el("span", t.page + " " + page.page + " / " + page.lastPage), next);
    panel.append(pagination);
  }

  function openLocal(id) {
    return button(t.open, () => perform(t.opening, () => afterImport({id, existing:true})));
  }

  function importItem(row, skills) {
    return importVacancy(invoke, sessionId, row, skills);
  }

  function showPreview(row) {
    const form = el("form", null, "card workspace-form");
    if (row.company) form.append(el("p", row.company, "company"));
    form.append(el("h2", row.title));
    if (row.description) form.append(el("p", row.description));
    if (row.url) form.append(el("p", t.source + " · " + row.url));
    if (row.localId != null) {
      form.append(el("strong", t.existing));
      if (row.linked) form.append(openLocal(row.localId), button(t.returnToList, showList));
      else {
        form.append(el("p", t.match));
        submit(form, t.link, () => perform(t.saving, async () => {
          const result = await importItem(row, row.skills);
          if (connected()) await afterImport(result);
        }), button(t.returnToList, showList));
      }
      screen(form);
      return;
    }
    const input = field(form, t.required, el("textarea"));
    input.rows = 4;
    input.value = row.skills.join("\n");
    submit(form, t.add, () => perform(t.saving, async () => {
      const skills = input.value.split(/\r?\n/u).map(s => s.trim()).filter(Boolean);
      if (!skills.length) { throw new Error(t.missing); }
      const result = await importItem(row, skills);
      if (connected()) await afterImport(result);
    }), button(t.returnToList, showList));
    screen(form);
  }

  async function prepareBatch() {
    const items = new Map();
    const fetchPage = number => invoke("catalog_list", {sessionId, page:number});
    const first = await fetchPage(1);
    if (!connected()) return;
    for (const row of first.items) items.set(row.id, row);
    for (let number = 2; number <= first.lastPage; number++) {
      status.textContent = t.loading + " " + number + " / " + first.lastPage;
      const result = await fetchPage(number);
      if (!connected()) return;
      for (const row of result.items) items.set(row.id, row);
      if (number >= result.lastPage) break;
    }
    const rows = [...items.values()];
    const known = rows.filter(row => row.localId != null);
    const available = rows.filter(row => row.localId == null && row.skills.length);
    const skipped = rows.filter(row => row.localId == null && !row.skills.length);
    const matches = known.filter(row => !row.linked);
    const summary = el("section", null, "card workspace-form");
    const actions = el("div", null, "actions import-decisions");
    summary.append(el("h2", tr("Проверка импорта", "Review import")),
      el("p", tr("К добавлению", "To add") + " · " + available.length),
      el("p", t.existing + " · " + known.length));
    if (matches.length) {
      const details = el("details");
      const list = el("ul");
      for (const row of matches) list.append(el("li", row.title));
      details.append(el("summary", tr("Связать с существующими без изменения данных", "Link to existing records without changing your data") + " · " + matches.length), list);
      summary.append(details);
    }
    if (skipped.length) {
      const details = el("details");
      details.append(el("summary", tr("Пропущены без навыков", "Skipped without skills") + " · " + skipped.length),
        el("p", tr("Добавить навыки можно при просмотре отдельной вакансии.",
          "Open an individual vacancy to add its required skills.")));
      const list = el("ul");
      for (const row of skipped) list.append(el("li", row.title));
      details.append(list);
      summary.append(details);
    }
    if (available.length) {
      const details = el("details");
      details.append(el("summary", tr("Список для импорта", "Vacancies to import")));
      const list = el("ul");
      for (const row of available) list.append(el("li", row.title));
      details.append(list);
      summary.append(details);
    }
    if (available.length || matches.length) actions.append(button(tr("Подтвердить импорт", "Confirm import"),
      () => perform(t.saving, () => runBatch([...matches, ...available], known.length - matches.length)), "primary"));
    actions.append(button(t.returnToList, showList));
    summary.append(actions);
    screen(summary);
  }

  async function runBatch(rows, linked) {
    let added = 0, existing = linked;
    const failures = [];
    for (const [index, row] of rows.entries()) {
      if (!connected()) break;
      status.textContent = t.saving + " " + (index + 1) + " / " + rows.length;
      try {
        const result = await importItem(row, row.skills);
        if (result.existing) existing++; else added++;
      } catch (cause) {
        failures.push([row.title, errorText(cause, lang)]);
        if (expired(cause)) break;
      }
    }
    const failed = failures.length;
    onBatchComplete?.({added, existing, failed, remaining: rows.length + linked - added - existing - failed});
    if (added || existing) await afterBatchImport?.();
    if (!connected()) return;
    const result = el("section", null, "card workspace-form import-result");
    result.append(el("h2", tr("Итог импорта", "Import results")),
      el("p", tr("Добавлено", "Added") + " · " + added),
      el("p", t.existing + " · " + existing));
    if (failures.length) {
      const list = el("ul");
      for (const [title, why] of failures) list.append(el("li", title + " — " + why));
      result.append(el("h3", tr("Не удалось добавить", "Could not import")), list);
    }
    result.append(button(t.returnToList, () => refreshList(page.page)));
    screen(result);
  }

  await refreshList(1);
}
