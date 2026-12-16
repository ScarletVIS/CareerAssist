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

function searchKey(value) {
  return value.normalize("NFKC").toLowerCase().replace(/ё/g, "е");
}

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

export async function renderExperienceGaps({content, toolbar, lang, invoke, isCurrent, library, back,
  backLabel, openCase, openExperienceChat, favoriteIds, selection}) {
  const en = lang === "en";
  const tr = (ru, english) => en ? english : ru;
  const heading = node("h1", text(lang, "experienceGaps"));
  toolbar.replaceChildren(heading);
  if (back) toolbar.append(button(backLabel ?? tr("К вакансиям", "Back to vacancies"), back, "section-back"));

  const favorites = new Set(favoriteIds ?? []);
  const vacancies = [...library.vacancies].sort((a, b) => Number(favorites.has(b.id)) - Number(favorites.has(a.id)));
  if (!vacancies.length) {
    content.replaceChildren(node("p", tr("Добавьте вакансии с требованиями к навыкам.", "Add vacancies with skill requirements."), "empty"));
    return;
  }

  const available = new Set(vacancies.map(item => item.id));
  const preferred = [...favorites].filter(id => available.has(id));
  const chosen = new Set(selection?.ids == null ? (preferred.length ? preferred : available)
    : selection.ids.filter(id => available.has(id)));
  let layout = selection?.layout ?? "list";
  let filter = "all";
  let report;
  const edit = button("", () => toggleFilters(filters.hidden), "recommend-edit");
  edit.setAttribute("aria-controls", "recommend-vacancies");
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
  search.oninput = filterChoices;
  searchLabel.append(search);
  const choiceList = node("ul", null, "experience-gaps-choices");
  const pagination = createPagination({
    lang, label: tr("Страницы вакансий для сравнения", "Vacancies to compare pages"),
    onPageChange: renderChoices,
  });
  const controls = node("div", null, "actions");
  const chooseVisible = button(tr("Выбрать найденные", "Select results"), updateVisible);
  const clear = button(tr("Снять выбор", "Clear selection"), () => {
    chosen.clear();
    return updateSelection();
  });
  controls.append(chooseVisible, clear);
  const selectionCount = node("small", null, "experience-gaps-count");
  filters.id = "recommend-vacancies";
  const done = button(tr("Готово", "Done"), () => toggleFilters(false), "primary");
  const selectionBar = node("div", null, "recommend-selection-bar");
  selectionBar.append(selectionHeading, selectionCount, done);
  const findBar = node("div", null, "recommend-search");
  findBar.append(searchLabel, controls);
  filters.append(selectionBar, findBar, choiceList, pagination.element);
  function toggleFilters(open) {
    filters.hidden = !open;
    edit.setAttribute("aria-expanded", String(open));
    if (open) search.focus();
    else edit.focus();
  }
  filters.hidden = chosen.size > 0;
  edit.setAttribute("aria-expanded", String(!filters.hidden));

  const results = node("section", null, "experience-gaps-results");
  results.setAttribute("aria-label", tr("Требования и примеры", "Requirements and evidence"));
  const status = node("p", null, "experience-gaps-status");
  status.setAttribute("role", "status");
  const error = node("p", null, "workspace-error");
  error.setAttribute("role", "alert");
  const retry = button(tr("Повторить", "Try again"), loadReport);
  retry.hidden = true;
  const overview = node("div", null, "card recommend-overview");
  const bar = node("div", null, "recommend-controls");
  const skills = node("div");
  const pages = createPagination({lang, label: tr("Страницы навыков", "Skill pages"), onPageChange: showSkills});
  const views = node("div", null, "view-switch");
  views.setAttribute("role", "group");
  views.setAttribute("aria-label", tr("Вид рекомендаций", "Recommendation view"));
  const modes = [["list", tr("Список", "List")], ["cards", tr("Карточки", "Cards")]].map(([key, name]) => {
    const control = button(name, () => {
      layout = key;
      if (selection) selection.layout = key;
      showSkills();
    }, "recommend-" + key);
    views.append(control);
    return {key, control};
  });
  const tabs = node("div", null, "recommend-filters");
  tabs.setAttribute("role", "group");
  tabs.setAttribute("aria-label", tr("Примеры по навыкам", "Skill evidence"));
  const groups = [
    {key:"all", name:tr("Все навыки", "All skills"), matches:() => true},
    {key:"missing", name:tr("Без примеров", "No examples"), matches:entry => !entry.cases.length},
    {key:"examples", name:tr("С примерами", "With examples"), matches:entry => entry.cases.length > 0},
  ];
  for (const group of groups) {
    group.control = button("", () => {
      filter = group.key;
      pages.reset();
      showSkills();
    });
    tabs.append(group.control);
  }
  bar.append(tabs, views);
  results.append(status, error, retry, overview, bar, skills, pages.element);
  page.append(filters, results);
  content.replaceChildren(page);

  let request = 0;
  let visible = vacancies;
  let searchKeys;
  let controlsById = new Map();

  function filterChoices() {
    const query = searchKey(search.value ?? "").trim();
    if (query) {
      searchKeys ??= vacancies.map(item => searchKey([item.title, item.company].filter(Boolean).join(" ")));
      visible = vacancies.filter((_, i) => searchKeys[i].includes(query));
    } else visible = vacancies;
    pagination.reset();
    renderChoices();
  }

  function renderChoices() {
    const {start, end} = pagination.update(visible.length);
    controlsById = new Map();
    choiceList.scrollTop = 0;
    choiceList.replaceChildren(...visible.slice(start, end).map(item => {
      const row = node("li");
      const label = node("label");
      const check = node("input");
      check.type = "checkbox";
      check.checked = chosen.has(item.id);
      controlsById.set(item.id, check);
      check.onchange = () => {
        if (check.checked) chosen.add(item.id);
        else chosen.delete(item.id);
        return updateSelection();
      };
      const identity = node("span");
      identity.append(node("strong", item.title));
      if (item.company) identity.append(node("small", item.company));
      label.append(check, identity);
      row.append(label);
      return row;
    }));
    if (!visible.length) choiceList.append(node("li", tr("Вакансии не найдены.", "No vacancies found.")));
    syncSelection();
  }

  function syncSelection() {
    for (const [id, control] of controlsById) control.checked = chosen.has(id);
    edit.textContent = tr(`Выбрать вакансии · ${chosen.size}`, `Select vacancies · ${chosen.size}`);
    clear.disabled = chosen.size === 0;
    chooseVisible.disabled = visible.every(item => chosen.has(item.id));
    selectionCount.textContent = tr(`Выбрано ${chosen.size} из ${vacancies.length}`, `Selected ${chosen.size} of ${vacancies.length}`);
  }

  function updateVisible() {
    for (const item of visible) chosen.add(item.id);
    return updateSelection();
  }

  function updateSelection() {
    if (selection) selection.ids = [...chosen];
    syncSelection();
    return loadReport();
  }

  function addExample(entry, label, style) {
    const action = button(label, () => openExperienceChat(experiencePrompt(entry, en)), style);
    action.setAttribute("aria-label", label + " · " + entry.skill);
    return action;
  }

  function showOverview() {
    const {skills: entries} = report;
    const supported = entries.filter(entry => entry.cases.length).length;
    const ratio = Math.round(100 * supported / entries.length);
    const ring = node("strong", ratio + "%", "recommend-ring");
    ring.style.setProperty("--coverage", ratio + "%");
    const coverage = node("div", null, "recommend-coverage");
    coverage.append(node("h2", tr("Навыки с примерами", "Skills with examples")),
      node("p", tr(`В ваших кейсах — ${supported} из ${entries.length}`,
        `Your cases cover ${supported} of ${entries.length} required skills.`)));
    const metric = node("div", null, "recommend-metric");
    metric.append(ring, coverage);
    overview.replaceChildren(metric);
    const priority = entries.find(entry => !entry.cases.length) ?? entries.find(entry => entry.cases.length === 1);
    const tip = node("div", null, "recommend-tip");
    if (priority) {
      const title = priority.cases.length ? tr("Добавьте второй пример", "Add a second example")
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
    for (const group of groups) {
      group.entries = entries.filter(group.matches);
      group.control.textContent = group.name + " · " + group.entries.length;
      group.control.disabled = !group.entries.length;
    }
    if (!groups.find(group => group.key === filter).entries.length) filter = "all";
    overview.hidden = bar.hidden = false;
    pages.reset();
    showSkills();
  }

  function showSkills() {
    const entries = groups.find(group => group.key === filter).entries;
    const {start, end} = pages.update(entries.length);
    for (const group of groups) group.control.setAttribute("aria-pressed", String(filter === group.key));
    for (const mode of modes) mode.control.setAttribute("aria-pressed", String(layout === mode.key));
    skills.className = "experience-gaps-skills recommendations-" + layout;
    skills.replaceChildren(...entries.slice(start, end).map(entry => skillCard(entry, report.vacancyCount)));
  }

  function skillCard(entry, total) {
    const item = node("article", null, "experience-gap");
    const title = node("div", null, "recommend-title");
    const count = entry.cases.length;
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
      const evidence = node("details", null, "experience-gap-cases");

      evidence.append(node("summary", caseHeading, "detail-disclosure"));
      const caseLinks = node("ul");
      for (const example of entry.cases) {
        const row = node("li");
        if (openCase) row.append(button(example.title, () => openCase(example.id)));
        else row.textContent = example.title;
        caseLinks.append(row);
      }
      evidence.append(caseLinks);
      support.append(evidence);
    } else {
      support.append(node("span", tr("Нет примеров", "No examples"), "experience-gap-case-missing"));
    }

    if (entry.experience.length) {
      const linked = node("details", null, "experience-gap-linked");
      linked.append(node("summary", tr(`Проекты и места работы · ${entry.experience.length}`,
        `Projects and workplaces · ${entry.experience.length}`), "detail-disclosure"));
      const list = node("ul");
      for (const saved of entry.experience) {
        const kind = saved.kind === "project" ? tr("Проект", "Project") : tr("Место работы", "Workplace");
        list.append(node("li", `${kind} · ${saved.title}`));
      }
      linked.append(list);
      support.append(linked);
    }
    if (count < 2 && openExperienceChat) {
      item.append(addExample(entry, count ? tr("Дополнить", "Add another") : tr("Добавить пример", "Add example"), "recommend-add"));
    } else if (count >= 2) {
      item.append(node("span", tr("Есть примеры", "Examples available"), "recommend-complete"));
    }
    return item;
  }

  async function loadReport() {
    const version = ++request;
    const ids = [...chosen];
    error.textContent = "";
    retry.hidden = true;
    overview.hidden = bar.hidden = pages.element.hidden = true;
    skills.replaceChildren();
    skills.setAttribute("aria-busy", String(Boolean(ids.length)));
    if (!ids.length) {
      status.textContent = tr("Выберите вакансии, чтобы увидеть, где не хватает примеров.", "Select vacancies to see where you need examples.");
      return;
    }
    status.textContent = tr("Сравниваем вакансии с опытом…", "Comparing vacancies with your experience…");
    try {
      const response = await invoke("experience_gaps_report", {ids});
      if (version !== request || !isCurrent()) return;
      report = response;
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
      if (version !== request || !isCurrent()) return;
      status.textContent = "";
      error.textContent = localizeError(lang, cause);
      retry.hidden = false;
    } finally {
      if (version === request && isCurrent()) skills.setAttribute("aria-busy", "false");
    }
  }

  renderChoices();
  await loadReport();
}
