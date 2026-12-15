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

export function createVacancyCollection({lang, layout, filters, open, onLayoutChange, viewState = {start: 0},
  invoke, isCurrent = () => true, onError}) {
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
    return firstPage(true);
  };
  fields.append(field(tr("Поиск", "Search"), search));

  const controls = node("div", null, "vacancy-view-controls");
  const selects = [
    ["company", tr("Компания", "Company"), tr("Все компании", "All companies")],
    ["source", t("vacancySource"), tr("Все источники", "All sources")],
    ["format", tr("Формат работы", "Work format"), tr("Любой формат", "Any format")],
    ["workLocation", t("vacancyWorkLocation"), tr("Все варианты", "All locations")],
    ["skill", tr("Навык", "Skill"), tr("Любой навык", "Any skill")],
    ["scoreAbove", t("vacancyFit"), tr("Не важно", "Any score")],
    ["archive", tr("Показывать", "Show"), tr("Активные", "Active")],
  ].map(([key, label, defaultLabel]) => {
    const input = node("select");
    input.onchange = () => {
      filters[key] = input.value;
      return firstPage();
    };
    const wrapper = field(label, input);
    if (key === "archive") {
      wrapper.className = "vacancy-archive";
      controls.append(wrapper);
    } else fields.append(wrapper);
    return {key, label, defaultLabel, input};
  });
  const skillFilter = selects.find(({key}) => key === "skill").input;
  const archiveFilter = selects.find(({key}) => key === "archive").input;
  const archiveNote = node("p", tr(
    "Через 30 дней после добавления вакансии попадают в архив. Избранное и вакансии с откликами остаются активными.",
    "Vacancies move to the archive 30 days after you add them. Favorites and tracked applications stay active.",
  ), "vacancy-archive-note");
  archiveNote.hidden = true;
  const reset = button(tr("Сбросить фильтры", "Clear filters"), () => {
    filters.query = search.value = "";
    for (const {key, input} of selects) {
      filters[key] = "";
      setSelectValue(input, "");
    }
    search.focus();
    return firstPage();
  }, "vacancy-reset");
  fields.append(reset);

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
      if (snapshot && retry.hidden) render();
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
    onPageChange: start => load({start, scroll: true}),
  });
  const tools = node("div", null, "vacancy-browser-tools");
  tools.hidden = true;
  tools.append(fields, controls);
  const retry = button(tr("Повторить загрузку", "Retry loading"));
  retry.hidden = true;
  element.append(tools, archiveNote, retry, results, pagination.element);
  let snapshot;
  let revision = 0;
  let needsOptions = true;

  function firstPage(debounce = false) {
    viewState.start = 0;
    return load({start: 0, debounce});
  }

  function onSkill(name) {
    const value = vacancySkillKey(name);
    filters.skill = filters.skill === value ? "" : value;
    setSelectValue(skillFilter, filters.skill);
    focusSelect(skillFilter);
    return firstPage();
  }

  function reload(returnFocusId) {
    needsOptions = true;
    const focus = returnFocusId == null ? document.activeElement?.id : `vacancy-open-${returnFocusId}`;
    return load({start: viewState.start, focus});
  }

  async function load({start, focus, scroll, debounce}) {
    const serial = ++revision;
    const current = () => serial === revision && isCurrent();
    const id = focus?.match(/^vacancy-(?:open|skill)-(-?\d+)(?:-|$)/)?.[1];
    reset.disabled = !Object.values(filters).some(Boolean);
    results.setAttribute("aria-busy", "true");
    try {
      if (debounce) await new Promise(resolve => setTimeout(resolve, 180));
      if (!current()) return;
      const request = {start, focusId: id == null ? null : Number(id), includeOptions: needsOptions,
        filters: {...filters, query: vacancySkillKey(filters.query)}};
      const page = await invoke("vacancy_page", {request});
      if (!current()) return;
      if (page.options) {
        needsOptions = false;
        // A refresh can remove the last vacancy with the selected company or skill.
        if (updateOptions(page.options, page.total)) return firstPage();
      }
      snapshot = page;
      viewState.start = page.start;
      pagination.update(page.filtered, page.start);
      if (!retry.hidden) onError?.("");
      retry.hidden = true;
      render();
      if (id != null) document.getElementById(focus)?.focus();
      if (scroll) {
        results.focus({preventScroll: true});
        results.scrollIntoView?.({block: "start"});
      }
    } catch (error) {
      if (!current()) return;
      if (snapshot) pagination.update(snapshot.filtered, snapshot.start);
      onError?.(error);
      retry.hidden = false;
      retry.onclick = () => load({start, focus, scroll});
      results.replaceChildren();
    } finally {
      if (current()) results.setAttribute("aria-busy", "false");
    }
  }

  function formatCount(amount) {
    const word = lang === "en" ? (amount === 1 ? "vacancy" : "vacancies")
      : {one: "вакансия", few: "вакансии", many: "вакансий", other: "вакансии"}[plural.select(amount)];
    return `${amount} ${word}`;
  }

  function render() {
    const {items, filtered, total} = snapshot;
    const countText = filtered === total ? formatCount(total)
      : tr(`${filtered} из ${total} ${plural.select(total) === "one" ? "вакансии" : "вакансий"}`,
        `${filtered} of ${formatCount(total)}`);
    if (count.textContent !== countText) count.textContent = countText;
    legend.hidden = !items.some(item => item.matchedSkills?.length);
    for (const mode of modes) mode.control.setAttribute("aria-pressed", String(mode.name === layout));
    tools.hidden = !total;
    archiveNote.hidden = !total || filters.archive !== "archived";

    if (!filtered) {
      const empty = node("section", null, "empty");
      if (total && !Object.values(filters).some(Boolean)) {
        empty.append(node("h2", tr("Все вакансии в архиве", "All vacancies are archived")),
          button(tr("Открыть архив", "View archive"), () => {
            setSelectValue(archiveFilter, "archived");
            return archiveFilter.onchange();
          }));
      } else {
        empty.append(node("h2", total ? tr("Вакансии не найдены", "No matching vacancies") : t("firstJob")),
          node("p", total ? tr("Измените запрос или сбросьте фильтры.", "Change your search or clear the filters.") : t("firstJobHelp")));
      }
      results.replaceChildren(empty);
      return;
    }
    const mode = modes.find(mode => mode.name === layout);
    results.replaceChildren(mode.build(items, {lang, open, onSkill, selectedSkill: filters.skill}));
  }

  function updateOptions(data, total) {
    const companies = new Map();
    for (const name of data.companies) {
      const key = vacancySkillKey(name);
      if (key && !companies.has(key)) companies.set(key, name.trim().replace(/\s+/gu, " "));
    }
    const sources = new Map(data.sources.map(item => {
      const {key, label} = vacancySource(item, lang);
      return [key, label];
    }));
    const formats = new Map(data.formats.filter(Boolean).map(key => [key, formatWorkArrangement(key, lang)]));
    const skills = new Map(data.skills.map(name => [vacancySkillKey(name), name]));
    const workLocations = new Map(workLocationStatuses.map(key => [key, formatWorkLocation(key, lang)]));
    const scoreAbove = new Map([50, 75].map(value => [String(value), tr(`Больше ${value}`, `Above ${value}`)]));
    const archive = new Map([["archived", tr("В архиве", "Archived")], ["all", tr("Все вакансии", "All vacancies")]]);
    const choices = {company: companies, source: sources, format: formats, workLocation: workLocations, skill: skills, scoreAbove, archive};
    let changed = false;
    for (const {key, label, defaultLabel, input} of selects) {
      const list = choices[key];
      if (total && filters[key] && !list.has(filters[key])) {
        filters[key] = "";
        changed = true;
      }
      const options = [...list];
      if (!["workLocation", "scoreAbove", "archive"].includes(key)) options.sort(([, left], [, right]) => collator.compare(left, right));
      setSelectOptions(input, [["", defaultLabel], ...options], {label, lang, value: filters[key] ?? ""});
    }
    return changed;
  }

  return {element, reload};
}
