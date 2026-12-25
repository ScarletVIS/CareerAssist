import {vacancyContext} from "./vacancy-navigation.mjs";
import {vacancySource} from "./vacancy-cards.mjs";
import {deadlineStatus} from "./workspace.mjs";

const weekDays = 7;

function dateAtOffset(now, offset) {
  const date = new Date(now);
  date.setHours(0, 0, 0, 0);
  date.setDate(date.getDate() + offset);
  return date;
}

function dayKey(date) {
  const pad = value => String(value).padStart(2, "0");
  return `${String(date.getFullYear()).padStart(4, "0")}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
}

function recordFirst(history, vacancyId, time, kind, lastTime) {
  if (!Number.isSafeInteger(time) || time < 0 || time > lastTime) return;
  const first = history.get(vacancyId);
  if (!first || time < first.time) history.set(vacancyId, {time, kind});
}

export function buildApplicationSummary({applications, tracker, sentVersions, replies, vacancies},
  {now = new Date(), lang = "ru"} = {}) {
  const start = dateAtOffset(now, 1 - weekDays);
  const today = dateAtOffset(now, 0);
  const first = start.getTime() / 1000;
  const last = Math.floor(now.getTime() / 1000);
  const todayKey = dayKey(today);
  const nextWeek = dayKey(dateAtOffset(now, weekDays - 1));
  const jobs = new Map(vacancies.map(item => [item.id, item]));
  const deadlines = new Map(tracker.deadlines.map(item => [item.vacancyId, item.dueDate]));
  const outbound = new Map();
  const lastSentDocument = new Map();
  const responseCandidates = new Map();
  for (const event of tracker.events) {
    if (event.status === "applied") recordFirst(outbound, event.vacancyId, event.occurredAt, "applied", last);
  }
  for (const version of sentVersions) {
    recordFirst(outbound, version.vacancyId, version.sentAt, "document", last);
    if (Number.isSafeInteger(version.sentAt) && version.sentAt >= 0 && version.sentAt <= last
      && version.sentAt > (lastSentDocument.get(version.vacancyId) ?? -1)) {
      lastSentDocument.set(version.vacancyId, version.sentAt);
    }
  }
  function recordResponse(vacancyId, time, kind) {
    const submission = outbound.get(vacancyId);
    if (!submission || time >= submission.time) recordFirst(responseCandidates, vacancyId, time, kind, last);
  }
  for (const {vacancyId, receivedAt} of replies) recordResponse(vacancyId, receivedAt, "recorded");
  for (const event of tracker.events) {
    if (event.status === "interview" || event.status === "offer") {
      recordResponse(event.vacancyId, event.occurredAt, event.status);
    }
  }

  const submitted = [];
  const responses = [];
  const interviews = [];
  const nextActions = [];
  const followUps = [];
  const sources = new Map();
  const followUpDay = dayKey(dateAtOffset(now, -weekDays));

  for (const item of applications) {
    const job = jobs.get(item.vacancyId);
    if (!job) continue;
    const due = deadlines.get(item.vacancyId);
    const submission = outbound.get(item.vacancyId);
    const response = responseCandidates.get(item.vacancyId);
    const lastSent = lastSentDocument.get(item.vacancyId) ?? submission?.time;
    const row = {...item, job, due, submission, response, lastSent};
    if (submission?.time >= first) {
      submitted.push(row);
      const {key, label} = vacancySource(job, lang);
      if (!sources.has(key)) sources.set(key, {label, submitted: 0, responded: 0});
      const source = sources.get(key);
      source.submitted++;
      if (response) source.responded++;
    }
    if (response?.time >= first) responses.push(row);
    if (item.status === "closed") continue;
    if (item.status === "interview") interviews.push(row);
    else if (due && due <= nextWeek) nextActions.push(row);
    else if (item.status === "applied" && !due && !response && lastSent != null
      && dayKey(new Date(lastSent * 1000)) <= followUpDay) {
      followUps.push(row);
    }
  }

  const sortDeadlines = (a, b) => (a.due ?? "9999-12-31").localeCompare(b.due ?? "9999-12-31");
  const compareSources = new Intl.Collator(lang);
  return {
    start, today, todayKey, submitted,
    responses: responses.sort((a, b) => b.response.time - a.response.time),
    interviews: interviews.sort(sortDeadlines),
    nextActions: nextActions.sort(sortDeadlines),
    followUps: followUps.sort((a, b) => a.lastSent - b.lastSent),
    sources: [...sources.values()].sort((a, b) => b.submitted - a.submitted || compareSources.compare(a.label, b.label)),
  };
}

function element(tag, value, className) {
  const node = document.createElement(tag);
  if (value != null) node.textContent = value;
  if (className) node.className = className;
  return node;
}

function button(label, run, className) {
  const node = element("button", label, className);
  node.type = "button";
  node.onclick = run;
  return node;
}

function loadSources(invoke) {
  return invoke("scheduled_sources").then(rows => ({rows}), error => ({error}));
}

function renderOverview(context, {applications, schedules}, tr) {
  const {library, openSection, lang} = context;
  const number = new Intl.NumberFormat(lang);
  const link = (label, target) => button(label, () => openSection(target), "application-summary-link");
  const overview = element("div", null, "application-summary-columns home-overview");
  const collection = element("section", null, "card application-summary-card");
  collection.append(element("h2", tr("Коллекция", "Collection")));
  const totals = element("dl", null, "home-totals");
  for (const [label, count, target] of [
    [tr("Вакансии", "Vacancies"), library.vacancyCount, "vacancies"],
    [tr("Кейсы", "Cases"), library.cases.length, "experience"],
    [tr("Навыки в базе", "Skills in the library"), library.skills.length],
  ]) {
    const item = element("div");
    const term = element("dt");
    if (target) term.append(link(label, target));
    else term.textContent = label;
    item.append(term, element("dd", number.format(count)));
    totals.append(item);
  }
  const sources = element("div", null, "home-sources");
  const links = element("div", null, "home-heading");
  links.append(link(tr("Поиск по расписанию", "Scheduled search"), "scheduled-search"));
  sources.append(links);
  const sourceStatus = element("div");
  sources.append(sourceStatus);
  let request = 0;
  async function refreshSources() {
    const serial = ++request;
    const next = await loadSources(context.invoke);
    if (context.isCurrent() && serial === request) showSources(next);
  }
  function showSources(result) {
    if ("error" in result) {
      const error = element("p", String(result.error), "workspace-error");
      error.setAttribute("role", "alert");
      sourceStatus.replaceChildren(error, button(tr("Повторить загрузку", "Retry loading sources"), refreshSources));
      return;
    }
    const active = number.format(result.rows.filter(item => item.mode === "active").length);
    const total = number.format(result.rows.length);
    const pending = number.format(result.rows.reduce((sum, item) => sum + item.pending, 0));
    const text = result.rows.length
      ? tr(`Активных источников — ${active} из ${total} · В очереди — ${pending}`,
        `Active sources — ${active} of ${total} · Queued — ${pending}`)
      : tr("Источники ещё не настроены.", "No sources configured yet.");
    sourceStatus.replaceChildren(element("p", text, "application-summary-note"));
  }
  showSources(schedules);
  context.onSourcesReady?.(refreshSources);
  collection.append(totals, sources);

  const tracker = element("section", null, "card application-summary-card");
  const heading = element("div", null, "home-heading");
  heading.append(element("h2", tr("Отклики", "Applications") + " · " + number.format(applications.length)),
    link(tr("К откликам", "View applications"), "applications"));
  tracker.append(heading);
  const breakdown = element("dl", null, "home-breakdown");
  for (const [status, label] of [
    ["planned", tr("Запланированы", "Planned")], ["applied", tr("Отправлены", "Applied")],
    ["interview", tr("Собеседование", "Interview")], ["offer", tr("Оффер", "Offer")],
    ["closed", tr("Закрыты", "Closed")],
  ]) {
    const count = applications.filter(item => item.status === status).length;
    const row = element("div");
    const value = element("dd");
    const bar = element("progress");
    bar.max = applications.length || 1;
    bar.value = count;
    bar.setAttribute("aria-hidden", "true");
    value.append(bar, element("span", number.format(count)));
    row.append(element("dt", label), value);
    breakdown.append(row);
  }
  tracker.append(breakdown);
  overview.append(collection, tracker);
  return overview;
}

export async function renderApplicationSummary(context) {
  const {content, toolbar, lang, invoke, isCurrent, openInterview} = context;
  const tr = (ru, en) => lang === "en" ? en : ru;
  const title = element("h1", tr("Главная", "Home"));
  toolbar.replaceChildren(title);
  const status = element("p", tr("Загружаем сводку…", "Loading summary…"));
  status.setAttribute("role", "status");
  if (!context.background) content.replaceChildren(status);
  let snapshot;
  try {
    snapshot = await Promise.all([
      invoke("list_applications"), invoke("tracker_details"), invoke("sent_versions"),
      invoke("application_replies"), invoke("application_vacancies"),
      loadSources(invoke),
    ]);
  } catch (error) {
    if (!isCurrent()) return;
    status.className = "workspace-error";
    status.setAttribute("role", "alert");
    status.textContent = String(error);
    content.replaceChildren(status);
    content.append(button(tr("Повторить загрузку", "Retry loading summary"), () => renderApplicationSummary({...context, background: false})));
    return;
  }
  if (!isCurrent()) return;
  const [applications, tracker, sentVersions, replies, vacancies, schedules] = snapshot;
  const now = new Date();
  const summary = buildApplicationSummary({applications, tracker, sentVersions, replies, vacancies}, {now, lang});
  const calendar = new Intl.DateTimeFormat(lang, {day: "numeric", month: "long", year: "numeric", timeZone: "UTC"});
  const local = new Intl.DateTimeFormat(lang, {day: "numeric", month: "short"});
  const horizon = element("p", calendar.formatRange(
    new Date(dayKey(summary.start) + "T12:00:00Z"), new Date(summary.todayKey + "T12:00:00Z"),
  ), "application-summary-period");
  const stats = element("dl", null, "application-summary-stats");
  for (const [label, count] of [
    [tr("Откликов отправлено", "Applications sent"), summary.submitted.length],
    [tr("Откликов с первым ответом", "First responses"), summary.responses.length],
    [tr("Активных собеседований", "Active interviews"), summary.interviews.length],
  ]) {
    const stat = element("div");
    stat.append(element("dt", label), element("dd", String(count)));
    stats.append(stat);
  }

  function dated(row) {
    const marker = deadlineStatus(row.due, row.status, now);
    if (!row.due) return tr("Без даты следующего действия", "No date for the next action");
    const date = calendar.format(new Date(row.due + "T12:00:00Z"));
    if (marker === "today") return tr(`Сегодня · ${date}`, `Today · ${date}`);
    if (marker === "overdue") return tr(`Просрочено · ${date}`, `Overdue · ${date}`);
    return tr(`Срок следующего действия · ${date}`, `Next action due · ${date}`);
  }

  function taskMeta(row) {
    return [row.nextAction, dated(row)].filter(Boolean).join(" · ");
  }

  function responseMeta({response, job}) {
    const type = {
      interview: tr("Собеседование", "Interview"),
      offer: tr("Оффер", "Offer"),
      recorded: tr("Ответ отмечен", "Response recorded"),
    }[response.kind];
    return [type, local.format(new Date(response.time * 1000)), vacancySource(job, lang).label].join(" · ");
  }

  function block(heading, rows, empty, meta, hint) {
    const card = element("section", null, "card application-summary-card");
    card.append(element("h3", heading));
    if (hint) card.append(element("p", hint, "application-summary-note"));
    if (!rows.length) {
      card.append(element("p", empty, "application-summary-note"));
      return card;
    }
    const list = element("ul", null, "application-summary-list");
    for (const row of rows) {
      const item = element("li");
      const open = button(meta(row), () => openInterview(row.vacancyId), "application-summary-interview");
      open.setAttribute("aria-label", [tr("Собеседование", "Interview"), row.job.title, open.textContent].join(" · "));
      item.append(vacancyContext({...row.job, id: row.vacancyId}, context), open);
      list.append(item);
    }
    card.append(list);
    return card;
  }

  function sourceBlock() {
    const card = element("section", null, "card application-summary-card");
    card.append(element("h3", tr("По источникам", "By source")));
    card.append(element("p", tr("Отклики, впервые отправленные за этот период, и их ответы к сегодняшнему дню.",
      "First-time applications sent in this period and responses recorded to date."), "application-summary-note"));
    if (!summary.sources.length) {
      card.append(element("p", tr("За период нет отправленных откликов.", "No applications were sent in this period."),
        "application-summary-note"));
      return card;
    }
    const list = element("dl", null, "application-summary-sources");
    const plural = new Intl.PluralRules(lang);
    for (const {label, submitted, responded} of summary.sources) {
      const count = lang === "en"
        ? `${responded} of ${submitted} responded`
        : `${responded} ${{one: "ответ", few: "ответа", many: "ответов", other: "ответа"}[plural.select(responded)]} из ${submitted} ${plural.select(submitted) === "one" ? "отклика" : "откликов"}`;
      const row = element("div");
      row.append(element("dt", label), element("dd", count));
      list.append(row);
    }
    card.append(list);
    return card;
  }

  const activity = element("div", null, "application-summary-columns");
  activity.append(
    block(tr("Где ответили", "Responses"), summary.responses,
      tr("За период нет записанных ответов.", "No responses were recorded in this period."), responseMeta,
      tr("Считается первый отмеченный ответ, переход к собеседованию или оффер.",
        "Counts the first marked reply, interview, or offer.")),
    sourceBlock(),
    block(tr("Собеседования", "Interviews"), summary.interviews,
      tr("Активных собеседований пока нет.", "There are no active interviews."), taskMeta),
    block(tr("Ближайшие действия", "Next actions"), summary.nextActions,
      tr("На ближайшие семь дней ничего не запланировано.", "Nothing is scheduled for the next seven days."), taskMeta),
    block(tr("Можно уточнить статус", "Consider following up"), summary.followUps,
      tr("Подходящих откликов пока нет.", "There are no applications to follow up on."),
      row => tr(`Последняя отправка · ${local.format(new Date(row.lastSent * 1000))}`,
        `Last sent · ${local.format(new Date(row.lastSent * 1000))}`),
      tr("После последней отправки прошло семь календарных дней. Ответ и срок следующего действия ещё не отмечены.",
        "The last send was at least seven calendar days ago. There is no recorded reply or next due date.")),
  );
  const view = element("div", null, "application-summary");
  const overview = renderOverview(context, {applications, schedules}, tr);
  const week = element("div", null, "home-heading home-week");
  week.append(element("h2", tr("Недельная сводка", "Weekly summary")), horizon);
  view.append(overview, week, stats, activity);
  content.replaceChildren(view);
}
