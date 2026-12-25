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
  const failure = node("div");
  const pagination = createPagination({lang, label, onPageChange(start) {
    return load(start, {focusFirst: true});
  }});
  const plural = new Intl.PluralRules(lang);
  function quantity(number, roles) {
    const form = plural.select(number);
    const nouns = roles
      ? {one: tr("вакансия", "vacancy"), few: "вакансии", many: "вакансий", other: "vacancies"}
      : {one: tr("компания", "company"), few: "компании", many: "компаний", other: "companies"};
    return `${number} ${nouns[form]}`;
  }

  let mounted = false;
  async function load(start, {focus = null, focusFirst = false, debounce = false} = {}) {
    const request = state.request = (state.request ?? 0) + 1;
    const current = () => isCurrent() && request === state.request;
    const query = search.value;
    failure.replaceChildren();
    list.inert = pagination.element.inert = true;
    count.textContent = loading.textContent;
    if (debounce) {
      await new Promise(resolve => setTimeout(resolve, 120));
      if (!current()) return;
    }

    let page;
    try {
      page = await invoke("companies_page", {company: selected || null, query, start, focus, lang});
    } catch (cause) {
      if (!current()) return;
      const error = node("p", String(cause), "workspace-error");
      error.setAttribute("role", "alert");
      const retry = button(tr("Повторить загрузку", "Retry loading"), () => load(start, {focus, focusFirst}));
      count.textContent = "";
      if (mounted) {
        list.hidden = empty.hidden = pagination.element.hidden = true;
        failure.replaceChildren(error, retry);
      } else content.replaceChildren(error, retry);
      return;
    }
    if (!current()) return;
    view.start = page.start;
    view.focus = null;
    if (!page.total) {
      const section = node("section", null, "empty");
      if (selected) {
        section.append(node("h2", tr("Вакансий компании больше нет", "No vacancies left for this company")));
      } else {
        section.append(node("h2", tr("Компаний пока нет", "No companies yet")),
          node("p", tr("Укажите компанию в карточке вакансии, чтобы она появилась здесь.",
            "Add a company name to a vacancy to see it here.")));
      }
      content.replaceChildren(section);
      heading.focus();
      return;
    }

    const initial = !mounted;
    if (initial) {
      content.replaceChildren(tools, list, empty, pagination.element, failure);
      mounted = true;
    }
    count.textContent = quantity(page.filtered, Boolean(selected));
    empty.hidden = Boolean(page.filtered);
    list.hidden = !page.filtered;
    list.inert = pagination.element.inert = false;
    pagination.update(page.filtered, page.start);
    list.replaceChildren();
    let target;
    for (const row of page.items) {
      const item = node("li");
      const open = button(null, () => {
        view.focus = row.id;
        return selected ? openVacancy(row.id) : openCompany(row.name);
      });
      open.append(node("span", row.name));
      if (!selected) open.append(node("small", quantity(row.count, true)));
      item.append(open);
      list.append(item);
      if (row.id === focus || (focusFirst && !target)) target = open;
    }
    if (target) target.focus();
    else if (initial) heading.focus();
  }

  search.oninput = () => {
    view.query = search.value;
    view.start = 0;
    view.focus = null;
    return load(0, {debounce:true});
  };
  return load(view.start ?? 0, {focus:view.focus});
}
