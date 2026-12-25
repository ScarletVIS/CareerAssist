import {localizeError, text} from "../i18n.mjs";
import {createPagination} from "./pagination.mjs";

function node(tag, value, className) {
  const element = document.createElement(tag);
  if (value != null) element.textContent = value;
  if (className) element.className = className;
  return element;
}

function button(text, action, className) {
  const element = node("button", text, className);
  element.type = "button";
  element.onclick = action;
  return element;
}

// A new view must see changes queued just before navigating away. Reads can
// run concurrently, but selection writes must reach SQLite in click order.
let pendingChange = Promise.resolve();

function experiencePrompt(entry, en) {
  const evidence = entry.cases[0] ?? entry.experience[0];
  const title = evidence?.title.trim();
  if (en) {
    const context = title ? ` I can add to my example “${title}”.` : "";
    return `I want to document my experience with “${entry.skill}”.${context} Here is what I did and what happened:\n`;
  }
  const context = title ? ` Могу дополнить пример «${title}».` : "";
  return `Хочу дополнить опыт по навыку «${entry.skill}».${context} Вот что я сделал и какой получил результат:\n`;
}

export async function renderExperienceGaps({content, toolbar, lang, invoke, isCurrent, back,
  backLabel, openCase, openExperienceChat, selection}) {
  const en = lang === "en";
  const tr = (ru, english) => en ? english : ru;
  const heading = node("h1", text(lang, "experienceGaps"));
  toolbar.replaceChildren(heading);
  if (back) toolbar.append(button(backLabel ?? tr("К вакансиям", "Back to vacancies"), back, "section-back"));

  let vacancies, choiceStart = 0, choiceRequest = 0, reportRequest = 0, reportDirty = true;
  let displayedQuery = "", committed;
  let layout = selection?.layout ?? "list";
  let filter = "all";
  let report;
  const edit = button("", () => toggleFilters(filters.hidden), "recommend-edit");
  edit.setAttribute("aria-controls", "recommend-vacancies");
  edit.hidden = true;
  toolbar.append(edit);
  const page = node("div", null, "experience-gaps");
  const filters = node("section", null, "card experience-gaps-filters");
  const selectionHeading = node("h2", tr("Вакансии для сравнения", "Vacancies to compare"));
  selectionHeading.id = "experience-gaps-selection";
  filters.setAttribute("aria-labelledby", selectionHeading.id);
  const searchLabel = node("label", tr("Поиск вакансий", "Find vacancies"));
  const search = node("input");
  search.type = "search";
  search.placeholder = tr("Должность или компания", "Title or company");
  search.oninput = () => loadChoices(0, null, true);
  searchLabel.append(search);
  const choiceList = node("ul", null, "experience-gaps-choices");
  const pagination = createPagination({
    lang, label: tr("Страницы вакансий для сравнения", "Vacancies to compare pages"),
    onPageChange: loadChoices,
  });
  const controls = node("div", null, "actions");
  const chooseVisible = button(tr("Выбрать найденные", "Select results"), () => {
    if (!chooseVisible.disabled && displayedQuery === (search.value ?? "").trim()) {
      return loadChoices(choiceStart, {action:"selectResults"});
    }
  });
  const clear = button(tr("Снять выбор", "Clear selection"), () => loadChoices(choiceStart, {action:"clear"}));
  const choiceError = node("div", null, "workspace-error");
  choiceError.setAttribute("role", "alert");
  choiceError.hidden = true;
  controls.append(chooseVisible, clear);
  const selectionCount = node("small", null, "experience-gaps-count");
  filters.id = "recommend-vacancies";
  const done = button(tr("Готово", "Done"), () => toggleFilters(false), "primary");
  done.disabled = true;
  const selectionBar = node("div", null, "recommend-selection-bar");
  selectionBar.append(selectionHeading, selectionCount, done);
  const findBar = node("div", null, "recommend-search");
  findBar.append(searchLabel, controls);
  filters.append(selectionBar, findBar, choiceError, choiceList, pagination.element);
  function toggleFilters(open) {
    filters.hidden = !open;
    edit.setAttribute("aria-expanded", String(open));
    if (open) search.focus();
    else edit.focus();
  }
  filters.hidden = true;

  const results = node("section", null, "experience-gaps-results");
  results.setAttribute("aria-label", tr("Требования и примеры", "Requirements and evidence"));
  const status = node("p", null, "experience-gaps-status");
  status.setAttribute("role", "status");
  const error = node("p", null, "workspace-error");
  error.setAttribute("role", "alert");
  const retry = button(tr("Повторить", "Try again"));
  retry.hidden = true;
  const overview = node("div", null, "card recommend-overview");
  const bar = node("div", null, "recommend-controls");
  const skills = node("div");
  const pages = createPagination({lang, label: tr("Страницы навыков", "Skill pages"), onPageChange: start => loadReport(filter, start)});
  const views = node("div", null, "view-switch");
  views.setAttribute("role", "group");
  views.setAttribute("aria-label", tr("Вид рекомендаций", "Recommendation view"));
  const modes = [["list", tr("Список", "List")], ["cards", tr("Карточки", "Cards")]].map(([key, name]) => {
    const control = button(name, () => {
      layout = key;
      if (selection) selection.layout = key;
      showLayout();
    }, "recommend-" + key);
    views.append(control);
    return {key, control};
  });
  const tabs = node("div", null, "recommend-filters");
  tabs.setAttribute("role", "group");
  tabs.setAttribute("aria-label", tr("Примеры по навыкам", "Skill evidence"));
  const groups = [
    {key:"all", name:tr("Все навыки", "All skills")},
    {key:"missing", name:tr("Без примеров", "No examples")},
    {key:"examples", name:tr("С примерами", "With examples")},
  ];
  for (const group of groups) {
    group.control = button("", () => loadReport(group.key, 0));
    tabs.append(group.control);
  }
  bar.append(tabs, views);
  results.append(status, error, retry, overview, bar, skills, pages.element);
  page.append(filters, results);
  content.replaceChildren(page);

  let checks = [];
  function renderChoices(response) {
    const {total, filtered, selectedCount, selectedFiltered, items, start} = response;
    if (!total) {
      edit.hidden = true;
      content.replaceChildren(node("p", tr("Добавьте вакансии с требованиями к навыкам.", "Add vacancies with skill requirements."), "empty"));
      return;
    }
    if (!vacancies) filters.hidden = selectedCount > 0;
    done.disabled = false;
    choiceList.hidden = false;
    edit.hidden = false;
    edit.setAttribute("aria-expanded", String(!filters.hidden));
    edit.textContent = tr(`Выбрать вакансии · ${selectedCount}`, `Select vacancies · ${selectedCount}`);
    clear.disabled = !selectedCount;
    chooseVisible.disabled = selectedFiltered === filtered;
    selectionCount.textContent = tr(`Выбрано ${selectedCount} из ${total}`, `Selected ${selectedCount} of ${total}`);
    pagination.update(filtered, start);
    choiceStart = start;
    // A checkbox change on this page should keep keyboard focus and scroll.
    if (items.length && vacancies?.items.length === items.length && items.every((item, index) => {
      const old = vacancies.items[index];
      return old.id === item.id && old.title === item.title && old.company === item.company;
    })) {
      items.forEach(({checked}, index) => { checks[index].checked = checked; });
      return;
    }
    checks = [];
    choiceList.scrollTop = 0;
    choiceList.replaceChildren(...items.map(item => {
      const row = node("li");
      const label = node("label");
      const check = node("input");
      check.type = "checkbox";
      check.checked = item.checked;
      checks.push(check);
      check.onchange = () => loadChoices(choiceStart, {action:"toggle", id:item.id, checked:check.checked});
      const identity = node("span");
      identity.append(node("strong", item.title));
      if (item.company) identity.append(node("small", item.company));
      label.append(check, identity);
      row.append(label);
      return row;
    }));
    if (!filtered) choiceList.append(node("li", tr("Вакансии не найдены.", "No vacancies found.")));
  }

  async function loadChoices(start, change = null, typing = false) {
    const version = ++choiceRequest;
    const query = (search.value ?? "").trim();
    const current = () => version === choiceRequest && isCurrent();
    choiceStart = start;
    choiceError.hidden = true;
    choiceError.replaceChildren();
    choiceList.setAttribute("aria-busy", "true");
    chooseVisible.disabled = clear.disabled = true;
    if (typing) {
      choiceList.hidden = pagination.element.hidden = true;
      await new Promise(resolve => setTimeout(resolve, 120));
      if (!current()) return;
    }
    if (change) {
      ++reportRequest;
      reportDirty = true;
      clearReport();
      status.textContent = tr("Обновляем выбор…", "Updating selection…");
    }
    const read = pendingChange.then(() => {
      if (change || current()) return invoke("recommendation_vacancies", {query, start, change});
    });
    if (change) pendingChange = read.then(() => {}, () => {});
    let reportStart = 0;
    try {
      const response = await read;
      // A later click can fail after this write succeeds. Keep the committed
      // page for rollback without replacing a newer checkbox state.
      if (change) committed = {query, response};
      if (!current()) return;
      displayedQuery = query;
      renderChoices(response);
      reportDirty ||= vacancies?.selectedCount !== response.selectedCount;
      vacancies = response;
      committed = undefined;
    } catch (cause) {
      if (!current()) return;
      if (committed) {
        displayedQuery = committed.query;
        renderChoices(committed.response);
        vacancies = committed.response;
        committed = undefined;
      } else if (change && vacancies && displayedQuery === query) renderChoices(vacancies);
      if (!change || displayedQuery !== query) {
        choiceList.hidden = pagination.element.hidden = true;
        chooseVisible.disabled = clear.disabled = true;
      }
      filters.hidden = false;
      edit.setAttribute("aria-expanded", "true");
      choiceError.hidden = false;
      choiceError.replaceChildren(node("p", localizeError(lang, cause)),
        button(tr("Повторить", "Try again"), () => loadChoices(start, change)));
      if (!vacancies) {
        status.textContent = "";
        return;
      }
      reportStart = report?.start ?? 0;
    } finally {
      if (current()) choiceList.setAttribute("aria-busy", "false");
    }
    if (vacancies.total && reportDirty) {
      reportDirty = false;
      await loadReport(filter, reportStart);
    }
  }

  function addExample(entry, label, style) {
    const action = button(label, () => openExperienceChat(experiencePrompt(entry, en)), style);
    action.setAttribute("aria-label", label + " · " + entry.skill);
    return action;
  }

  function showOverview() {
    const {skillCount, supportedCount, priority} = report;
    const ratio = Math.round(100 * supportedCount / skillCount);
    const ring = node("strong", ratio + "%", "recommend-ring");
    ring.style.setProperty("--coverage", ratio + "%");
    const coverage = node("div", null, "recommend-coverage");
    coverage.append(node("h2", tr("Навыки с примерами", "Skills with examples")),
      node("p", tr(`В ваших кейсах — ${supportedCount} из ${skillCount}`,
        `Your cases cover ${supportedCount} of ${skillCount} required skills.`)));
    const metric = node("div", null, "recommend-metric");
    metric.append(ring, coverage);
    overview.replaceChildren(metric);
    const tip = node("div", null, "recommend-tip");
    if (priority) {
      const title = priority.caseCount ? tr("Добавьте второй пример", "Add a second example")
        : tr("Добавьте пример", "Add an example");
      tip.append(node("h2", title + " · " + priority.skill),
        node("p", tr(`Вакансий с этим навыком — ${priority.vacancyCount} из ${report.vacancyCount}. Опишите задачу и результат.`,
          `Required in ${priority.vacancyCount} of ${report.vacancyCount} jobs. Describe the task and the outcome.`)));
    } else {
      tip.append(node("h2", tr("Все навыки подкреплены кейсами", "Every skill has supporting cases")),
        node("p", tr("Выберите самые убедительные примеры для резюме.", "Pick your strongest examples for your résumé.")));
    }
    overview.append(tip);
    if (priority && openExperienceChat) overview.append(addExample(priority, tr("Дополнить опыт с ИИ", "Add experience with AI"), "primary"));
    const counts = {all:skillCount, examples:supportedCount, missing:skillCount - supportedCount};
    for (const group of groups) {
      group.control.textContent = group.name + " · " + counts[group.key];
      group.control.disabled = !counts[group.key];
      group.control.setAttribute("aria-pressed", String(filter === group.key));
    }
    overview.hidden = bar.hidden = false;
    pages.update(counts[filter], report.start);
    showLayout();
    skills.replaceChildren(...report.skills.map(entry => skillCard(entry, report.vacancyCount)));
  }

  function showLayout() {
    for (const mode of modes) mode.control.setAttribute("aria-pressed", String(layout === mode.key));
    skills.className = "experience-gaps-skills recommendations-" + layout;
  }

  function evidenceList(entry, kind, heading) {
    const cases = kind === "cases";
    const details = node("details", null, cases ? "experience-gap-cases" : "experience-gap-linked");
    details.append(node("summary", heading, "detail-disclosure"));
    const owner = reportRequest;
    let version = 0;
    details.ontoggle = () => {
      if (!details.open || version) return;
      const list = node("ul");
      const links = createPagination({
        lang, label:heading + " · " + entry.skill, onPageChange:load,
      });
      const message = node("p");
      message.setAttribute("role", "status");
      const again = button(tr("Повторить", "Try again"));
      details.append(message, again, list, links.element);
      async function load(start) {
        const request = ++version;
        const current = () => owner === reportRequest && request === version && isCurrent();
        message.hidden = false;
        message.textContent = tr("Загрузка…", "Loading…");
        again.hidden = true;
        try {
          const response = await invoke("experience_gaps_evidence", {id:entry.id, kind, start});
          if (!current()) return;
          message.hidden = Boolean(response.total);
          message.textContent = response.total ? "" : tr("Нет записей.", "No records.");
          links.update(response.total, response.start);
          list.replaceChildren(...response.items.map(saved => {
            const row = node("li");
            if (cases && openCase) row.append(button(saved.title, () => openCase(saved.id)));
            else if (cases) row.textContent = saved.title;
            else {
              const type = saved.kind === "project" ? tr("Проект", "Project") : tr("Место работы", "Workplace");
              row.textContent = type + " · " + saved.title;
            }
            return row;
          }));
        } catch (cause) {
          if (!current()) return;
          message.textContent = localizeError(lang, cause);
          again.hidden = false;
          again.onclick = () => load(start);
        }
      }
      return load(0);
    };
    return details;
  }

  function skillCard(entry, total) {
    const item = node("article", null, "experience-gap");
    const title = node("div", null, "recommend-title");
    const count = entry.caseCount;
    title.append(node("h3", entry.skill));
    if (entry.declared) title.append(node("small", tr("Указан в профиле", "Listed in your profile")));
    const demand = node("div", null, "experience-gap-demand");
    const frequency = node("span", tr(`Вакансии · ${entry.vacancyCount} из ${total}`, `Vacancies · ${entry.vacancyCount} of ${total}`));
    const meter = node("div", null, "recommend-meter");
    meter.setAttribute("aria-hidden", "true");
    const fill = node("span");
    fill.style.width = (entry.vacancyCount / total * 100) + "%";
    meter.append(fill);
    demand.append(frequency, meter);
    const caseHeading = tr(`Кейсы · ${count}`, `Cases · ${count}`);
    const support = node("div", null, "recommend-support");
    item.append(title, demand, support);
    if (count) {
      support.append(evidenceList(entry, "cases", caseHeading));
    } else {
      support.append(node("span", tr("Нет примеров", "No examples"), "experience-gap-case-missing"));
    }

    if (entry.experienceCount) {
      support.append(evidenceList(entry, "experience", tr(`Проекты и места работы · ${entry.experienceCount}`,
        `Projects and workplaces · ${entry.experienceCount}`)));
    }
    if (count < 2 && openExperienceChat) {
      item.append(addExample(entry, count ? tr("Дополнить", "Add another") : tr("Добавить пример", "Add example"), "recommend-add"));
    } else if (count >= 2) {
      item.append(node("span", tr("Есть примеры", "Examples available"), "recommend-complete"));
    }
    return item;
  }

  function clearReport() {
    error.textContent = "";
    retry.hidden = true;
    overview.hidden = bar.hidden = pages.element.hidden = true;
    skills.replaceChildren();
    skills.setAttribute("aria-busy", "false");
    status.textContent = "";
  }

  async function loadReport(nextFilter, start) {
    const version = ++reportRequest;
    clearReport();
    if (!vacancies.selectedCount) {
      status.textContent = tr("Выберите вакансии, чтобы увидеть, где не хватает примеров.", "Select vacancies to see where you need examples.");
      return;
    }
    skills.setAttribute("aria-busy", "true");
    status.textContent = tr("Сравниваем вакансии с опытом…", "Comparing vacancies with your experience…");
    try {
      const response = await invoke("experience_gaps_report", {filter:nextFilter, start});
      if (version !== reportRequest || !isCurrent()) return;
      report = response;
      filter = report.filter;
      if (!report.vacancyCount) {
        status.textContent = tr("Выбранные вакансии больше недоступны.", "The selected vacancies are no longer available.");
        return;
      }
      status.textContent = !report.skills.length
        ? tr("В выбранных вакансиях требования к навыкам не указаны.", "The selected vacancies have no recorded skill requirements.")
        : report.vacanciesWithoutRequirements
          ? tr(`Без требований к навыкам · ${report.vacanciesWithoutRequirements} из ${report.vacancyCount}`,
            `Without skill requirements · ${report.vacanciesWithoutRequirements} of ${report.vacancyCount}`)
          : "";
      if (report.skills.length) showOverview();
    } catch (cause) {
      if (version !== reportRequest || !isCurrent()) return;
      status.textContent = "";
      error.textContent = localizeError(lang, cause);
      retry.hidden = false;
      retry.onclick = () => loadReport(nextFilter, start);
    } finally {
      if (version === reportRequest && isCurrent()) skills.setAttribute("aria-busy", "false");
    }
  }

  clearReport();
  status.textContent = tr("Загружаем вакансии…", "Loading vacancies…");
  await loadChoices(0);
}
