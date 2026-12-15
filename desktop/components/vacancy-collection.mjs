import {text} from "../i18n.mjs";
import {formatWorkArrangement, formatWorkLocation, workLocationStatuses} from "./fit.mjs";
import {createPagination} from "./pagination.mjs";
import {focusSelect, setSelectOptions, setSelectValue} from "./paged-select.mjs";
import {vacancyCards, vacancyList, vacancySkillKey, vacancySource} from "./vacancy-cards.mjs";

function node(tag, copy, className) {
  const element = document.createElement(tag);
  if (copy != null) element.textContent = copy;
  if (className) element.className = className;
  return element;
}

function field(label, input) {
  const wrapper = node("label", label);
  wrapper.append(input);
  return wrapper;
}

function button(label, action, className) {
  const control = node("button", label, className);
  control.type = "button";
  control.onclick = action;
  return control;
}

export function createVacancyAddMenu({lang, add, paste, importFile, openCatalog}) {
  const t = key => text(lang, key);
  const element = node("div", null, "vacancy-add-menu");
  const options = node("div", null, "vacancy-add-options");
  options.id = "vacancy-add-options";
  options.hidden = true;
  options.setAttribute("role", "group");
  options.setAttribute("aria-label", t("addJob"));
  const trigger = button(t("addJob"), toggle, "vacancy-add-trigger primary");
  trigger.setAttribute("aria-controls", options.id);
  trigger.setAttribute("aria-expanded", "false");
  let listeners;

  function close() {
    listeners?.abort();
    listeners = undefined;
    options.hidden = true;
    trigger.setAttribute("aria-expanded", "false");
  }

  function toggle() {
    if (!options.hidden) return close();
    options.hidden = false;
    trigger.setAttribute("aria-expanded", "true");
    trigger.focus();
    listeners = new AbortController();
    const closeOutside = event => { if (!element.contains(event.target)) close(); };
    const {signal} = listeners;
    document.addEventListener("pointerdown", closeOutside, {signal});
    document.addEventListener("focusin", closeOutside, {signal});
    document.addEventListener("keydown", event => {
      if (event.key !== "Escape") return;
      event.preventDefault();
      close();
      trigger.focus();
    }, {signal});
  }

  for (const [label, action] of [[t("newJob"), add], [t("intake"), paste], [t("importJob"), importFile], [t("catalog"), openCatalog]]) {
    options.append(button(label, () => {
      close();
      trigger.focus();
      return action();
    }));
  }
  element.append(trigger, options);
  return {element, close};
}

function indexedVacancy(item, lang) {
  const source = vacancySource(item, lang);
  return {
    item, source,
    company: vacancySkillKey(item.company ?? ""),
    format: formatWorkArrangement(item.workFormat, lang) ? item.workFormat : "",
    skills: new Set(item.skills.map(vacancySkillKey)),
    searchable: vacancySkillKey([item.title, item.company, item.location, ...item.skills].join(" ")),
  };
}

