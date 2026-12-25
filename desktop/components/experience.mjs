import {createSkillPicker} from "./skill-picker.mjs";
import {bindProjectWorkplace, loadExperienceParents} from "./case-details.mjs";
import {dropdownOptions, setSelectOptions, setSelectValue} from "./paged-select.mjs";
import {text} from "../i18n.mjs";

const tabs = ["cases", "workplaces", "projects", "achievements", "skills"];
const kinds = {workplaces: "workplace", projects: "project", achievements: "achievement"};
const copy = {
  ru: {
    experience: "Опыт", workplaces: "Места работы", projects: "Проекты", cases: "Кейсы",
    achievements: "Достижения", skills: "Навыки", add: "Добавить", edit: "Изменить",
    addWorkplace: "Добавить место работы", addProject: "Добавить проект", addCase: "Добавить кейс",
    addAchievement: "Добавить достижение", editWorkplace: "Изменить место работы", editProject: "Изменить проект",
    editAchievement: "Изменить достижение", importCases: "Импортировать опыт", manageSkills: "Навыки в профиле",
    company: "Компания", position: "Должность", projectName: "Название проекта", achievementName: "Название достижения",
    description: "Описание", responsibilities: "Обязанности и результаты", startMonth: "Начало", endMonth: "Окончание",
    ongoing: "По настоящее время", employment: "Занятость", workFormat: "Формат работы", fullTime: "Полная занятость",
    partTime: "Частичная занятость", contract: "Контракт", freelance: "Фриланс", internship: "Стажировка",
    remote: "Удалённо", office: "Офис", hybrid: "Гибрид", teamSize: "Размер команды", role: "Роль в проекте",
    workplace: "Место работы", project: "Проект", unspecified: "Не указано", current: "сейчас",
    team: "Человек в команде", caseCount: "Кейсов", save: "Сохранить", cancel: "Отмена",
    remove: "Удалить", confirm: "Удалить запись", deleteLinks: "Связанные записи сохранятся.",
    empty: "Пока нет записей", noSkills: "Добавьте навыки в профиль, кейс или карточку опыта.",
    skillInput: "Введите навык", saved: "Изменения сохранены", deleted: "Запись удалена",
    feature: "Новая функция", refactoring: "Рефакторинг", incident: "Инцидент", other: "Другое",
    problem: "Задача", action: "Что вы сделали", result: "Результат", mistake: "Ошибка", lesson: "Вывод",
    caseSearch: "Поиск кейсов", caseHint: "Название, результат, навык или проект", caseSkill: "Навык", allCaseSkills: "Все навыки",
    clearCaseFilters: "Сбросить фильтры", noCases: "Добавьте кейс с конкретным результатом и навыками, которые помогли его получить.",
    noMatchingCases: "Кейсы не найдены. Измените запрос или сбросьте фильтры.",
    caseMatches: (count, total) => `Найдено ${count} из ${total}`,
    profile: "Профиль", importance: "Значимость", deleteQuestion: title => 'Удалить «' + title + '»?',
  },
  en: {
    experience: "Experience", workplaces: "Work history", projects: "Projects", cases: "Cases",
    achievements: "Achievements", skills: "Skills", add: "Add", edit: "Edit",
    addWorkplace: "Add a workplace", addProject: "Add a project", addCase: "Add a case",
    addAchievement: "Add an achievement", editWorkplace: "Edit workplace", editProject: "Edit project",
    editAchievement: "Edit achievement", importCases: "Import experience", manageSkills: "Profile skills",
    company: "Company", position: "Position", projectName: "Project name", achievementName: "Achievement title",
    description: "Description", responsibilities: "Responsibilities and results", startMonth: "From", endMonth: "To",
    ongoing: "Present", employment: "Employment type", workFormat: "Work arrangement", fullTime: "Full-time",
    partTime: "Part-time", contract: "Contract", freelance: "Freelance", internship: "Internship",
    remote: "Remote", office: "On-site", hybrid: "Hybrid", teamSize: "Team size", role: "Project role",
    workplace: "Workplace", project: "Project", unspecified: "Unspecified", current: "present",
    team: "Team size", caseCount: "Cases", save: "Save", cancel: "Cancel",
    remove: "Delete", confirm: "Delete entry", deleteLinks: "Linked entries will be kept.",
    empty: "No entries yet", noSkills: "Add skills to your profile, a case or an experience entry.",
    skillInput: "Enter a skill", saved: "Changes saved", deleted: "Entry deleted",
    feature: "Feature", refactoring: "Refactoring", incident: "Incident", other: "Other",
    problem: "Problem", action: "What you did", result: "Result", mistake: "Mistake", lesson: "Lesson",
    caseSearch: "Search cases", caseHint: "Title, result, skill, or project", caseSkill: "Skill", allCaseSkills: "All skills",
    clearCaseFilters: "Clear filters", noCases: "Add a case with a concrete result and the skills you used to achieve it.",
    noMatchingCases: "No matching cases. Change your search or clear the filters.",
    caseMatches: (count, total) => `${count} of ${total} cases`,
    profile: "Profile", importance: "Importance", deleteQuestion: title => 'Delete “' + title + '”?',
  },
};
const suffix = {workplace: "Workplace", project: "Project", achievement: "Achievement"};
const employment = ["fullTime", "partTime", "contract", "freelance", "internship"];
const arrangements = ["remote", "office", "hybrid"];

