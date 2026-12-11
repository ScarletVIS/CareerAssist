import {profileFields} from "./profile-fields.mjs";
import {createSkillPicker} from "./skill-picker.mjs";

const labels = {
  ru: {
    profile: "Мой профиль", applications: "Отклики", name: "Имя", role: "Целевая роль",
    location: "Город или регион", workFormat: "Предпочитаемый формат работы",
    summary: "О профессиональном опыте", skills: "Навыки профиля", add: "Добавить",
    remove: "Убрать", save: "Сохранить", profileSaved: "Профиль сохранён",
    saveBeforeImport: "Сначала сохраните изменения профиля.",
    applicationSaved: "Отклик сохранён", newApplication: "Добавить отклик", edit: "Изменить",
    cancel: "Отмена", vacancy: "Вакансия", status: "Статус", nextAction: "Следующее действие",
    empty: "Пока нет откликов", first: "Добавьте отклик и укажите, что нужно сделать дальше.",
    dueDate: "Срок следующего действия", overdue: "Просрочено", today: "Сегодня",
    history: "История отклика", documents: "Документы", noHistory: "Изменений пока нет.",
    resume: "Резюме", letter: "Сопроводительное письмо", sent: "Отправлена версия",
    noDeadline: "Без срока", noAction: "Без следующего действия",
    noJobs: "Чтобы начать отслеживать отклики, добавьте вакансию в раздел «Вакансии».",
    selectSkills: "Введите навык", planned: "Запланирован", applied: "Отправлен",
    interview: "Собеседование", offer: "Оффер", closed: "Закрыт",
  },
  en: {
    profile: "My profile", applications: "Applications", name: "Name", role: "Target role",
    location: "City or region", workFormat: "Preferred work arrangement",
    summary: "Career summary", skills: "Profile skills", add: "Add",
    remove: "Remove", save: "Save", profileSaved: "Profile saved",
    saveBeforeImport: "Save your profile changes before importing a CV.",
    applicationSaved: "Application saved", newApplication: "Add application", edit: "Edit",
    cancel: "Cancel", vacancy: "Vacancy", status: "Status", nextAction: "Next action",
    empty: "No applications yet", first: "Add an application and record what you plan to do next.",
    dueDate: "Next action due", overdue: "Overdue", today: "Today",
    history: "Application history", documents: "Documents", noHistory: "No changes recorded yet.",
    resume: "Résumé", letter: "Cover letter", sent: "Sent version",
    noDeadline: "No due date", noAction: "No next action",
    noJobs: "Add a vacancy in Vacancies to start tracking your applications.",
    selectSkills: "Enter a skill", planned: "Planned", applied: "Applied",
    interview: "Interview", offer: "Offer", closed: "Closed",
  },
};
const states = ["planned", "applied", "interview", "offer", "closed"];

function element(tag, text, className) {
  const el = document.createElement(tag);
  if (text != null) el.textContent = text;
  if (className) el.className = className;
  return el;
}

function action(text, handler, cls) {
  const btn = element("button", text, cls);
  btn.type = "button";
  btn.onclick = handler;
  return btn;
}

function field(parent, title, input) {
  const label = element("label", title);
  input.setAttribute("aria-label", title);
  label.append(input);
  parent.append(label);
  return input;
}

function submitControls(form, text, save, cancel) {
  const errorBox = element("p", "", "workspace-error");
  errorBox.setAttribute("role", "alert");
  const actions = element("div", null, "actions");
  const submit = element("button", text.save, "primary");
  submit.type = "submit";
  if (cancel) actions.append(action(text.cancel, cancel));
  actions.append(submit);
  form.append(errorBox, actions);
  form.onsubmit = async event => {
    event.preventDefault();
    if (submit.disabled) return;
    submit.disabled = true;
    form.inert = true;
    errorBox.textContent = "";
    try { await save(); }
    catch (error) {
      errorBox.textContent = String(error);
    }
    finally { submit.disabled = false; form.inert = false; }
  };
}

