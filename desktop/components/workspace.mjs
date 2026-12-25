import {applicationStates, statusDropdown} from "./application-status.mjs";
import {findTrackerRow, trackerRows, trackerHhTools, threadDetails} from "./tracker-hh.mjs";
import {createPagination} from "./pagination.mjs";
import {profileFields} from "./profile-fields.mjs";
import {createSkillPicker} from "./skill-picker.mjs";
import {dropdownOptions, setSelectOptions} from "./paged-select.mjs";
import {text as translate} from "../i18n.mjs";

const labels = {
  ru: {
    profile: "Мой профиль", applications: "Отклики", name: "Имя", role: "Целевая роль",
    location: "Город или регион", workFormat: "Предпочитаемый формат работы",
    summary: "О профессиональном опыте", skills: "Навыки профиля", add: "Добавить",
    remove: "Убрать", save: "Сохранить", profileSaved: "Профиль сохранён",
    saveBeforeImport: "Сначала сохраните изменения профиля.",
    applicationSaved: "Отклик сохранён", newApplication: "Добавить отклик",
    cancel: "Отмена", vacancy: "Вакансия", status: "Статус", nextAction: "Следующее действие",
    empty: "Пока нет откликов", first: "Добавьте отклик и укажите, что нужно сделать дальше.",
    dueDate: "Срок следующего действия", overdue: "Просрочено", today: "Сегодня",
    upcoming: "Предстоит", closedApplications: "Закрытые отклики", agenda: "Задачи по откликам",
    applicationDetails: "Детали отклика", changeStatus: "Сменить статус",
    historyFailed: "Отклик сохранён. Не удалось обновить историю.",
    history: "История отклика", documents: "Документы", noHistory: "Изменений пока нет.",
    sentDocuments: "Отправленные документы",
    reply: "Ответ работодателя",
    stage: "Этап отбора", note: "Комментарий",
    replyKinds: {
      received: "Есть ответ", question: "Уточняющий вопрос", invitation: "Приглашение на собеседование",
      assignment: "Тестовое задание", offer: "Оффер", rejection: "Отказ", other: "Другое",
    },
    stages: {screening: "Отбор резюме", hr: "HR-скрининг", technical: "Техническое интервью",
      assignment: "Тестовое задание", final: "Финальное интервью"},
    undoReply: "Снять отметку об ответе", removedReply: "Отметка об ответе снята",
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
    saveBeforeImport: "Save your profile changes first.",
    applicationSaved: "Application saved", newApplication: "Add application",
    cancel: "Cancel", vacancy: "Vacancy", status: "Status", nextAction: "Next action",
    empty: "No applications yet", first: "Add an application and record what you plan to do next.",
    dueDate: "Next action due", overdue: "Overdue", today: "Today",
    upcoming: "Upcoming", closedApplications: "Closed applications", agenda: "Application tasks",
    applicationDetails: "Application details", changeStatus: "Change status",
    historyFailed: "Application saved. Could not refresh history.",
    history: "Application history", documents: "Documents", noHistory: "No changes recorded yet.",
    sentDocuments: "Sent documents",
    reply: "Employer reply",
    stage: "Hiring stage", note: "Comment",
    replyKinds: {
      received: "Reply received", question: "Follow-up question", invitation: "Interview invitation",
      assignment: "Take-home assignment", offer: "Offer", rejection: "Rejection", other: "Other",
    },
    stages: {screening: "Résumé review", hr: "HR screening", technical: "Technical interview",
      assignment: "Take-home assignment", final: "Final interview"},
    undoReply: "Remove reply mark", removedReply: "Reply mark removed",
    resume: "Résumé", letter: "Cover letter", sent: "Sent version",
    noDeadline: "No due date", noAction: "No next action",
    noJobs: "Add a vacancy in Vacancies to start tracking your applications.",
    selectSkills: "Enter a skill", planned: "Planned", applied: "Applied",
    interview: "Interview", offer: "Offer", closed: "Closed",
  },
};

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
  const personal = element("div", null, "profile-column");
  const preferences = element("div", null, "profile-column");
  form.append(personal, preferences);
  const readFields = profileFields(personal, preferences, profile, conditions, ctx.lang);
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
  preferences.append(group);
  const picker = createSkillPicker({
    input, addButton, chips, suggestions,
    createButton: action, onChange() {}, removeLabel: name => text.remove + " " + name,
  });
  picker.reset(profile.skills, ctx.invoke);
  const draft = () => JSON.stringify([readFields(), picker.names, input.value]);
  let saved = draft();
  function canLeave() {
    if (!form.inert && draft() === saved) return true;
    ctx.notice(text.saveBeforeImport);
    return false;
  }
  submitControls(form, text, async () => {
    const data = readFields();
    data.item.skills = picker.commit();
    await ctx.invoke("save_profile", data);
    saved = draft();
    ctx.notice(text.profileSaved);
    if (ctx.isCurrent()) ctx.offerSearch?.(data.item, canLeave, true);
    await ctx.refresh?.();
  });
  ctx.content.append(form);
  ctx.offerSearch?.(profile, canLeave, false);
  return canLeave;
}