function el(tag, text, className) {
  const node = document.createElement(tag);
  if (text != null) node.textContent = text;
  if (className) node.className = className;
  return node;
}

function button(label, fn, cls) {
  const node = el("button", label, cls);
  node.type = "button";
  node.onclick = fn;
  return node;
}

function tags(names) {
  const group = el("div", null, "tags");
  for (const name of names) group.append(el("span", name, "tag"));
  return group;
}

function entryName(entry) {
  return [entry.title, entry.company].filter(Boolean).join(" — ");
}

export function experiencePeriod(entry, lang, now = new Date()) {
  const month = date => {
    if (!date) return "";
    const [year, number] = date.split("-");
    return lang === "ru" ? number + "." + year : date;
  };
  const from = month(entry.startMonth);
  const end = entry.ongoing ? copy[lang].current : month(entry.endMonth);
  if (from && end) {
    const monthIndex = value => {
      const [year, month] = value.split("-").map(Number);
      return year * 12 + month - 1;
    };
    const last = entry.ongoing ? now.getFullYear() * 12 + now.getMonth() : monthIndex(entry.endMonth);
    const months = last - monthIndex(entry.startMonth) + 1;
    const range = from + " — " + end;
    if (months < 1) return range;
    const format = (unit, value) => new Intl.NumberFormat(lang, {style: "unit", unit, unitDisplay: "long"}).format(value);
    const duration = [];
    if (months >= 12) duration.push(format("year", Math.floor(months / 12)));
    if (months % 12) duration.push(format("month", months % 12));
    return range + " (" + duration.join(" ") + ")";
  }
  if (from) return (lang === "ru" ? "с " : "from ") + from;
  if (!entry.ongoing && end) return (lang === "ru" ? "по " : "until ") + end;
  return end;
}

