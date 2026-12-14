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

export async function renderApplicationSummary(context) {
  const {content, toolbar, lang, invoke, isCurrent, back, backLabel, openApplication} = context;
  const tr = (ru, en) => lang === "en" ? en : ru;
  const title = element("h1", tr("Недельная сводка", "Weekly summary"));
  toolbar.replaceChildren(title);
  if (back) toolbar.append(button(backLabel ?? tr("К откликам", "Back to applications"), back, "section-back"));
  const status = element("p", tr("Загружаем сводку…", "Loading summary…"));
  status.setAttribute("role", "status");
  content.replaceChildren(status);
  let snapshot;
  try {
    snapshot = await Promise.all([
      invoke("list_applications"), invoke("tracker_details"), invoke("sent_versions"),
      invoke("application_replies"), invoke("vacancy_cards"),
    ]);
  } catch (error) {
    if (!isCurrent()) return;
    status.className = "workspace-error";
    status.setAttribute("role", "alert");
    status.textContent = String(error);
    content.append(button(tr("Повторить загрузку", "Retry loading summary"), () => renderApplicationSummary(context)));
    return;
  }
  if (!isCurrent()) return;
  const [applications, tracker, sentVersions, replies, vacancies] = snapshot;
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
    card.append(element("h2", heading));
    if (hint) card.append(element("p", hint, "application-summary-note"));
    if (!rows.length) {
      card.append(element("p", empty, "application-summary-note"));
      return card;
    }
    const list = element("ul", null, "application-summary-list");
    for (const row of rows) {
      const item = element("li");
      const label = [row.job.title, row.job.company].filter(Boolean).join(" · ");
      const open = button(label, () => openApplication(row.vacancyId), "application-summary-link");
      item.append(open, element("small", meta(row)));
      list.append(item);
    }
    card.append(list);
    return card;
  }

  function sourceBlock() {
    const card = element("section", null, "card application-summary-card");
    card.append(element("h2", tr("По источникам", "By source")));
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
  view.append(horizon, stats, activity);
  content.replaceChildren(view);
}