async function showProfile(ctx, text) {
  const [profile, conditions] = await Promise.all([ctx.invoke("get_profile"), ctx.invoke("get_profile_conditions")]);
  if (!ctx.isCurrent()) return;
  const form = element("form", null, "workspace-form profile-form");
  const readFields = profileFields(form, profile, conditions, ctx.lang);
  const group = element("fieldset");
  group.append(element("legend", text.skills));
  const chips = element("div", null, "workspace-chips");
  const entry = element("div", null, "entry");
  const input = element("input");
  input.setAttribute("aria-label", text.skills);
  input.placeholder = text.selectSkills;
  const addButton = element("button", text.add);
  addButton.type = "button";
  entry.append(input, addButton);
  const suggestions = element("div", null, "workspace-suggestions");
  group.append(chips, entry, suggestions);
  form.append(group);
  const picker = createSkillPicker({
    input, addButton, chips, suggestions,
    createButton: action, onChange() {}, removeLabel: name => text.remove + " " + name,
  });
  picker.reset(profile.skills, ctx.library.skills);
  const draft = () => JSON.stringify([readFields(), picker.names, input.value]);
  let saved = draft();
  submitControls(form, text, async () => {
    const data = readFields();
    data.item.skills = picker.commit();
    await ctx.invoke("save_profile", data);
    saved = draft();
    ctx.notice(text.profileSaved);
    await ctx.refresh?.();
  });
  ctx.content.append(form);
  return () => {
    if (!form.inert && draft() === saved) return true;
    ctx.notice(text.saveBeforeImport);
    return false;
  };
}

function localDay(now) {
  const pad = n => String(n).padStart(2, "0");
  return [now.getFullYear(), pad(now.getMonth() + 1), pad(now.getDate())].join("-");
}

export function deadlineStatus(date, status, now = new Date()) {
  if (!date || status === "closed") return null;
  const day = localDay(now);
  if (date < day) return "overdue";
  return date === day ? "today" : null;
}

export function applicationHistory(events, sentVersions) {
  const grouped = new Map();
  function append(vacancyId, entry) {
    if (!grouped.has(vacancyId)) grouped.set(vacancyId, []);
    grouped.get(vacancyId).push(entry);
  }
  for (const event of events) append(event.vacancyId, {time: event.occurredAt, event});
  for (const version of sentVersions) append(version.vacancyId, {time: version.sentAt, version});
  for (const entries of grouped.values()) {
    entries.reverse().sort((a, b) => b.time - a.time);
  }
  return grouped;
}

let deadlineTimer;