function editor(ctx, parents, entry, t, close) {
  const kind = entry.kind;
  const form = el("form", null, "card workspace-form experience-form");
  form.append(el("h2", t[(entry.id ? "edit" : "add") + suffix[kind]]));
  const fields = el("div", null, "workspace-fields");
  const controls = {};
  function field(key, label, type = "text", options, source) {
    const group = el("label", label);
    const input = el(options ? "select" : type === "textarea" ? "textarea" : "input");
    if (type === "textarea") {
      input.rows = 4;
      group.className = "experience-wide";
    } else if (!options) {
      input.type = type;
    }
    if (type === "checkbox") {
      group.className = "experience-check";
      input.checked = Boolean(entry[key]);
      group.prepend(input);
    } else {
      group.append(input);
      if (options) setSelectOptions(input, [["", t.unspecified], ...options], {lang:ctx.lang, label, source, value:entry[key] ?? ""});
      else input.value = entry[key] ?? "";
    }
    fields.append(group);
    controls[key] = input;
    return input;
  }
  if (kind === "workplace") field("company", t.company).required = true;
  const title = field("title", {workplace: t.position, project: t.projectName, achievement: t.achievementName}[kind]);
  title.required = true;
  if (parents?.project) field("projectId", t.project, "select", parents.project.entries, parents.project.source);
  if (parents) field("workplaceId", t.workplace, "select", parents.workplace.entries, parents.workplace.source);
  if (controls.projectId) bindProjectWorkplace(controls.projectId, controls.workplaceId, parents.project);
  if (kind === "workplace") {
    field("employment", t.employment, "select", employment.map(key => [key, t[key]]));
    field("workFormat", t.workFormat, "select", arrangements.map(key => [key, t[key]]));
  }
  if (kind === "project") {
    field("role", t.role);
    const team = field("teamSize", t.teamSize, "number");
    team.min = "1";
    team.max = "4294967295";
  }
  field("startMonth", t.startMonth, "month");
  field("endMonth", t.endMonth, "month");
  field("ongoing", t.ongoing, "checkbox");
  function syncPeriod() {
    controls.endMonth.disabled = controls.ongoing.checked;
    controls.endMonth.min = controls.startMonth.value;
  }
  controls.ongoing.onchange = syncPeriod;
  controls.startMonth.oninput = syncPeriod;
  syncPeriod();
  field("description", kind === "workplace" ? t.responsibilities : t.description, "textarea");
  form.append(fields);
  const group = el("fieldset");
  group.append(el("legend", t.skills));
  const chips = el("div", null, "workspace-chips");
  const row = el("div", null, "entry");
  const input = el("input");
  input.placeholder = t.skillInput;
  input.setAttribute("aria-label", t.skills);
  const add = button(t.add);
  row.append(input, add);
  const suggestions = el("div", null, "workspace-suggestions");
  group.append(chips, row, suggestions);
  form.append(group);
  const picker = createSkillPicker({
    input, addButton: add, chips, suggestions, createButton: button, onChange() {},
    removeLabel: name => t.remove + " " + name,
  });
  picker.reset(entry.skills ?? [], ctx.invoke);
  const error = el("p", "", "workspace-error");
  error.setAttribute("role", "alert");
  const footer = el("div", null, "actions");
  const submit = el("button", t.save, "primary");
  submit.type = "submit";
  footer.append(submit, button(t.cancel, close));
  form.append(error, footer);
  form.onsubmit = async event => {
    event.preventDefault();
    if (submit.disabled || !form.reportValidity()) return;
    form.inert = true;
    submit.disabled = true;
    const item = {id: entry.id ?? null, kind, skills: picker.commit()};
    for (const [key, control] of Object.entries(controls)) {
      if (key === "ongoing") item[key] = control.checked;
      else if (["workplaceId", "projectId", "teamSize"].includes(key)) {
        item[key] = control.disabled || !control.value ? null : Number(control.value);
      } else item[key] = control.disabled ? "" : control.value;
    }
    try {
      const id = await ctx.invoke("save_experience", {item});
      entry.id = id;
      await ctx.refresh();
      if (ctx.isCurrent()) {
        ctx.notice(t.saved);
        ctx.openTab(ctx.tab);
      }
    } catch (cause) {
      error.textContent = String(cause);
    } finally {
      submit.disabled = false;
      form.inert = false;
    }
  };
  return form;
}

const caseKey = value => value.trim().normalize("NFKC").toLowerCase().replace(/\s+/gu, " ");
const caseWords = query => caseKey(query).split(" ").filter(Boolean);

function caseRecord(item, details, entries) {
  const project = entries.get(details.projectId);
  const workplace = entries.get(project ? project.workplaceId : details.workplaceId);
  const context = [project && entryName(project), workplace && entryName(workplace)].filter(Boolean);
  return {
    item, details, context,
    skills: new Set(item.skills.map(caseKey)),
    searchable: caseKey([item.title, item.result, ...context, ...item.skills].join(" ")),
  };
}

