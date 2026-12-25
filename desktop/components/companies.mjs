import {createPagination} from "./pagination.mjs";

function node(tag, value, className) {
  const element = document.createElement(tag);
  if (value != null) element.textContent = value;
  if (className) element.className = className;
  return element;
}

function button(label, run, className) {
  const control = node("button", label, className);
  control.type = "button";
  control.onclick = run;
  return control;
}

const clean = name => name.trim().replace(/\s+/gu, " ");
const key = name => clean(name.normalize("NFKC")).toLowerCase();

function companies(jobs, lang) {
  const groups = new Map();
  for (const job of jobs) {
    const id = key(job.company);
    if (!id) continue;
    const group = groups.get(id);
    if (group) group.count++;
    else groups.set(id, {id, name: clean(job.company), count: 1});
  }
  const collator = new Intl.Collator(lang, {numeric: true});
  return [...groups.values()].sort((a, b) => collator.compare(a.name, b.name));
}

export async function renderCompanies({content, toolbar, lang, invoke, isCurrent, company, openCompany,
  openVacancy, back, state = {}}) {
  const tr = (ru, en) => lang === "en" ? en : ru;
  const selected = key(company ?? "");
  const title = selected ? clean(company) : tr("Компании", "Companies");
  const heading = node("h1", title);
  heading.tabIndex = -1;
  toolbar.replaceChildren(heading);
  if (selected) toolbar.append(button(tr("← К компаниям", "← Back to companies"), back, "section-back"));

  const loading = node("p", tr("Загрузка…", "Loading…"), "page-context");
  loading.setAttribute("role", "status");
  content.replaceChildren(loading);
  let jobs;
  try {
    jobs = await invoke("vacancy_choices");
  } catch (cause) {
    if (!isCurrent()) return;
    const error = node("p", String(cause), "workspace-error");
    error.setAttribute("role", "alert");
    const retry = button(tr("Повторить загрузку", "Retry loading"), () => renderCompanies({
      content, toolbar, lang, invoke, isCurrent, company, openCompany, openVacancy, back, state,
    }));
    content.replaceChildren(error, retry);
    return;
  }
  if (!isCurrent()) return;

  // The choice list is newest first. Keep that order for roles and the latest spelling for company names.
  const rows = selected ? jobs.filter(job => key(job.company) === selected)
    .map(job => ({id: job.id, name: job.title})) : companies(jobs, lang);
  if (!rows.length) {
    const empty = node("section", null, "empty");
    if (selected) {
      empty.append(node("h2", tr("Вакансий компании больше нет", "No vacancies left for this company")));
    } else {
      empty.append(node("h2", tr("Компаний пока нет", "No companies yet")),
        node("p", tr("Укажите компанию в карточке вакансии, чтобы она появилась здесь.",
          "Add a company name to a vacancy to see it here.")));
    }
    content.replaceChildren(empty);
    heading.focus();
    return;
  }

  state.directory ??= {};
  if (selected && state.detail?.company !== selected) state.detail = {company: selected};
  const view = selected ? state.detail : state.directory;
  const label = selected ? tr("Вакансии компании", "Company vacancies") : title;
  const tools = node("div", null, "companies-tools");
  const search = node("input");
  search.type = "search";
  search.placeholder = selected ? tr("Поиск по должности", "Search job titles") : tr("Поиск по названию компании", "Search company names");
  search.setAttribute("aria-label", search.placeholder);
  search.value = view.query ?? "";
  const count = node("small");
  count.setAttribute("role", "status");
  tools.append(search, count);
  const list = node("ul", null, selected ? "companies-list companies-vacancies" : "companies-list");
  list.setAttribute("aria-label", label);
  const empty = node("p", tr("Ничего не найдено", "No matches"), "empty");
  const pagination = createPagination({lang, label, onPageChange(start) {
    view.start = start;
    render(true);
  }});
  const plural = new Intl.PluralRules(lang);
  function quantity(number, roles) {
    const form = plural.select(number);
    const nouns = roles
      ? {one: tr("вакансия", "vacancy"), few: "вакансии", many: "вакансий", other: "vacancies"}
      : {one: tr("компания", "company"), few: "компании", many: "компаний", other: "companies"};
    return `${number} ${nouns[form]}`;
  }

  let matches;
  function filter() {
    const query = key(search.value);
    matches = query ? rows.filter(row => key(row.name).includes(query)) : rows;
    count.textContent = quantity(matches.length, Boolean(selected));
    empty.hidden = Boolean(matches.length);
    list.hidden = !matches.length;
  }

  function render(focusFirst = false) {
    const focusIndex = view.focus == null ? -1 : matches.findIndex(row => row.id === view.focus);
    const {start, end} = pagination.update(matches.length, focusIndex >= 0 ? focusIndex : view.start);
    view.start = start;
    view.focus = null;
    list.replaceChildren();
    for (let index = start; index < end; index++) {
      const row = matches[index];
      const item = node("li");
      const open = button(null, () => {
        view.focus = row.id;
        return selected ? openVacancy(row.id) : openCompany(row.name);
      });
      open.append(node("span", row.name));
      if (!selected) open.append(node("small", quantity(row.count, true)));
      item.append(open);
      list.append(item);
      if (index === focusIndex || (focusFirst && index === start)) open.focus();
    }
  }

  search.oninput = () => {
    view.query = search.value;
    view.start = 0;
    filter();
    render();
  };
  content.replaceChildren(tools, list, empty, pagination.element);
  filter();
  if (view.focus == null) heading.focus();
  render();
}
