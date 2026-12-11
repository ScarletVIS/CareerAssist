import {createSkillPicker} from "./skill-picker.mjs";

const tabs = ["workplaces", "projects", "cases", "achievements", "skills"];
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
    team: "Человек в команде", caseCount: "Кейсов", details: "Подробнее", save: "Сохранить", cancel: "Отмена",
    remove: "Удалить", confirm: "Удалить запись", deleteLinks: "Связанные записи сохранятся.",
    empty: "Пока нет записей", noSkills: "Добавьте навыки в профиль, кейс или карточку опыта.",
    skillInput: "Введите навык", saved: "Изменения сохранены", deleted: "Запись удалена",
    feature: "Фича", refactoring: "Рефакторинг", incident: "Инцидент", other: "Другое",
    problem: "Задача", action: "Что вы сделали", result: "Результат", mistake: "Ошибка", lesson: "Вывод",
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
    team: "Team size", caseCount: "Cases", details: "Details", save: "Save", cancel: "Cancel",
    remove: "Delete", confirm: "Delete entry", deleteLinks: "Linked entries will be kept.",
    empty: "No entries yet", noSkills: "Add skills to your profile, a case or an experience entry.",
    skillInput: "Enter a skill", saved: "Changes saved", deleted: "Entry deleted",
    feature: "Feature", refactoring: "Refactoring", incident: "Incident", other: "Other",
    problem: "Problem", action: "What you did", result: "Result", mistake: "Mistake", lesson: "Lesson",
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