function caseNotes(item, details, t) {
  const notes = el("dl", null, "experience-case-notes");
  const sections = {...details, action: item.action, result: item.result};
  for (const key of ["result", "problem", "action", "mistake", "lesson"]) {
    if (!sections[key]?.trim()) continue;
    const block = el("div", null, key === "result" ? "experience-case-outcome" : null);
    block.append(el("dt", t[key]), el("dd", sections[key]));
    notes.append(block);
  }
  return notes;
}

function caseLibrary(ctx, snapshot, entries, t, skills) {
  const records = ctx.library.cases.map(item => caseRecord(item, snapshot.caseDetails[item.id] ?? {}, entries));
  const state = ctx.caseView ?? {query: "", skill: "", id: null};
  const revealed = records.find(({item}) => item.id === state.reveal);
  delete state.reveal;
  if (revealed) {
    state.id = revealed.item.id;
    if (caseWords(state.query).some(word => !revealed.searchable.includes(word))) state.query = "";
    if (state.skill && !revealed.skills.has(state.skill)) state.skill = "";
  }
  if (!records.length) return el("p", t.noCases, "empty");

  const library = el("div", null, "experience-case-library");
  const controls = el("div", null, "experience-case-filters");
  const searchLabel = el("label", t.caseSearch);
  const search = el("input");
  search.type = "search";
  search.placeholder = t.caseHint;
  search.value = state.query;
  searchLabel.append(search);

  const skillLabel = el("label", t.caseSkill);
  const skill = el("select");
  skill.setAttribute("aria-label", t.caseSkill);
  skillLabel.append(skill);
  setSelectOptions(skill, [["", t.allCaseSkills], ...skills.entries],
    {lang:ctx.lang, label:t.caseSkill, source:skills.source, value:state.skill});
  state.skill = skill.value;
  const reset = button(t.clearCaseFilters, () => {
    state.query = search.value = "";
    state.skill = "";
    setSelectValue(skill, "");
    render();
    search.focus();
  }, "experience-case-reset");
  controls.append(searchLabel, skillLabel, reset);

  const count = el("span", null, "experience-case-count");
  count.setAttribute("role", "status");
  const rows = el("ul", null, "experience-case-rows");
  rows.setAttribute("aria-label", t.cases);
  const catalog = el("div", null, "experience-case-catalog");
  catalog.append(count, rows);

  const inspector = el("article", null, "card experience-case-inspector");
  inspector.id = "experience-case-inspector";
  inspector.setAttribute("aria-labelledby", "experience-case-title");
  const inspectorHeading = el("div", null, "experience-case-inspector-heading");
  const title = el("h3");
  title.id = "experience-case-title";
  title.tabIndex = -1;
  title.setAttribute("aria-live", "polite");
  const edit = button(t.edit);
  inspectorHeading.append(title, edit);
  const detailsPanel = el("div", null, "experience-case-detail");
  inspector.append(inspectorHeading, detailsPanel);
  const columns = el("div", null, "experience-case-columns");
  columns.append(catalog, inspector);
  library.append(controls, columns);

  search.oninput = () => { state.query = search.value; render(); };
  skill.onchange = () => { state.skill = skill.value; render(); };

  function showCase({item, details, context}) {
    if (title.textContent !== item.title) title.textContent = item.title;
    edit.onclick = () => ctx.editCase(item, snapshot);
    detailsPanel.replaceChildren();
    const metadata = [...context, t[details.kind], details.importance && `${t.importance} ${details.importance}/5`].filter(Boolean);
    if (metadata.length) detailsPanel.append(el("p", metadata.join(" · "), "experience-case-meta"));
    const notes = caseNotes(item, details, t);
    if (notes.children.length) detailsPanel.append(notes);
    if (item.skills.length) detailsPanel.append(tags(item.skills));
  }

  function focusSelection(choice) {
    const target = inspector.offsetTop > catalog.offsetTop ? title : choice;
    target.focus();
  }

  function render(focusId) {
    const tokens = caseWords(state.query);
    const matching = records.filter(row => (!state.skill || row.skills.has(state.skill)) &&
      tokens.every(token => row.searchable.includes(token)));
    const selected = matching.find(({item}) => item.id === state.id) ?? matching[0];
    const summary = t.caseMatches(matching.length, records.length);
    if (count.textContent !== summary) count.textContent = summary;
    reset.disabled = !state.query && !state.skill;
    rows.replaceChildren();
    let focus;
    for (const record of matching) {
      const {item, context} = record;
      const choice = button(null, () => {
        state.id = item.id;
        if (record !== selected) render(item.id);
        else focusSelection(choice);
      }, "experience-case-choice");
      choice.setAttribute("aria-pressed", String(record === selected));
      choice.setAttribute("aria-controls", inspector.id);
      choice.append(el("strong", item.title));
      if (item.result?.trim()) choice.append(el("span", item.result, "experience-case-preview"));
      if (context.length) choice.append(el("small", context.join(" · "), "experience-case-meta"));
      const row = el("li");
      row.append(choice);
      rows.append(row);
      if (item.id === focusId) focus = choice;
    }
    inspector.hidden = !selected;
    columns.classList.toggle("experience-case-no-selection", !selected);
    if (selected) showCase(selected);
    else rows.append(el("li", t.noMatchingCases, "experience-case-no-matches"));
    if (focus) focusSelection(focus);
  }
  render();
  return library;
}

