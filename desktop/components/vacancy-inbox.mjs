import {providerError} from "./ai-draft.mjs";
import {formatPayBasis, formatVacancyPay, formatWorkArrangement} from "./fit.mjs";
import {appliedBadge, vacancySkillKey} from "./vacancy-cards.mjs";
import {scheduledProviderNames} from "./vacancy-providers.mjs";

const maxDescription = 32_000;

function element(tag, copy, className) {
  const node = document.createElement(tag);
  if (copy != null) node.textContent = copy;
  if (className) node.className = className;
  return node;
}

function action(copy, run, className) {
  const control = element("button", copy, className);
  control.type = "button";
  control.onclick = run;
  return control;
}

export async function renderVacancyInbox({content, toolbar, lang, invoke, isCurrent, back, openVacancy,
  prepareApplication, onChanged, openScheduled}) {
  const tr = (ru, en) => lang === "en" ? en : ru;
  const labels = {
    new: tr("Новые", "New"),
    favorite: tr("Избранное", "Favorites"),
    hidden: tr("Скрытые", "Hidden"),
  };
  const heading = element("h1", tr("Новые вакансии", "New vacancies"));
  heading.tabIndex = -1;
  const tools = element("div", null, "actions");
  const refresh = action(tr("Обновить", "Refresh"), () => load());
  if (back) tools.append(action(tr("К вакансиям", "Back to vacancies"), back, "section-back"));
  tools.append(refresh);
  toolbar.replaceChildren(heading, tools);

  const page = element("section", null, "vacancy-inbox");
  const filters = element("div", null, "view-switch vacancy-inbox-filters");
  filters.setAttribute("role", "group");
  filters.setAttribute("aria-label", tr("Показывать вакансии", "Show vacancies"));
  const results = element("div", null, "vacancy-inbox-results");
  const status = element("p", null, "vacancy-muted");
  status.setAttribute("role", "status");
  const error = element("p", null, "workspace-error");
  error.setAttribute("role", "alert");
  page.append(filters, status, error, results);
  content.replaceChildren(page);

  let selected = "new", loaded = false, working = false;
  let rows = {vacancies: [], linkedin: []};
  const drafts = new Map();
  const modes = Object.keys(labels).map(mode => [mode, action(labels[mode], () => {
    if (working) return;
    selected = mode;
    status.textContent = "";
    error.textContent = "";
    render();
  })]);
  for (const [, button] of modes) filters.append(button);

  function setWorking(value) {
    working = refresh.disabled = results.inert = value;
    for (const [, button] of modes) button.disabled = value;
  }

  function render() {
    const all = [...rows.linkedin, ...rows.vacancies];
    for (const [mode, button] of modes) {
      button.textContent = `${labels[mode]} · ${all.filter(row => row.status === mode).length}`;
      button.setAttribute("aria-pressed", String(mode === selected));
    }
    const items = all.filter(row => row.status === selected);
    results.replaceChildren(...items.map(posting));
    if (loaded && !items.length) {
      const message = selected === "new"
        ? tr("Новых вакансий пока нет. Находки из поиска по расписанию появятся здесь.", "There are no new vacancies yet. Postings from scheduled searches will appear here.")
        : selected === "favorite"
          ? tr("Добавленные в избранное вакансии появятся здесь.", "Favorite vacancies will appear here.")
          : tr("Скрытых вакансий пока нет.", "There are no hidden vacancies.");
      const empty = element("div", null, "empty");
      empty.append(element("p", message));
      if (selected === "new" && openScheduled) {
        empty.append(action(tr("Поиск по расписанию", "Scheduled search"), openScheduled));
      }
      results.append(empty);
    }
  }

  async function readInbox() {
    error.textContent = "";
    status.textContent = tr("Загружаем вакансии…", "Loading vacancies…");
    try {
      const inbox = await invoke("vacancy_inbox_list");
      if (!isCurrent()) return;
      rows = inbox;
      loaded = true;
      status.textContent = "";
      render();
    } catch (cause) {
      if (!isCurrent()) return;
      status.textContent = "";
      error.textContent = providerError(cause, lang);
    }
  }

  async function load() {
    if (working || !isCurrent()) return;
    setWorking(true);
    try {
      await readInbox();
    } finally {
      setWorking(false);
    }
  }

  function facts(item, confirmedSkills) {
    const group = element("div", null, "vacancy-inbox-facts");
    const meta = element("dl", null, "vacancy-facts");
    const pay = formatVacancyPay(item, lang);
    const values = [
      [tr("Зарплата", "Pay"), pay ? `${pay} · ${formatPayBasis(item.salaryNet, lang, item.salaryBasisUnknown)}` : ""],
      [tr("Формат работы", "Work arrangement"), formatWorkArrangement(item.workFormat, lang)],
    ];
    for (const [label, value] of values) {
      const row = element("div");
      row.append(element("dt", label), element("dd", value || tr("Не указано", "Unspecified")));
      meta.append(row);
    }
    group.append(meta);
    if (item.skills?.length) {
      const confirmed = new Set(confirmedSkills.map(vacancySkillKey));
      const skills = element("ul", null, "vacancy-preview-skills");
      skills.setAttribute("aria-label", tr("Требуемые навыки", "Required skills"));
      for (const skill of item.skills) {
        const entry = element("li");
        const chip = element("span", skill, "vacancy-skill-chip");
        if (confirmed.has(vacancySkillKey(skill))) {
          chip.setAttribute("data-matched", "");
          chip.setAttribute("aria-label", tr(`${skill} · подтверждён опытом`, `${skill} · supported by experience`));
          chip.prepend(element("span", "✓"));
        }
        entry.append(chip);
        skills.append(entry);
      }
      group.append(skills);
    }
    return group;
  }

  function posting(row) {
    const saved = row.card;
    const item = saved ?? {...row, ...row.metadata};
    const key = saved ? saved.id : row.url;
    const linkedinUrl = saved ? row.linkedinUrl : row.url;
    const card = element("article", null, "card vacancy-inbox-card");
    const header = element("div", null, "vacancy-inbox-header");
    const identity = element("div");
    const title = element("h2", saved ? null : item.title);
    if (saved) title.append(action(item.title, () => openVacancy(saved.id), "vacancy-open"));
    const source = scheduledProviderNames[row.provider ?? "linkedin"];
    identity.append(title, element("p", [item.company, source].filter(Boolean).join(" · "), "vacancy-muted"));
    if (saved?.applied) identity.append(appliedBadge(lang));
    header.append(identity);
    if (linkedinUrl && !item.description?.trim()) {
      const badge = element("span", tr("Нужно описание", "Description needed"), "vacancy-inbox-missing");
      badge.id = `vacancy-inbox-needs-description-${saved ? `saved-${saved.id}` : linkedinUrl.split("/").filter(Boolean).at(-1)}`;
      card.setAttribute("aria-describedby", badge.id);
      header.append(badge);
    }
    card.append(header, facts(item, row.confirmedSkills ?? []));
    if (saved && item.description) card.append(element("p", item.description, "vacancy-inbox-excerpt"));

    const actions = element("div", null, "actions vacancy-inbox-actions");
    const cardError = element("p", null, "workspace-error");
    cardError.setAttribute("role", "alert");
    const change = async next => {
      if (working || !isCurrent()) return;
      setWorking(true);
      cardError.textContent = "";
      let changed = false;
      try {
        const target = saved ? {id: saved.id} : {url: row.url};
        await invoke("vacancy_inbox_set_status", {...target, status: next});
        if (!isCurrent()) return;
        row.status = next;
        render();
        await readInbox();
        if (!isCurrent()) return;
        changed = true;
        status.textContent = next === "favorite" ? tr("Добавлено в избранное.", "Added to favorites.")
          : next === "hidden" ? tr("Вакансия скрыта.", "Vacancy hidden.")
            : tr("Возвращено в новые.", "Moved back to New.");
      } catch (cause) {
        if (isCurrent()) cardError.textContent = providerError(cause, lang);
      } finally {
        setWorking(false);
      }
      if (changed) modes.find(([mode]) => mode === selected)?.[1].focus();
    };
    if (row.status !== "hidden") {
      const favorite = row.status === "favorite";
      actions.append(
        action(favorite ? tr("Убрать из избранного", "Remove favorite") : tr("В избранное", "Favorite"),
          () => change(favorite ? "new" : "favorite")),
        action(tr("Скрыть", "Hide"), () => change("hidden")),
      );
      if (saved && !saved.applied && prepareApplication) {
        actions.append(action(tr("Подготовить отклик", "Prepare application"),
          () => prepareApplication(saved.id), "primary"));
      }
    } else {
      actions.append(action(tr("Показать снова", "Show again"), () => change("new")));
    }
    if (linkedinUrl && row.status !== "hidden") {
      const sourceLink = element("a", tr("Открыть в LinkedIn", "Open in LinkedIn"));
      sourceLink.href = linkedinUrl;
      sourceLink.target = "_blank";
      sourceLink.rel = "noopener noreferrer";
      actions.append(sourceLink);
      const form = element("form", null, "workspace-form vacancy-inbox-paste");
      const label = element("label", tr("Описание вакансии", "Vacancy description"));
      const input = element("textarea");
      input.rows = 4;
      input.value = drafts.get(key) ?? item.description ?? "";
      input.oninput = () => { drafts.set(key, input.value); cardError.textContent = ""; };
      label.append(input);
      const save = element("button", tr("Сохранить вакансию", "Save vacancy"), "primary");
      save.type = "submit";
      form.append(label, save);
      form.onsubmit = async event => {
        event.preventDefault();
        if (working || !isCurrent()) return;
        const description = input.value.trim();
        if (!description || [...description].length > maxDescription) {
          cardError.textContent = tr("Введите описание до 32 000 символов.", "Enter a description of up to 32,000 characters.");
          input.focus();
          return;
        }
        setWorking(true);
        cardError.textContent = "";
        let persisted = false;
        try {
          await invoke("vacancy_inbox_paste_linkedin", {url: linkedinUrl, description});
          persisted = true;
          drafts.delete(key);
          if (saved) {
            row.card = {...saved, description: description.slice(0, 340)};
            row.linkedinUrl = undefined;
          } else rows.linkedin = rows.linkedin.filter(item => item.url !== linkedinUrl);
          await onChanged?.();
          if (!isCurrent()) return;
          render();
          await readInbox();
        } catch (cause) {
          if (!isCurrent()) return;
          if (persisted) {
            render();
            error.textContent = tr(
              "Не удалось обновить список после сохранения. Нажмите «Обновить».",
              "The list could not be refreshed after saving. Choose Refresh.",
            ) + " " + providerError(cause, lang);
          } else cardError.textContent = providerError(cause, lang);
        } finally {
          setWorking(false);
          if (persisted && isCurrent()) {
            status.textContent = tr("Вакансия сохранена.", "Vacancy saved.");
            heading.focus();
          }
        }
      };
      card.append(form);
    }
    card.append(actions, cardError);
    return card;
  }

  render();
  await load();
  return load;
}