export function createVacancyCollection({lang, layout, filters, open, onLayoutChange, viewState = {start: 0}}) {
  const t = key => text(lang, key);
  const tr = (ru, en) => lang === "en" ? en : ru;
  const collator = new Intl.Collator(lang);
  const plural = new Intl.PluralRules(lang);
  const element = node("div", null, "vacancy-browser");
  const fields = node("div", null, "vacancy-filters");
  fields.setAttribute("role", "group");
  fields.setAttribute("aria-label", tr("Фильтры вакансий", "Vacancy filters"));
  const search = node("input");
  search.type = "search";
  search.placeholder = tr("Должность, компания, навык", "Title, company, or skill");
  search.value = filters.query;
  search.oninput = () => {
    filters.query = search.value;
    renderFirstPage();
  };
  fields.append(field(tr("Поиск", "Search"), search));

  const selects = [
    ["company", tr("Компания", "Company"), tr("Все компании", "All companies")],
    ["source", t("vacancySource"), tr("Все источники", "All sources")],
    ["format", tr("Формат работы", "Work format"), tr("Любой формат", "Any format")],
    ["workLocation", t("vacancyWorkLocation"), tr("Все варианты", "All locations")],
    ["skill", tr("Навык", "Skill"), tr("Любой навык", "Any skill")],
    ["scoreAbove", t("vacancyFit"), tr("Не важно", "Any score")],
  ].map(([key, label, defaultLabel]) => {
    const input = node("select");
    input.onchange = () => {
      filters[key] = input.value;
      renderFirstPage();
    };
    fields.append(field(label, input));
    return {key, label, defaultLabel, input};
  });
  const skillFilter = selects.find(({key}) => key === "skill").input;
  const reset = button(tr("Сбросить фильтры", "Clear filters"), () => {
    filters.query = search.value = "";
    for (const {key, input} of selects) {
      filters[key] = "";
      setSelectValue(input, "");
    }
    search.focus();
    renderFirstPage();
  }, "vacancy-reset");
  fields.append(reset);

  const controls = node("div", null, "vacancy-view-controls");
  const count = node("p", null, "vacancy-result-count");
  count.setAttribute("role", "status");
  const legend = node("span", null, "vacancy-match-legend");
  const check = node("span", "✓");
  check.setAttribute("aria-hidden", "true");
  legend.append(check, node("span", tr("Есть в профиле или опыте", "In profile or experience")));
  const switcher = node("div", null, "view-switch vacancy-view-switch");
  switcher.setAttribute("role", "group");
  switcher.setAttribute("aria-label", tr("Вид вакансий", "Vacancy view"));
  const modes = [
    ["list", tr("Список", "List"), vacancyList],
    ["cards", tr("Карточки", "Cards"), vacancyCards],
  ].map(([name, label, build]) => {
    const control = button(label, () => {
      if (layout === name) return;
      layout = name;
      onLayoutChange(name);
      render();
    });
    switcher.append(control);
    return {name, build, control};
  });
  controls.append(count, legend, switcher);
  const results = node("div");
  results.tabIndex = -1;
  results.setAttribute("role", "region");
  results.setAttribute("aria-label", tr("Результаты поиска вакансий", "Vacancy results"));
  const viewport = globalThis.window;
  if (viewport?.navigator.userAgent.includes("Linux")) {
    let direction = 0;
    results.addEventListener("wheel", event => {
      if (event.defaultPrevented || event.ctrlKey || event.shiftKey || Math.abs(event.deltaX) >= Math.abs(event.deltaY)) return;
      const nextDirection = Math.sign(event.deltaY);
      if (direction && nextDirection !== direction) {
        // Stop WebKitGTK's in-flight animation before it handles the reverse wheel input.
        viewport.scrollTo({top: viewport.scrollY, behavior: "instant"});
      }
      direction = nextDirection;
    }, {passive: true});
  }
  const pagination = createPagination({
    lang, label: tr("Страницы вакансий", "Vacancy pages"),
    onPageChange() {
      render();
      results.focus({preventScroll: true});
      results.scrollIntoView?.({block: "start"});
    },
  });
  const tools = node("div", null, "vacancy-browser-tools");
  tools.hidden = true;
  tools.append(fields, controls);
  element.append(tools, results, pagination.element);
  let vacancies = [];
  let initialStart = viewState.start;

  function resetPagination() {
    initialStart = undefined;
    pagination.reset();
  }

  function renderFirstPage() {
    resetPagination();
    render();
  }

  function onSkill(name) {
    const value = vacancySkillKey(name);
    filters.skill = filters.skill === value ? "" : value;
    setSelectValue(skillFilter, filters.skill);
    renderFirstPage();
    focusSelect(skillFilter);
  }

  function formatCount(amount) {
    const word = lang === "en" ? (amount === 1 ? "vacancy" : "vacancies")
      : {one: "вакансия", few: "вакансии", many: "вакансий", other: "вакансии"}[plural.select(amount)];
    return `${amount} ${word}`;
  }

  function render(focusId) {
    const query = vacancySkillKey(filters.query).split(" ").filter(Boolean);
    const scoreAbove = Number(filters.scoreAbove);
    const filtered = vacancies.filter(row =>
      (!filters.company || row.company === filters.company) &&
      (!filters.source || row.source.key === filters.source) &&
      (!filters.format || row.format === filters.format) &&
      (!filters.workLocation || row.item.workLocation === filters.workLocation) &&
      (!filters.skill || row.skills.has(filters.skill)) &&
      (!filters.scoreAbove || (row.item.score != null && row.item.score > scoreAbove)) &&
      query.every(term => row.searchable.includes(term)));
    const focusedVacancy = focusId?.match(/^vacancy-(?:open|skill)-(-?\d+)(?:-|$)/)?.[1];
    const focusIndex = focusedVacancy == null ? -1 : filtered.findIndex(({item}) => String(item.id) === focusedVacancy);
    const {start, end} = pagination.update(filtered.length, focusIndex < 0 ? initialStart : focusIndex);
    viewState.start = start;
    initialStart = undefined;
    const total = vacancies.length;
    const countText = filtered.length === total ? formatCount(total)
      : tr(`${filtered.length} из ${total} ${plural.select(total) === "one" ? "вакансии" : "вакансий"}`,
        `${filtered.length} of ${formatCount(total)}`);
    if (count.textContent !== countText) count.textContent = countText;
    legend.hidden = !filtered.some(({item}) => item.matchedSkills?.length);
    reset.disabled = !Object.values(filters).some(Boolean);
    for (const mode of modes) mode.control.setAttribute("aria-pressed", String(mode.name === layout));
    tools.hidden = !vacancies.length;

    if (!filtered.length) {
      const empty = node("section", null, "empty");
      empty.append(node("h2", vacancies.length ? tr("Вакансии не найдены", "No matching vacancies") : t("firstJob")),
        node("p", vacancies.length ? tr("Измените запрос или сбросьте фильтры.", "Change your search or clear the filters.") : t("firstJobHelp")));
      results.replaceChildren(empty);
      return;
    }
    const mode = modes.find(mode => mode.name === layout);
    const page = filtered.slice(start, end).map(row => row.item);
    results.replaceChildren(mode.build(page, {lang, open, onSkill, selectedSkill: filters.skill}));
    if (focusId) document.getElementById(focusId)?.focus();
  }

  function update(items, returnFocusId) {
    const focusId = returnFocusId == null ? document.activeElement?.id : `vacancy-open-${returnFocusId}`;
    vacancies = items.map(item => indexedVacancy(item, lang));
    const sources = new Map();
    const companies = new Map();
    const formats = new Map();
    const skills = new Map();
    for (const {item, source, format, company} of vacancies) {
      if (company && !companies.has(company)) companies.set(company, item.company.trim().replace(/\s+/gu, " "));
      sources.set(source.key, source.label);
      if (format) formats.set(format, formatWorkArrangement(format, lang));
      for (const name of item.skills) skills.set(vacancySkillKey(name), name);
    }
    const workLocations = new Map(workLocationStatuses.map(key => [key, formatWorkLocation(key, lang)]));
    const scoreAbove = new Map([50, 75].map(value => [String(value), tr(`Больше ${value}`, `Above ${value}`)]));
    const choices = {company: companies, source: sources, format: formats, workLocation: workLocations, skill: skills, scoreAbove};
    for (const {key, label, defaultLabel, input} of selects) {
      const list = choices[key];
      if (vacancies.length && filters[key] && !list.has(filters[key])) {
        filters[key] = "";
        resetPagination();
      }
      const options = [...list];
      if (key !== "workLocation" && key !== "scoreAbove") options.sort(([, left], [, right]) => collator.compare(left, right));
      setSelectOptions(input, [["", defaultLabel], ...options], {label, lang, value: filters[key] ?? ""});
    }
    render(/^vacancy-(open|skill)-/.test(focusId) ? focusId : null);
  }

  return {element, update};
}