function entryCard(item, entries, caseCounts, t, lang) {
  const card = el("article", null, "card experience-card");
  card.append(el("h3", entryName(item)));
  const metadata = [experiencePeriod(item, lang), t[item.employment] ?? item.employment,
    t[item.workFormat] ?? item.workFormat];
  if (item.teamSize) metadata.push(t.team + " " + item.teamSize);
  if (item.kind === "project") metadata.push(t.caseCount + " " + (caseCounts.get(item.id) ?? 0));
  if (metadata.some(Boolean)) card.append(el("p", metadata.filter(Boolean).join(" · "), "company"));
  if (item.description) card.append(el("p", item.description));
  const parent = entries.get(item.projectId) ?? entries.get(item.workplaceId);
  const relationship = [parent && entryName(parent), item.role].filter(Boolean);
  if (relationship.length) card.append(el("p", relationship.join(" · "), "company"));
  card.append(tags(item.skills));
  return card;
}

function confirmDelete(ctx, card, actions, item, t) {
  const panel = el("div", null, "experience-confirm");
  const error = el("p", "", "workspace-error");
  error.setAttribute("role", "alert");
  const cancel = button(t.cancel, () => { panel.remove(); actions.hidden = false; actions.lastChild.focus(); });
  const remove = button(t.confirm, async () => {
    if (panel.inert) return;
    panel.inert = true;
    try {
      await ctx.invoke("delete_experience", {id: item.id});
      if (ctx.isCurrent()) {
        ctx.notice(t.deleted);
        ctx.openTab(ctx.tab);
      }
    } catch (cause) { error.textContent = String(cause); }
    finally { panel.inert = false; }
  });
  panel.append(el("p", t.deleteQuestion(entryName(item)) + " " + t.deleteLinks), cancel, remove, error);
  actions.hidden = true;
  card.append(panel);
  cancel.focus();
}

export function collectSkills(profile, entries, cases, t, lang) {
  const groups = new Map();
  function collect(names, source) {
    for (const name of names) {
      const key = name.toLowerCase();
      if (!groups.has(key)) groups.set(key, {name, sources: new Set()});
      groups.get(key).sources.add(source);
    }
  }
  collect(profile.skills, t.profile);
  for (const entry of entries) collect(entry.skills, entryName(entry));
  for (const story of cases) collect(story.skills, story.title);
  return [...groups.values()].sort((a, b) => a.name.localeCompare(b.name, lang));
}

