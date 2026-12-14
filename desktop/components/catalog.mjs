const labels = {
  ru: {
    catalog: "Общие вакансии jobAssist", back: "К вакансиям", site: "Адрес API jobAssist",
    email: "Электронная почта", requestCode: "Получить код по почте", code: "Код из письма",
    signIn: "Открыть каталог", change: "Сменить подключение", previous: "Назад", next: "Дальше",
    page: "Страница", empty: "На этой странице нет общих вакансий.", preview: "Посмотреть вакансию",
    returnToList: "К списку", required: "Обязательные навыки, по одному на строку",
    add: "Добавить в мои вакансии", missing: "Добавьте хотя бы один навык для сопоставления.",
    loading: "Загружаем вакансии…", sending: "Запрашиваем код…", signingIn: "Проверяем код…",
    opening: "Открываем вакансию…", saving: "Сохраняем в коллекцию…", source: "Источник",
  },
  en: {
    catalog: "Shared jobAssist vacancies", back: "Back to vacancies", site: "jobAssist API address",
    email: "Email address", requestCode: "Send email code", code: "Code from your email",
    signIn: "Open catalog", change: "Change connection", previous: "Previous", next: "Next",
    page: "Page", empty: "No shared vacancies on this page.", preview: "View vacancy",
    returnToList: "Back to results", required: "Required skills, one per line",
    add: "Add to my vacancies", missing: "Add at least one skill for matching.",
    loading: "Loading vacancies…", sending: "Requesting a code…", signingIn: "Verifying code…",
    opening: "Opening vacancy…", saving: "Saving to collection…", source: "Source",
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
  const t = labels[lang] ?? labels.ru;
  const tr = (ru, en) => lang === "en" ? en : ru;
  const panel = el("section", null, "catalog-panel");
  const status = el("p", null, "import-status");
  status.setAttribute("role", "status");
  const error = el("p", "", "workspace-error");
  error.setAttribute("role", "alert");
  toolbar.replaceChildren(el("h1", t.catalog), button(t.back, back, "section-back"));
  content.replaceChildren(status, error, panel);
  let site = "", email = "", token = "", page = null, busy = false;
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
      if (isCurrent()) error.textContent = errorText(cause, lang);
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

  function credentials() {
    token = "";
    page = null;
    const form = el("form", null, "card workspace-form");
    const fields = el("div", null, "workspace-fields");
    form.append(fields);
    const address = field(fields, t.site, el("input"));
    address.type = "url";
    address.placeholder = "https://api.homeassistjob.com/api/v2";
    address.value = site;
    address.required = true;
    const mail = field(fields, t.email, el("input"));
    mail.type = "email";
    mail.value = email;
    mail.required = true;
    submit(form, t.requestCode, async () => {
      const code = await perform(t.sending, async () => {
        site = address.value.trim();
        email = mail.value.trim();
        await invoke("catalog_request_code", {site, email});
        if (isCurrent()) return verification();
      });
      if (isCurrent()) code?.focus();
    });
    screen(form);
  }

  function verification() {
    const form = el("form", null, "card workspace-form");
    form.append(el("p", tr("Код отправлен на ", "Code sent to ") + email + " · " + site));
    const code = field(form, t.code, el("input"));
    code.type = "text";
    code.autocomplete = "one-time-code";
    code.inputMode = "numeric";
    code.required = true;
    submit(form, t.signIn, () => perform(t.signingIn, async () => {
      const access = await invoke("catalog_verify_code", {site, email, code: code.value.trim()});
      if (!isCurrent()) return;
      token = access;
      code.value = "";
      showList();
      await loadPage(1);
    }), button(t.change, credentials));
    screen(form);
    return code;
  }

  async function loadPage(number) {
    const result = await invoke("catalog_list", {site, token, page: number});
    if (!isCurrent()) return;
    page = result;
    showList();
  }

  function showList() {
    const controls = el("div", null, "actions");
    controls.append(
      button(tr("Поделиться вакансиями", "Share vacancies"), async () => {
        const serial = ++publicationGeneration;
        const active = () => isCurrent() && serial === publicationGeneration;
        try {
          const {renderPublication} = await import("./publication.mjs");
          if (active()) await renderPublication({site, token, lang, invoke, content:panel, isCurrent:active, back:showList});
        } catch (cause) { if (active()) error.textContent = errorText(cause, lang); }
      }),
      button(t.change, credentials)
    );
    const connection = el("div", null, "catalog-connection");
    connection.append(el("p", site, "page-context"), controls);
    screen(connection);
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
      card.append(el("h3", row.title), button(t.preview, () => perform(t.opening, async () => {
        const entry = await invoke("catalog_detail", {site,token,id:row.id});
        if (isCurrent()) showPreview(entry);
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

  function importItem(row, skills) {
    return invoke("catalog_import", {site, remoteId:row.id,
      item:{id:null, title:row.title, company:row.company || "", skills},
      description:row.description || "", url:row.url || ""});
  }

  function showPreview(row) {
    const form = el("form", null, "card workspace-form");
    if (row.company) form.append(el("p", row.company, "company"));
    form.append(el("h2", row.title));
    if (row.description) form.append(el("p", row.description));
    if (row.url) form.append(el("p", t.source + " · " + row.url));
    const input = field(form, t.required, el("textarea"));
    input.rows = 4;
    input.value = row.skills.join("\n");
    submit(form, t.add, () => perform(t.saving, async () => {
      const skills = input.value.split(/\r?\n/u).map(s => s.trim()).filter(Boolean);
      if (!skills.length) { throw new Error(t.missing); }
      const result = await importItem(row, skills);
      await afterImport(result);
    }), button(t.returnToList, showList));
    screen(form);
  }

  async function prepareBatch() {
    const items = new Map();
    const fetchPage = number => invoke("catalog_list", {site, token, page:number});
    const first = await fetchPage(1);
    if (!isCurrent()) return;
    for (const row of first.items) items.set(row.id, row);
    for (let number = 2; number <= first.lastPage; number++) {
      status.textContent = t.loading + " " + number + " / " + first.lastPage;
      const result = await fetchPage(number);
      if (!isCurrent()) return;
      for (const row of result.items) items.set(row.id, row);
      if (number >= result.lastPage) break;
    }
    const available = [...items.values()].filter(row => row.skills.length);
    const skipped = [...items.values()].filter(row => !row.skills.length);
    const summary = el("section", null, "card workspace-form");
    const actions = el("div", null, "actions import-decisions");
    summary.append(el("h2", tr("Проверка импорта", "Review import")),
      el("p", tr("Вакансий с обязательными навыками", "Vacancies with required skills") + " · " + available.length));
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
      actions.append(button(tr("Подтвердить импорт", "Confirm import"), () => perform(t.saving, () => runBatch(available)), "primary"));
    }
    actions.append(button(t.returnToList, showList));
    summary.append(actions);
    screen(summary);
  }

  async function runBatch(rows) {
    let added = 0, existing = 0;
    const failures = [];
    for (const [index, row] of rows.entries()) {
      if (!isCurrent()) break;
      status.textContent = t.saving + " " + (index + 1) + " / " + rows.length;
      try {
        const result = await importItem(row, row.skills);
        if (result.existing) existing++; else added++;
      } catch (cause) { failures.push([row.title, errorText(cause, lang)]); }
    }
    const failed = failures.length;
    onBatchComplete?.({added, existing, failed, remaining: rows.length - added - existing - failed});
    if (added || existing) await afterBatchImport?.();
    if (!isCurrent()) return;
    const result = el("section", null, "card workspace-form import-result");
    result.append(el("h2", tr("Итог импорта", "Import results")),
      el("p", tr("Добавлено", "Added") + " · " + added),
      el("p", tr("Уже в коллекции", "Already in collection") + " · " + existing));
    if (failures.length) {
      const list = el("ul");
      for (const [title, why] of failures) list.append(el("li", title + " — " + why));
      result.append(el("h3", tr("Не удалось добавить", "Could not import")), list);
    }
    result.append(button(t.returnToList, showList));
    screen(result);
  }

  credentials();
}