function editor(ctx, snapshot, entry, t, close) {
  const kind = entry.kind;
  const form = el("form", null, "workspace-form experience-form");
  form.append(el("h2", t[(entry.id ? "edit" : "add") + suffix[kind]]));
  const fields = el("div", null, "workspace-fields");
  const controls = {};
  function field(key, label, type = "text", options) {
    const group = el("label", label);
    const input = el(options ? "select" : type === "textarea" ? "textarea" : "input");
    if (options) {
      input.add(new Option(t.unspecified, ""));
      for (const [value, name] of options) input.add(new Option(name, String(value)));
    } else if (type === "textarea") {
      input.rows = 4;
      group.className = "experience-wide";
    } else {
      input.type = type;
    }
    if (type === "checkbox") {
      group.className = "experience-check";
      input.checked = Boolean(entry[key]);
      group.prepend(input);
    } else {
      input.value = entry[key] ?? "";
      group.append(input);
    }
    fields.append(group);
    controls[key] = input;
    return input;
  }
  if (kind === "workplace") field("company", t.company).required = true;
  const title = field("title", {workplace: t.position, project: t.projectName, achievement: t.achievementName}[kind]);
  title.required = true;
  const parents = kind => snapshot.entries.filter(item => item.kind === kind)
    .map(item => [item.id, entryName(item)]);
  if (kind === "achievement") field("projectId", t.project, "select", parents("project"));
  if (kind !== "workplace") field("workplaceId", t.workplace, "select", parents("workplace"));
  if (controls.projectId) {
    const syncWorkplace = () => {
      const project = snapshot.entries.find(item => item.id === Number(controls.projectId.value));
      controls.workplaceId.disabled = Boolean(project);
      if (project) controls.workplaceId.value = project.workplaceId ?? "";
    };
    controls.projectId.onchange = syncWorkplace;
    syncWorkplace();
  }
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
  picker.reset(entry.skills ?? [], ctx.library.skills);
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

function caseCard(item, details, entries, t) {
  const card = el("article", null, "card experience-card");
  card.append(el("h3", item.title));
  const parent = entries.get(details.projectId) ?? entries.get(details.workplaceId);
  const metadata = [t[details.kind], parent && entryName(parent),
    details.importance && t.importance + " " + "★".repeat(details.importance)].filter(Boolean);
  if (metadata.length) card.append(el("p", metadata.join(" · "), "company"));
  const sections = {...details, action: item.action, result: item.result};
  const lines = ["problem", "action", "result", "mistake", "lesson"].filter(key => sections[key]);
  if (lines.length) {
    const disclosure = el("details");
    disclosure.append(el("summary", t.details));
    const terms = el("dl");
    for (const key of lines) terms.append(el("dt", t[key]), el("dd", sections[key]));
    disclosure.append(terms);
    card.append(disclosure);
  }
  card.append(tags(item.skills));
  return card;
}

function entryCard(item, entries, cases, t, lang) {
  const card = el("article", null, "card experience-card");
  card.append(el("h3", entryName(item)));
  const metadata = [experiencePeriod(item, lang), t[item.employment] ?? item.employment,
    t[item.workFormat] ?? item.workFormat];
  if (item.teamSize) metadata.push(t.team + " " + item.teamSize);
  if (item.kind === "project") {
    const count = Object.values(cases).filter(details => details.projectId === item.id).length;
    metadata.push(t.caseCount + " " + count);
  }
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
  const tab = tabs.includes(ctx.tab) ? ctx.tab : "workplaces";
  ctx = {...ctx, tab};
  const t = copy[ctx.lang];
  const [snapshot, profile] = await Promise.all([
    ctx.invoke("list_experience"), tab === "skills" ? ctx.invoke("get_profile") : null,
  ]);
  if (!ctx.isCurrent()) return;
  const entries = new Map(snapshot.entries.map(entry => [entry.id, entry]));
  ctx.toolbar.append(el("h1", t.experience));
  const navigation = el("div", null, "experience-tabs");
  navigation.setAttribute("role", "group");
  navigation.setAttribute("aria-label", t.experience);
  for (const key of tabs) {
    const control = button(t[key], () => ctx.openTab(key));
    control.setAttribute("aria-pressed", String(tab === key));
    navigation.append(control);
  }
  const body = el("section");
  ctx.content.append(navigation, body);
  const localError = el("p", "", "workspace-error");
  localError.setAttribute("role", "alert");
  const list = el("div");
  const actions = el("div", null, "actions experience-actions");
  const heading = el("h2", t[tab]);
  const header = el("div", null, "experience-heading");
  header.append(heading, actions);
  function showList() {
    body.replaceChildren(header, localError, list);
  }
  function editEntry(entry) {
    const form = editor(ctx, snapshot, entry, t, showList);
    body.replaceChildren(form);
    form.querySelector("input").focus();
  }
  showList();
  if (tab === "cases") {
    actions.append(button(t.importCases, async () => {
      try { await ctx.importCases(); } catch (error) { localError.textContent = String(error); }
    }), button(t.addCase, () => ctx.editCase({}, snapshot), "primary"));
    for (const item of ctx.library.cases) {
      const card = caseCard(item, snapshot.caseDetails[item.id] ?? {}, entries, t);
      card.append(button(t.edit, () => ctx.editCase(item, snapshot)));
      list.append(card);
    }
  } else if (tab === "skills") {
    actions.append(button(t.manageSkills, ctx.openProfile));
    for (const {name, sources} of collectSkills(profile, snapshot.entries, ctx.library.cases, t, ctx.lang)) {
      const card = el("article", null, "card experience-card");
      card.append(el("h3", name), el("p", [...sources].join(" · "), "company"));
      list.append(card);
    }
  } else {
    const kind = kinds[tab];
    actions.append(button(t["add" + suffix[kind]], () => editEntry({kind}), "primary"));
    for (const item of snapshot.entries.filter(entry => entry.kind === kind)
      .sort((a, b) => b.startMonth.localeCompare(a.startMonth) || b.id - a.id)) {
      const card = entryCard(item, entries, snapshot.caseDetails, t, ctx.lang);
      const controls = el("div", null, "actions");
      controls.append(button(t.edit, () => editEntry(item)), button(t.remove, () => confirmDelete(ctx, card, controls, item, t)));
      card.append(controls);
      list.append(card);
    }
  }
  if (!list.children.length) list.append(el("p", tab === "skills" ? t.noSkills : t.empty, "empty"));
}