export async function renderExperience(ctx) {
  const tab = tabs.includes(ctx.tab) ? ctx.tab : "cases";
  ctx = {...ctx, tab};
  const t = copy[ctx.lang];
  const [snapshot, profile, skills] = await Promise.all([
    ctx.invoke("list_experience", {kind: tab}), tab === "skills" ? ctx.invoke("get_profile") : null,
    tab === "cases" && ctx.library.cases.length
      ? dropdownOptions(ctx.invoke, "caseskill", ctx.lang, ctx.caseView?.skill) : null,
  ]);
  if (!ctx.isCurrent()) return;
  const entries = new Map(snapshot.entries.map(entry => [entry.id, entry]));
  ctx.toolbar.append(el("h1", t.experience));
  const navigation = el("nav", null, "section-navigation experience-tabs");
  navigation.setAttribute("aria-label", t.experience);
  for (const key of tabs) {
    const control = button(t[key], () => { if (key !== tab) ctx.openTab(key); });
    if (tab === key) control.setAttribute("aria-current", "page");
    navigation.append(control);
  }
  const body = el("section");
  ctx.content.append(navigation, body);
  if (ctx.focusSection) navigation.querySelector("[aria-current]").focus();
  const localError = el("p", "", "workspace-error");
  localError.setAttribute("role", "alert");
  const list = el("div", null, tab === "cases" ? null : "experience-entries");
  const actions = el("div", null, "page-actions experience-actions");
  const heading = el("h2", t[tab]);
  const header = el("div", null, "experience-heading");
  header.append(heading, actions);
  function showList() {
    body.replaceChildren(header, localError, list);
  }
  async function editEntry(entry) {
    if (body.inert) return;
    let parents;
    if (entry.kind !== "workplace") {
      body.inert = true;
      localError.textContent = "";
      try {
        parents = await loadExperienceParents(ctx.invoke, ctx.lang, entry, entry.kind === "achievement");
      } catch (cause) {
        if (ctx.isCurrent()) localError.textContent = String(cause);
        return;
      } finally {
        body.inert = false;
      }
      if (!ctx.isCurrent()) return;
    }
    const form = editor(ctx, parents, entry, t, showList);
    body.replaceChildren(form);
    form.querySelector("input").focus();
  }
  showList();
  actions.append(button(text(ctx.lang, "addExperienceAi"), ctx.openAiExperience));
  if (tab === "cases") {
    actions.append(button(t.importCases, async () => {
      try { await ctx.importCases(); } catch (error) { localError.textContent = String(error); }
    }), button(t.addCase, () => ctx.editCase({}, snapshot), "primary"));
    list.append(caseLibrary(ctx, snapshot, entries, t, skills));
  } else if (tab === "skills") {
    actions.append(button(t.manageSkills, ctx.openProfile));
    for (const {name, sources} of collectSkills(profile, snapshot.entries, ctx.library.cases, t, ctx.lang)) {
      const card = el("article", null, "card experience-card");
      card.append(el("h3", name), el("p", [...sources].join(" · "), "company"));
      list.append(card);
    }
  } else {
    const kind = kinds[tab];
    const caseCounts = new Map();
    for (const {projectId} of Object.values(snapshot.caseDetails)) {
      if (projectId) caseCounts.set(projectId, (caseCounts.get(projectId) ?? 0) + 1);
    }
    actions.append(button(t["add" + suffix[kind]], () => editEntry({kind}), "primary"));
    for (const item of snapshot.entries.filter(entry => entry.kind === kind)
      .sort((a, b) => b.startMonth.localeCompare(a.startMonth) || b.id - a.id)) {
      const card = entryCard(item, entries, caseCounts, t, ctx.lang);
      const controls = el("div", null, "actions");
      controls.append(button(t.edit, () => editEntry(item)), button(t.remove, () => confirmDelete(ctx, card, controls, item, t)));
      card.append(controls);
      list.append(card);
    }
  }
  if (!list.children.length) list.append(el("p", tab === "skills" ? t.noSkills : t.empty, "empty"));
}
