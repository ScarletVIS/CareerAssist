function node(tag, value, className) {
  const element = document.createElement(tag);
  if (value != null) element.textContent = value;
  if (className) element.className = className;
  return element;
}

function field(container, label, type) {
  const wrapper = node("label", label);
  const input = node("input");
  input.type = type;
  wrapper.append(input);
  container.append(wrapper);
  return input;
}

function button(container, label, action) {
  const control = node("button", label);
  control.type = "button";
  control.onclick = action;
  container.append(control);
  return control;
}

export function renderVacancySearches({host, lang, invoke, isCurrent, openInbox, readSearch, errorMessage, provider, sourceName}) {
  const tr = (ru, en) => lang === "en" ? en : ru;
  const linkedIn = provider === "linkedin";
  const latest = tr("Последние вакансии", "Latest vacancies");
  const section = node("details", null, "workspace-form");
  section.append(node("summary", tr("Поиск по расписанию", "Scheduled searches")));
  const form = node("form");
  const fields = node("div", null, "workspace-fields");
  const query = field(fields, tr("Запрос для расписания", "Scheduled search query"), "text");
  query.required = linkedIn || provider === "hh";
  if (!query.required) query.placeholder = latest;
  query.maxLength = 4096;
  const interval = field(fields, tr("Интервал проверки, минуты", "Check interval in minutes"), "number");
  interval.min = "30";
  interval.max = "10080";
  interval.required = true;
  const limit = field(fields, tr("Максимум вакансий за проверку", "Maximum jobs per check"), "number");
  limit.min = "1";
  limit.max = "100";
  limit.required = true;
  let contact, token, clearToken;
  if (provider === "hh") {
    contact = field(fields, tr("Почта разработчика для расписания hh.ru", "hh.ru developer email for this schedule"), "email");
    contact.required = true;
    token = field(fields, tr("Токен для расписания hh.ru", "hh.ru token for this schedule"), "password");
    token.autocomplete = "off";
    const clearTokenLabel = node("label", null, "intake-choice");
    clearToken = node("input");
    clearToken.type = "checkbox";
    clearToken.onchange = () => { token.disabled = clearToken.checked; };
    clearTokenLabel.append(clearToken, node("span", tr("Удалить токен текущего сеанса", "Remove the current session token")));
    form.append(fields, node("small", tr("Почта сохраняется с поиском. Токен из этой формы действует до закрытия CareerAssist.",
      "The search stores the email. A token entered here lasts until CareerAssist closes.")), clearTokenLabel);
  } else {
    form.append(fields);
  }
  const enabledLabel = node("label", null, "intake-choice");
  const enabled = node("input");
  enabled.type = "checkbox";
  enabledLabel.append(enabled, node("span", tr("Искать автоматически", "Search automatically")));
  const actions = node("div", null, "actions");
  const save = node("button", null, "primary");
  save.type = "submit";
  actions.append(save);
  const cancel = button(actions, tr("Отмена", "Cancel"), () => edit());
  form.append(enabledLabel, actions);
  const status = node("p");
  status.setAttribute("role", "status");
  const listActions = node("div", null, "actions");
  button(listActions, tr("Обновить список", "Refresh saved searches"), () => reload());
  const list = node("div", null, "telegram-channel-list");
  section.append(node("small", tr(
    "Пока CareerAssist открыт, новые вакансии добавляются в очередь на просмотр.",
    "While CareerAssist is open, new vacancies are added to the review queue."
  )), form, listActions, status, list);
  host.append(section);

  const formatDate = new Intl.DateTimeFormat(lang, {dateStyle: "short", timeStyle: "short"});
  let editing;
  let confirming;
  let rows = [];
  let busy = false;
  let request = 0;

  function edit(search) {
    editing = search;
    const defaults = readSearch();
    query.value = search?.input ?? defaults.input;
    query.readOnly = Boolean(search);
    interval.value = search?.intervalMinutes ?? 60;
    limit.value = search?.limit ?? (defaults.limit || 20);
    enabled.checked = search?.enabled ?? true;
    if (contact) {
      contact.value = search?.contact ?? defaults.contact;
      token.value = search ? "" : defaults.token;
      token.disabled = false;
      clearToken.checked = false;
      clearToken.parentElement.hidden = !search;
    }
    save.textContent = search ? tr("Сохранить настройки", "Save search settings") : tr("Добавить поиск", "Add saved search");
    cancel.hidden = !search;
    status.textContent = "";
  }

  function renderRows() {
    const cards = rows.map(search => {
      const card = node("section", null, "card telegram-channel");
      card.append(node("h3", search.input || latest));
      const date = new Date((search.nextAt ?? NaN) * 1000);
      const next = Number.isFinite(date.getTime()) ? formatDate.format(date) : "";
      card.append(node("p", search.enabled
        ? tr(`Каждые ${search.intervalMinutes} мин.`, `Every ${search.intervalMinutes} min`) +
          (next ? " · " + tr("Следующая проверка", "Next check") + " " + next : "")
        : tr("Автопоиск приостановлен", "Automatic search paused")));
      if (search.lastError) card.append(node("p", errorMessage(search.lastError), "workspace-error"));
      const rowActions = node("div", null, "actions");
      if (confirming === search.id) {
        card.append(node("p", tr("Удалить поиск и его очередь?", "Remove this search and its review queue?")));
        button(rowActions, tr("Подтвердить удаление", "Confirm removal"), () => mutate(async () => {
          await invoke(linkedIn ? "remove_linkedin_search" : "remove_vacancy_search", {id: search.id});
          confirming = undefined;
          if (editing?.id === search.id) edit();
        }));
        button(rowActions, tr("Отмена", "Cancel"), () => { confirming = undefined; renderRows(); });
      } else {
        const review = button(rowActions, tr("К просмотру", "Review vacancies") + ` · ${search.pending}`, () => openInbox(search.id));
        review.disabled = !search.pending;
        button(rowActions, tr("Проверить сейчас", "Check now"), () => mutate(async () => {
          status.textContent = tr(`Проверяем ${sourceName}…`, `Checking ${sourceName}…`);
          const result = await invoke(linkedIn ? "scan_linkedin_search" : "scan_vacancy_search", {id: search.id});
          status.textContent = result.lastError ? errorMessage(result.lastError)
            : tr("Проверка завершена", "Check complete");
        }));
        button(rowActions, tr("Настроить", "Edit settings"), () => { edit(search); interval.focus(); });
        button(rowActions, tr("Удалить поиск", "Remove search"), () => { confirming = search.id; renderRows(); });
      }
      card.append(rowActions);
      return card;
    });
    list.replaceChildren(...cards);
  }

  async function reload() {
    if (!section.open || !isCurrent()) return;
    const current = ++request;
    try {
      const result = linkedIn ? await invoke("linkedin_searches") : await invoke("vacancy_searches", {provider});
      if (!isCurrent() || current !== request) return;
      rows = result;
      renderRows();
    } catch (cause) {
      if (isCurrent() && current === request) status.textContent = errorMessage(cause);
    }
  }

  async function mutate(action) {
    if (busy || !isCurrent()) return;
    busy = section.inert = true;
    status.textContent = "";
    try {
      await action();
      if (isCurrent()) await reload();
    } catch (cause) {
      if (isCurrent()) status.textContent = errorMessage(cause);
    } finally {
      busy = section.inert = false;
    }
  }

  form.onsubmit = event => {
    event.preventDefault();
    return mutate(async () => {
      const settings = {id: editing?.id ?? null, input: query.value,
        intervalMinutes: Number(interval.value), limit: Number(limit.value), enabled: enabled.checked};
      if (linkedIn) {
        await invoke("save_linkedin_search", settings);
      } else {
        await invoke("save_vacancy_search", {...settings, provider, contact: contact?.value ?? null,
          token: clearToken?.checked ? "" : (token?.value.trim() || null)});
      }
      if (!isCurrent()) return;
      edit();
      status.textContent = tr("Настройки поиска сохранены.", "Search settings saved.");
    });
  };
  edit();
  let opened = false;
  section.ontoggle = () => {
    if (section.open && !opened) {
      opened = true;
      edit();
    }
    return reload();
  };
  return reload;
}
