import {localizeError} from "../i18n.mjs";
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
  const heading = node("h1", tr("Пробелы в опыте", "Experience gaps"));
  toolbar.replaceChildren(heading);
  if (back) toolbar.append(button(backLabel ?? tr("К вакансиям", "Back to vacancies"), back, "section-back"));

  const favorites = new Set(favoriteIds ?? []);
  const vacancies = [...library.vacancies].sort((a, b) => Number(favorites.has(b.id)) - Number(favorites.has(a.id)));
  if (!vacancies.length) {
    content.replaceChildren(node("p", tr("Добавьте вакансии с требованиями к навыкам.", "Add vacancies with skill requirements."), "empty"));
    return;
  }

  const available = new Set(vacancies.map(item => item.id));
  const chosen = new Set([...(selection?.ids ?? favorites)].filter(id => available.has(id)));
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
  filters.append(selectionHeading, searchLabel, choiceList, pagination.element, controls, selectionCount);

  const results = node("section", null, "experience-gaps-results");
  const resultHeading = node("h2", tr("Требования и примеры", "Requirements and evidence"));
  resultHeading.id = "experience-gaps-results";
  results.setAttribute("aria-labelledby", resultHeading.id);
  const status = node("p", null, "experience-gaps-status");
  status.setAttribute("role", "status");
  const error = node("p", null, "workspace-error");
  error.setAttribute("role", "alert");
  const retry = button(tr("Повторить", "Try again"), loadReport);
  retry.hidden = true;
  const skills = node("div", null, "experience-gaps-skills");
  results.append(resultHeading, status, error, retry, skills);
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

  function skillCard(entry, total) {
    const item = node("article", null, "card experience-gap");
    const title = node("h3", entry.skill);
    const count = entry.cases.length;
    const demand = node("p", tr(
      `Требование в выбранных вакансиях · ${entry.vacancyCount} из ${total}`,
      `Required by selected vacancies · ${entry.vacancyCount} of ${total}`
    ), "experience-gap-demand");
    const caseHeading = tr(`Кейсы с навыком · ${count}`, `Cases with this skill · ${count}`);
    const declaration = entry.declared ? node("p", tr("Указан в профиле", "Listed in your profile"),
      "experience-gap-profile") : null;
    item.append(title, demand);
    if (declaration) item.append(declaration);

    if (count) {
      const evidence = node("details", null, "experience-gap-cases");
      evidence.open = count === 1;
      evidence.append(node("summary", caseHeading, "detail-disclosure"));
      const caseLinks = node("ul");
      for (const example of entry.cases) {
        const row = node("li");
        if (openCase) row.append(button(example.title, () => openCase(example.id)));
        else row.textContent = example.title;
        caseLinks.append(row);
      }
      evidence.append(caseLinks);
      item.append(evidence);
    } else {
      item.append(node("p", tr("Кейсов с этим навыком пока нет.", "No cases are tagged with this skill."), "experience-gap-case-missing"));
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
      item.append(linked);
    }
    if (count < 2 && openExperienceChat) {
      const add = button(tr("Дополнить опыт с ИИ", "Add experience with AI"),
        () => openExperienceChat(experiencePrompt(entry, en)));
      add.setAttribute("aria-label", tr(`Дополнить опыт с ИИ · ${entry.skill}`, `Add experience with AI · ${entry.skill}`));
      item.append(add);
    }
    return item;
  }

  async function loadReport() {
    const version = ++request;
    const ids = [...chosen];
    error.textContent = "";
    retry.hidden = true;
    skills.replaceChildren();
    skills.setAttribute("aria-busy", String(Boolean(ids.length)));
    if (!ids.length) {
      status.textContent = tr("Выберите вакансии, чтобы увидеть, где не хватает примеров.", "Select vacancies to see where you need examples.");
      return;
    }
    status.textContent = tr("Сравниваем вакансии с опытом…", "Comparing vacancies with your experience…");
    try {
      const report = await invoke("experience_gaps_report", {ids});
      if (version !== request || !isCurrent()) return;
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
      skills.replaceChildren(...report.skills.map(entry => skillCard(entry, report.vacancyCount)));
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