function localDay(now) {
  const pad = n => String(n).padStart(2, "0");
  return [String(now.getFullYear()).padStart(4, "0"), pad(now.getMonth() + 1), pad(now.getDate())].join("-");
}

export function deadlineStatus(date, status, now = new Date()) {
  if (!date || status === "closed") return null;
  const day = localDay(now);
  if (date < day) return "overdue";
  return date === day ? "today" : null;
}

export function groupApplications(applications, deadlines, now = new Date()) {
  const groups = new Map(["overdue", "today", "upcoming", "noDeadline", "closedApplications"]
    .map(key => [key, []]));
  const dateOf = item => deadlines.get(item.vacancyId);
  for (const item of applications) {
    const due = dateOf(item);
    const key = item.status === "closed" ? "closedApplications"
      : deadlineStatus(due, item.status, now) ?? (due ? "upcoming" : "noDeadline");
    groups.get(key).push(item);
  }
  for (const key of ["overdue", "today", "upcoming"]) {
    groups.get(key).sort((a, b) => dateOf(a).localeCompare(dateOf(b)));
  }
  return [...groups].filter(([, items]) => items.length);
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
let updateAgenda;

export function stopApplicationAgenda() {
  clearTimeout(deadlineTimer);
  deadlineTimer = undefined;
  updateAgenda = undefined;
}

export function refreshApplicationAgenda() {
  updateAgenda?.();
}

function agendaDate(date, status, now, formatters, text) {
  const isCurrentYear = date.startsWith(localDay(now).slice(0, 4) + "-");
  const formatter = isCurrentYear ? formatters.short : formatters.full;
  const time = element("time", formatter.format(new Date(date + "T12:00:00Z")), "application-date");
  time.dateTime = date;
  const marker = deadlineStatus(date, status, now);
  if (marker) {
    time.dataset.deadlineStatus = marker;
    time.setAttribute("aria-label", `${text[marker]}, ${time.textContent}`);
  }
  return time;
}

function replySummary(reply, text) {
  if (reply.kind === "none") return text.removedReply;
  const kind = text.replyKinds[reply.kind] ?? text.replyKinds.received;
  const stage = text.stages[reply.stage];
  return stage && stage !== kind ? `${kind} · ${stage}` : kind;
}

function taskFields(form, text, nextAction, dueDate) {
  const next = field(form, text.nextAction, element("textarea"));
  next.value = nextAction ?? "";
  next.rows = 2;
  const due = field(form, text.dueDate, element("input"));
  due.type = "date";
  due.min = "0001-01-01";
  due.max = "9999-12-31";
  due.value = dueDate ?? "";
  return {next, due};
}

function historyList(entries, item, ctx, text) {
  const log = element("details", null, "application-history");
  log.append(element("summary", text.history));
  if (ctx.openDocuments) log.append(action(text.documents,
    () => ctx.openDocuments(item.vacancyId), "application-link"));
  if (!entries.length) {
    log.append(element("p", text.noHistory));
    return log;
  }
  const list = element("ol");
  for (const {time, event, version} of entries) {
    const when = new Date(time * 1000).toLocaleString(ctx.lang);
    if (version) {
      const entry = element("li", when + " · ");
      const label = text.sent + " #" + version.id + " · " + text[version.kind];
      entry.append(ctx.openDocuments
        ? action(label, () => ctx.openDocuments(item.vacancyId, version.id), "application-link")
        : element("span", label));
      list.append(entry);
    } else {
      list.append(element("li", [when, text[event.status],
        event.reply && replySummary(event.reply, text), event.reply?.note, event.nextAction || text.noAction,
        event.dueDate ? text.dueDate + " " + event.dueDate : text.noDeadline].filter(Boolean).join(" · ")));
    }
  }
  log.append(list);
  return log;
}

async function showApplications({initialVacancyId, initialHhThread, ...ctx}, text) {
  let hhError;
  let pending;
  let ready = false;
  ctx.registerHhRefresh?.((state, error) => {
    if (ready) return refreshHh(state, error);
    pending = {state, error};
  });
  const loadTasks = () => Promise.all([ctx.invoke("list_applications"), ctx.invoke("tracker_details"),
    ctx.invoke("tracker_vacancies", {id: initialVacancyId ?? null})]);
  const [tasks, sentVersions, knownReplies, initialHh] = await Promise.all([
    loadTasks(), ctx.invoke("sent_versions"), ctx.loadReplies?.(),
    ctx.loadHhState?.().catch(error => { hhError = error; return null; }),
  ]);
  if (!ctx.isCurrent()) return;
  let jobs;
  const replies = new Map((knownReplies ?? []).map(item => [item.vacancyId, item]));
  const view = ctx.applicationView ?? {id: null};
  let hh = initialHh;
  let deadlines, history, available, records;
  function merge([applications, details, choices]) {
    deadlines = new Map(details.deadlines.map(d => [d.vacancyId, d.dueDate]));
    history = applicationHistory(details.events, sentVersions);
    jobs = new Map(choices.items.map(job => [job.id, job]));
    available = choices.available;
    records = trackerRows(applications, jobs, hh?.items ?? []);
  }
  let currentTasks = tasks;
  // A connection started in Settings can finish while the initial cache is
  // loading. Its transaction may include new tracker tasks as well as threads.
  while (pending) {
    hhError = pending.error;
    hh = pending.state ?? hh;
    pending = null;
    currentTasks = await loadTasks();
    if (!ctx.isCurrent()) return;
  }
  merge(currentTasks);
  const initialJob = jobs.get(initialVacancyId);
  if (initialVacancyId != null && !initialJob) throw translate(ctx.lang, "vacancyNotFound");
  const openExisting = initialJob && records.some(item => item.vacancyId === initialVacancyId);
  if (openExisting) view.id = initialVacancyId;
  else if (initialHhThread) view.id = initialHhThread;
  const editor = element("section", null, "card application-editor");
  editor.hidden = true;
  const agenda = element("div", null, "application-agenda");
  const list = element("section", null, "card application-schedule");
  list.setAttribute("aria-label", text.agenda);
  const inspector = element("section", null, "card application-inspector");
  inspector.id = "application-inspector";
  inspector.setAttribute("aria-label", text.applicationDetails);
  agenda.append(list, inspector);
  const tools = trackerHhTools(ctx, refreshHh);
  tools.update(hh, hhError);
  const addButton = action(text.newApplication, () => openForm(addButton), "primary");
  addButton.hidden = !available;
  tools.actions.append(addButton);
  ctx.toolbar.append(tools.actions);
  ctx.content.append(tools.status, tools.error, editor, agenda);
  let refreshId = 0;
  async function refreshHh(state, error) {
    if (!ctx.isCurrent() || !agenda.isConnected) return;
    const request = ++refreshId;
    if (state) {
      try {
        // Sync can also create a local application. Redraw the agenda behind
        // any open editor, leaving every form control and its draft untouched.
        const latest = await loadTasks();
        if (request !== refreshId || !ctx.isCurrent() || !agenda.isConnected) return;
        hh = state;
        merge(latest);
        addButton.hidden = !available;
        renderSchedule(new Date(), !taskEditor?.open);
      } catch (cause) {
        if (request !== refreshId || !ctx.isCurrent() || !agenda.isConnected) return;
        error = cause;
      }
    }
    tools.update(hh, error);
  }
  let lastDay;
  let inspectorDate;
  let inspectorHeading;
  let statusMenu;
  let taskEditor;
  let historyPanel;
  let saving = false;
  const rows = new Map();
  const formatOptions = {day: "numeric", month: "long", timeZone: "UTC"};
  const formatters = {
    short: new Intl.DateTimeFormat(ctx.lang, formatOptions),
    full: new Intl.DateTimeFormat(ctx.lang, {...formatOptions, year: "numeric"}),
  };

  async function openForm(trigger, fixedJob) {
    let choices;
    if (fixedJob) {
      const {id, title, company} = fixedJob;
      choices = {entries: [[String(id), company ? title + " · " + company : title]]};
    } else {
      trigger.disabled = true;
      try {
        choices = await dropdownOptions(ctx.invoke, "vacancy", ctx.lang);
        if (!ctx.isCurrent() || !editor.hidden) return;
        if (!choices.entries.length) {
          addButton.hidden = true;
          return ctx.notice(text.noJobs);
        }
      } catch (error) {
        if (ctx.isCurrent()) ctx.notice(String(error));
        return;
      } finally {
        trigger.disabled = false;
      }
    }
    editor.replaceChildren();
    editor.hidden = false;
    agenda.hidden = true;
    tools.actions.hidden = true;
    function close() {
      editor.replaceChildren();
      editor.hidden = true;
      agenda.hidden = false;
      tools.actions.hidden = false;
      (trigger?.isConnected ? trigger : rows.get(view.id)?.selector ?? addButton)?.focus();
    }
    const form = element("form", null, "workspace-form");
    editor.append(element("h2", text.newApplication), form);
    const vacancy = field(form, text.vacancy, element("select"));
    vacancy.disabled = Boolean(fixedJob);
    const vacancyField = setSelectOptions(vacancy, choices.entries,
      {lang: ctx.lang, source: choices.source, value: choices.entries[0][0], label: text.vacancy});
    const status = field(form, text.status, element("select"));
    const statusField = setSelectOptions(status, applicationStates.map(state => [state, text[state]]),
      {lang: ctx.lang, label: text.status, value: "planned"});
    const {next, due} = taskFields(form, text);
    submitControls(form, text, async () => {
      const vacancyId = Number(vacancy.value);
      await ctx.invoke("save_tracked_application", {
        dueDate: due.value || null,
        item: {vacancyId, status: status.value, nextAction: next.value},
      });
      ctx.onTrackerChange?.();
      if (!ctx.isCurrent()) return;
      view.id = vacancyId;
      ctx.notice(text.applicationSaved);
      await renderWorkspace("applications", {...ctx, applicationView: view, focusApplication: true});
    }, close);
    (fixedJob ? statusField : vacancyField).focus();
  }

  if (initialJob && !openExisting) openForm(addButton, initialJob);

  function showThreads(item) {
    for (const entry of item.threads) inspector.append(threadDetails(ctx, hh, entry));
  }

  // A site-only conversation has no local vacancy to navigate to.
  function jobLinks(item) {
    const job = item.job;
    const local = item.external ? jobs.get(job.vacancyId) : job;
    const openJob = item.external && ctx.openHhVacancy
      ? () => ctx.openHhVacancy(local.id, item.key)
      : ctx.openVacancy && (() => ctx.openVacancy(local.id));
    function link(label, open) {
      if (!local || !open) return element("span", label);
      return action(label, () => {
        view.id = item.key;
        open();
      }, "application-link");
    }
    return {
      title: link(job.title, openJob),
      company: job.company && link(job.company, ctx.openCompany && local?.company
        && (() => ctx.openCompany(local.company))),
    };
  }

  async function saveChange(item, {status, reply, nextAction = item.nextAction, dueDate = deadlines.get(item.vacancyId)}) {
    if (saving) return;
    saving = true;
    agenda.inert = true;
    tools.actions.inert = true;
    agenda.setAttribute("aria-busy", "true");
    const {vacancyId} = item;
    try {
      await ctx.invoke("save_tracked_application", {
        item: {vacancyId, status, nextAction: nextAction ?? ""},
        dueDate: dueDate || null,
        ...(reply && {reply}),
      });
      ctx.onTrackerChange?.();
      if (!ctx.isCurrent() || !agenda.isConnected) return;
      // The write committed. A failed history read must not revert the next edit.
      ++refreshId;
      const saved = records.find(record => record.vacancyId === vacancyId);
      saved.status = status;
      saved.nextAction = (nextAction ?? "").trim();
      if (dueDate) deadlines.set(vacancyId, dueDate);
      else deadlines.delete(vacancyId);
      if (reply?.kind === "none") replies.delete(vacancyId);
      else if (reply) replies.set(vacancyId, reply);
      let message = text.applicationSaved;
      try {
        const details = await ctx.invoke("tracker_details");
        history = applicationHistory(details.events, sentVersions);
      } catch {
        message = text.historyFailed;
      }
      if (!ctx.isCurrent() || !agenda.isConnected) return;
      const expanded = historyPanel.open;
      renderSchedule(new Date(), true);
      historyPanel.open = expanded;
      ctx.notice?.(message);
    } finally {
      saving = false;
      agenda.inert = false;
      tools.actions.inert = false;
      agenda.setAttribute("aria-busy", "false");
      if (ctx.isCurrent() && agenda.isConnected) statusMenu?.trigger.focus({preventScroll: true});
    }
  }

  function renderInspector(item, now) {
    statusMenu?.close();
    statusMenu = taskEditor = historyPanel = null;
    list.inert = addButton.disabled = false;
    const heading = element("div", null, "application-inspector-heading");
    const identity = element("div", null, "application-identity");
    const links = jobLinks(item);
    inspectorHeading = element("h2");
    inspectorHeading.append(links.title);
    inspectorHeading.tabIndex = -1;
    identity.append(inspectorHeading);
    if (links.company) {
      const company = element("p", null, "company");
      company.append(links.company);
      identity.append(company);
    }
    heading.append(identity);
    if (item.external) {
      inspectorDate = null;
      inspector.replaceChildren(heading);
      const entry = item.threads[0];
      const local = jobs.get(entry.vacancyId);
      if (local) {
        const actions = element("div", null, "actions");
        const add = action(text.newApplication, () => openForm(add, local), "primary");
        actions.append(add);
        inspector.append(actions);
      }
      showThreads(item);
      return;
    }
    heading.append(element("span", text[item.status], "application-status"));

    const facts = element("dl", null, "application-facts");
    const reply = replies.get(item.vacancyId);
    if (reply) {
      const response = element("div", null, "application-response");
      response.append(element("dt", text.reply), element("dd", replySummary(reply, text)));
      if (reply.note) response.append(element("dd", reply.note, "application-reply-note"));
      facts.append(response);
    }
    const task = element("div", null, "application-next-action");
    const edit = element("details", null, "application-task");
    taskEditor = edit;
    const summary = element("summary", text.nextAction);
    edit.append(summary);
    const deadline = element("div", null, "application-deadline");
    inspectorDate = element("dd");
    deadline.append(element("dt", text.dueDate), inspectorDate);
    const caption = element("dt");
    caption.append(edit);
    task.append(caption, element("dd", item.nextAction || text.noAction));
    facts.append(task, deadline);
    const entries = history.get(item.vacancyId) ?? [];
    inspector.replaceChildren(heading, facts);
    const errorBox = element("p", "", "workspace-error");
    errorBox.setAttribute("role", "alert");
    const menu = statusDropdown(text, item, reply, async change => {
      errorBox.textContent = "";
      try { await saveChange(item, change); }
      catch (error) {
        if (errorBox.isConnected) errorBox.textContent = String(error);
        else if (ctx.isCurrent()) ctx.notice(String(error));
      }
    });
    statusMenu = menu;
    edit.ontoggle = () => {
      if (!edit.isConnected) return;
      list.inert = addButton.disabled = menu.trigger.disabled = edit.open;
      if (!edit.open) {
        edit.replaceChildren(summary);
        return;
      }
      const form = element("form", null, "workspace-form");
      const {next, due} = taskFields(form, text, item.nextAction, deadlines.get(item.vacancyId));
      const note = reply && field(form, text.note, element("textarea"));
      if (note) {
        note.rows = 2;
        note.maxLength = 2000;
        note.value = reply.note ?? "";
      }
      submitControls(form, text, () => saveChange(item, {
        status: item.status, nextAction: next.value, dueDate: due.value,
        reply: note && note.value.trim() !== (reply.note ?? "")
          ? {kind: reply.kind ?? "received", stage: reply.stage, note: note.value.trim()} : undefined,
      }), () => { edit.open = false; summary.focus(); });
      edit.append(form);
      next.focus();
    };
    if (ctx.openDocuments) {
      const recent = ["resume", "letter"].map(kind => entries.find(entry => entry.version?.kind === kind)?.version)
        .filter(Boolean);
      if (recent.length) {
        const documents = element("section", null, "application-document-links");
        documents.append(element("h3", text.sentDocuments));
        for (const version of recent) {
          documents.append(action(`${text[version.kind]} · #${version.id}`,
            () => ctx.openDocuments(item.vacancyId, version.id), "application-link"));
        }
        inspector.append(documents);
      }
    }
    historyPanel = historyList(entries, item, ctx, text);
    inspector.append(menu.element, errorBox, historyPanel);
    showThreads(item);
    updateInspectorDate(item, now);
  }

  function updateInspectorDate(item, now) {
    const due = deadlines.get(item.vacancyId);
    inspectorDate.replaceChildren(due
      ? agendaDate(due, item.status, now, formatters, text)
      : element("span", text.noDeadline, "application-date"));
  }

  let ordered = [];
  const pagination = createPagination({lang: ctx.lang, label: text.applications,
    onPageChange(index) {
      view.id = ordered[index].key;
      renderSchedule(new Date(), true);
      rows.get(view.id)?.selector.focus();
    }});

  function renderSchedule(now, redraw = false) {
    const focused = [...rows].find(([, row]) => row.controls.includes(document.activeElement));
    const focusIndex = focused?.[1].controls.indexOf(document.activeElement);
    rows.clear();
    if (!records.length) {
      const empty = element("section", null, "empty");
      empty.append(element("h2", text.empty), element("p", available ? text.first : text.noJobs));
      agenda.className = "";
      agenda.replaceChildren(empty);
      return;
    }
    if (!list.isConnected) {
      agenda.className = "application-agenda";
      agenda.replaceChildren(list, inspector);
    }
    const groups = groupApplications(records, deadlines, now);
    ordered = groups.flatMap(([, items]) => items);
    const selected = findTrackerRow(ordered, view.id) ?? ordered[0];
    view.id = selected.key;
    const {start, end} = pagination.update(ordered.length, ordered.indexOf(selected));
    let offset = 0;
    const sections = [];
    for (const [key, group] of groups) {
      const items = group.slice(Math.max(0, start - offset), Math.max(0, end - offset));
      offset += group.length;
      if (!items.length) continue;
      const section = element("section", null, "application-bucket");
      section.dataset.bucket = key;
      const choices = element("ul", null, "application-choices");
      section.append(element("h2", text[key], "application-bucket-heading"), choices);
      for (const item of items) {
        const job = item.job;
        const entry = element("li", null, "application-row");
        const summary = element("span", null, "application-choice-summary");
        const select = () => {
          if (view.id !== item.key) {
            rows.get(view.id)?.selector.setAttribute("aria-pressed", "false");
            view.id = item.key;
            selector.setAttribute("aria-pressed", "true");
            renderInspector(item, new Date());
          }
          if (inspector.offsetLeft === list.offsetLeft) inspectorHeading.focus();
        };
        const label = item.external ? "hh.ru · " + job.status : item.nextAction || text[item.status];
        const selector = action(label, select, "application-choice");
        selector.setAttribute("aria-controls", inspector.id);
        selector.setAttribute("aria-pressed", String(item.key === view.id));
        selector.setAttribute("aria-label", [text.applicationDetails, job.title, job.company, label]
          .filter(Boolean).join(" · "));
        const links = jobLinks(item);
        const identity = element("small");
        identity.append(links.title);
        if (links.company) identity.append(element("span", " · "), links.company);
        summary.append(selector, identity);
        if (!item.external) {
          const reply = replies.get(item.vacancyId);
          if (reply) summary.append(element("small", replySummary(reply, text), "application-reply"));
          for (const thread of item.threads) {
            summary.append(element("small", "hh.ru · " + thread.status, "tracker-hh-label"));
          }
        }
        entry.append(summary);
        const due = deadlines.get(item.vacancyId);
        if (due && item.status !== "closed") entry.append(agendaDate(due, item.status, now, formatters, text));
        choices.append(entry);
        rows.set(item.key, {selector, controls: [selector, links.title, links.company].filter(Boolean)});
      }
      sections.push(section);
    }
    list.replaceChildren(...sections, pagination.element);
    if (!redraw && inspectorDate) updateInspectorDate(selected, now);
    else renderInspector(selected, now);
    const reveal = (openExisting || initialHhThread) && lastDay == null;
    if (reveal && inspector.offsetLeft === list.offsetLeft) {
      inspectorHeading.focus();
    } else if (focused != null || reveal || ctx.focusApplication && lastDay == null) {
      const row = rows.get(focused?.[0] ?? view.id);
      (row?.controls[focusIndex] ?? row?.selector)?.focus({preventScroll: Boolean(focused)});
    }
  }

  updateAgenda = () => {
    if (!ctx.isCurrent() || !agenda.isConnected) return;
    const now = new Date();
    const day = localDay(now);
    if (day !== lastDay) {
      renderSchedule(now);
      lastDay = day;
    }
    const tomorrow = new Date(now);
    tomorrow.setHours(24, 0, 0, 0);
    clearTimeout(deadlineTimer);
    deadlineTimer = setTimeout(updateAgenda, tomorrow - now);
  };
  ready = true;
  refreshApplicationAgenda();
}

export async function renderWorkspace(page, ctx) {
  if (!ctx.isCurrent()) return;
  stopApplicationAgenda();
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