async function showApplications(ctx, text) {
  const [applications, details, sentVersions] = await Promise.all([
    ctx.invoke("list_applications"), ctx.invoke("tracker_details"), ctx.invoke("sent_versions"),
  ]);
  if (!ctx.isCurrent()) return;
  const jobs = new Map(ctx.library.vacancies.map(job => [job.id, job]));
  const deadlines = new Map(details.deadlines.map(d => [d.vacancyId, d.dueDate]));
  const history = applicationHistory(details.events, sentVersions);
  const badges = [];
  const tracked = new Set(applications.map(item => item.vacancyId));
  const available = ctx.library.vacancies.filter(job => !tracked.has(job.id));
  const editor = element("section");
  const list = element("section");
  ctx.content.append(editor, list);
  let addButton;

  function openForm(existing) {
    editor.replaceChildren();
    list.hidden = true;
    if (addButton) addButton.hidden = true;
    function close() {
      editor.replaceChildren();
      list.hidden = false;
      if (addButton) addButton.hidden = false;
    }
    const form = element("form", null, "workspace-form");
    const vacancy = field(form, text.vacancy, element("select"));
    for (const job of existing ? [jobs.get(existing.vacancyId)] : available) {
      vacancy.add(new Option(job.company ? job.title + " · " + job.company : job.title, String(job.id)));
    }
    vacancy.disabled = Boolean(existing);
    const status = field(form, text.status, element("select"));
    for (const state of states) status.add(new Option(text[state], state));
    status.value = existing?.status ?? "planned";
    const next = field(form, text.nextAction, element("textarea"));
    next.value = existing?.nextAction ?? "";
    next.rows = 2;
    const due = field(form, text.dueDate, element("input"));
    due.type = "date";
    due.min = "0001-01-01";
    due.max = "9999-12-31";
    due.value = deadlines.get(existing?.vacancyId) ?? "";
    submitControls(form, text, async () => {
      await ctx.invoke("save_tracked_application", {
        dueDate: due.value || null,
        item: {vacancyId: Number(vacancy.value), status: status.value, nextAction: next.value},
      });
      ctx.onTrackerChange?.();
      if (!ctx.isCurrent()) return;
      ctx.notice(text.applicationSaved);
      await renderWorkspace("applications", ctx);
    }, close);
    editor.append(form);
    (existing ? status : vacancy).focus();
  }

  if (available.length) {
    addButton = action(text.newApplication, () => openForm(null), "primary");
    ctx.toolbar.append(addButton);
  }
  if (!applications.length) {
    const empty = element("section", null, "empty");
    empty.append(element("h2", text.empty), element("p", available.length ? text.first : text.noJobs));
    list.append(empty);
  }
  for (const item of applications) {
    const job = jobs.get(item.vacancyId);
    if (!job) continue;
    const card = element("article", null, "card workspace-card");
    if (job.company) card.append(element("p", job.company, "company"));
    card.append(element("h3", job.title), element("span", text[item.status], "tag"));
    if (item.nextAction) card.append(element("p", text.nextAction + " — " + item.nextAction));
    const due = deadlines.get(item.vacancyId);
    if (due) {
      const when = element("p");
      card.append(when);
      badges.push({when, due, status: item.status});
    }
    const log = element("details");
    log.append(element("summary", text.history));
    const events = history.get(item.vacancyId) ?? [];
    if (events.length) {
      const entries = element("ol");
      for (const {time, event, version} of events) {
        const when = new Date(time * 1000).toLocaleString(ctx.lang);
        if (version) {
          const entry = element("li", when + " · ");
          entry.append(action(text.sent + " #" + version.id + " · " + text[version.kind],
            () => ctx.openDocuments(item.vacancyId, version.id)));
          entries.append(entry);
        } else {
          entries.append(element("li", [when, text[event.status], event.nextAction || text.noAction,
            event.dueDate ? text.dueDate + " " + event.dueDate : text.noDeadline].join(" · ")));
        }
      }
      log.append(entries);
    } else {
      log.append(element("p", text.noHistory));
    }
    const actions = element("div", null, "actions");
    actions.append(action(text.edit, () => openForm(item)));
    if (ctx.openDocuments) actions.append(action(text.documents, () => ctx.openDocuments(item.vacancyId)));
    card.append(log, actions);
    list.append(card);
  }
  function updateBadges() {
    if (!ctx.isCurrent() || !list.isConnected || !badges.length) return;
    const now = new Date();
    for (const {when, due, status} of badges) {
      const marker = deadlineStatus(due, status, now);
      when.textContent = [text.dueDate, due, marker && text[marker]].filter(Boolean).join(" · ");
    }
    const tomorrow = new Date(now.getFullYear(), now.getMonth(), now.getDate() + 1);
    deadlineTimer = setTimeout(updateBadges, tomorrow - now);
  }
  updateBadges();
}

export async function renderWorkspace(page, ctx) {
  if (!ctx.isCurrent()) return;
  clearTimeout(deadlineTimer);
  const text = labels[ctx.lang] ?? labels.ru;
  ctx.toolbar.replaceChildren(element("h1", text[page]));
  ctx.content.replaceChildren();
  try {
    if (page === "profile") return await showProfile(ctx, text);
    else await showApplications(ctx, text);
  } catch (error) {
    if (ctx.isCurrent()) {
      const errorBox = element("p", String(error), "workspace-error");
      errorBox.setAttribute("role", "alert");
      ctx.content.append(errorBox);
    }
  }
}
