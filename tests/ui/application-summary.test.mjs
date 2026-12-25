import assert from "node:assert/strict";
import test from "node:test";
import {buildApplicationSummary, renderApplicationSummary} from "../../desktop/components/application-summary.mjs";

const now = new Date(2028, 2, 13, 15);
const time = (day, hour = 10) => new Date(2028, 2, day, hour).getTime() / 1000;
const ids = items => items.map(item => item.vacancyId);
const events = [
  {vacancyId: 1, status: "applied", occurredAt: time(7, 0)},
  {vacancyId: 1, status: "interview", occurredAt: time(9)},
  {vacancyId: 1, status: "interview", occurredAt: time(10)},
  {vacancyId: 2, status: "applied", occurredAt: time(6, 23)},
  {vacancyId: 2, status: "offer", occurredAt: time(12)},
  {vacancyId: 3, status: "applied", occurredAt: time(8)},
  {vacancyId: 3, status: "closed", occurredAt: time(9)},
  {vacancyId: 4, status: "applied", occurredAt: time(13, 16)},
  {vacancyId: 5, status: "applied", occurredAt: time(1)},
  {vacancyId: 6, status: "applied", occurredAt: time(2)},
  {vacancyId: 8, status: "applied", occurredAt: time(3)},
];
const library = {vacancies: [], cases: [], skills: []};
const fixture = {
  applications: [
    {vacancyId: 1, status: "interview", nextAction: "Confirm interviewer"},
    {vacancyId: 2, status: "offer", nextAction: "Read the offer"},
    {vacancyId: 3, status: "closed"},
    {vacancyId: 4, status: "applied"},
    {vacancyId: 5, status: "applied"},
    {vacancyId: 6, status: "closed"},
    {vacancyId: 7, status: "planned", nextAction: "Submit the application"},
    {vacancyId: 8, status: "applied"},
  ],
  tracker: {events, deadlines: [
    {vacancyId: 1, dueDate: "2028-03-22"},
    {vacancyId: 2, dueDate: "2028-03-12"},
    {vacancyId: 6, dueDate: "2028-03-09"},
    {vacancyId: 7, dueDate: "2028-03-19"},
  ]},
  sentVersions: [
    {vacancyId: 1, sentAt: time(7)},
    {vacancyId: 2, sentAt: time(8)},
    {vacancyId: 3, sentAt: time(8, 9)},
    {vacancyId: 3, sentAt: time(10)},
    {vacancyId: 8, sentAt: time(11)},
  ],
  replies: [
    {vacancyId: 3, receivedAt: time(10)},
    {vacancyId: 1, receivedAt: time(11)},
  ],
  vacancies: [1, 2, 3, 4, 5, 6, 7, 8].map(id => ({id, title: `Role ${id}`, company: "Studio",
    source: id === 3 ? "hh.ru" : "www.linkedin.com", sourceKind: "intake"})),
};

test("the weekly cohort uses first local sends, with responses tied to the same applications", () => {
  const summary = buildApplicationSummary(fixture, {now, lang: "en"});
  assert.deepEqual(ids(summary.submitted), [1, 3]);
  assert.equal(summary.start.getDate(), 7);
  assert.equal(summary.start.getHours(), 0);
  assert.deepEqual(ids(summary.responses), [2, 3, 1]);
  assert.equal(summary.responses[2].response.kind, "interview");
  assert.equal(summary.responses[1].response.kind, "recorded");
  assert.deepEqual(summary.sources, [
    {label: "hh.ru", submitted: 1, responded: 1},
    {label: "LinkedIn", submitted: 1, responded: 1},
  ]);
  assert.deepEqual(ids(summary.interviews), [1]);
  assert.deepEqual(ids(summary.nextActions), [2, 7]);
  assert.deepEqual(ids(summary.followUps), [5]);
});

test("without an explicit reply, closing an application does not affect the source response count", () => {
  const summary = buildApplicationSummary({...fixture, replies: []}, {now, lang: "en"});
  assert.deepEqual(ids(summary.responses), [2, 1]);
  assert.equal(summary.sources.find(source => source.label === "hh.ru").responded, 0);
  const lateEntry = buildApplicationSummary({...fixture, replies: [{vacancyId: 1, receivedAt: time(4)}]},
    {now, lang: "en"});
  assert.equal(lateEntry.responses.find(row => row.vacancyId === 1).response.time, time(9));
});

function summaryDom(t) {
  const previousDocument = globalThis.document;
  class Element {
    children = [];
    attributes = {};
    constructor(tag) { this.tag = tag; }
    append(...children) { this.children.push(...children); }
    replaceChildren(...children) { this.children = children; }
    setAttribute(name, value) { this.attributes[name] = value; }
    focus() {}
  }
  globalThis.document = {createElement: tag => new Element(tag)};
  t.after(() => { globalThis.document = previousDocument; });
  const tree = node => [node, ...node.children.flatMap(tree)];
  const content = new Element("section");
  const toolbar = new Element("div");
  return {content, toolbar, library: {...library, vacancyCount: 0}, find: check => tree(content).find(check), all: check => tree(content).filter(check)};
}

test("Home shows an empty collection and weekly summary without writing data", async t => {
  const ui = summaryDom(t);
  const calls = [];
  await renderApplicationSummary({...ui, lang: "en", back: null,
    isCurrent: () => true,
    invoke: async command => {
      calls.push(command);
      return command === "tracker_details" ? {events: [], deadlines: []} : [];
    },
  });
  assert.deepEqual(calls, ["list_applications", "tracker_details", "sent_versions",
    "application_replies", "application_vacancies", "scheduled_sources"]);
  assert.ok(ui.find(node => node.textContent === "No applications were sent in this period."));
  assert.deepEqual(ui.toolbar.children.map(item => item.textContent), ["Home"]);
  assert.ok(ui.find(node => node.tag === "h2" && node.textContent === "Weekly summary"));
  assert.ok(ui.find(node => node.textContent === "No sources configured yet."));
  assert.ok(ui.all(node => node.tag === "progress").every(bar => bar.value === 0 && bar.max > 0));
});

test("recovers a failed load and opens an application directly from the weekly list", async t => {
  const ui = summaryDom(t);
  const RealDate = Date;
  t.mock.property(globalThis, "Date", class extends RealDate {
    constructor(...args) { super(...(args.length ? args : [now])); }
  });
  const opened = [];
  let failed = true;
  await renderApplicationSummary({...ui, lang: "en", back() {}, isCurrent: () => true,
    openVacancy: id => opened.push(["vacancy", id]), openCompany: name => opened.push(["company", name]),
    openInterview: id => opened.push(["interview", id]),
    invoke: async command => {
      if (failed && command === "tracker_details") throw new Error("Try again");
      return {
        list_applications: fixture.applications, tracker_details: fixture.tracker, sent_versions: fixture.sentVersions,
        application_replies: fixture.replies, application_vacancies: fixture.vacancies, scheduled_sources: [],
      }[command];
    },
  });
  assert.match(ui.find(node => node.attributes.role === "alert").textContent, /Try again/);
  failed = false;
  await ui.find(node => node.textContent === "Retry loading summary").onclick();
  assert.ok(ui.find(node => node.textContent === "1 of 1 responded"));
  const title = ui.find(node => node.tag === "button" && node.textContent === "Role 3");
  title.onclick();
  ui.find(node => node.tag === "button" && node.textContent === "Studio").onclick();
  ui.find(node => node.attributes["aria-label"]?.startsWith("Interview · Role 3 ·")).onclick();
  assert.deepEqual(opened, [["vacancy", 3], ["company", "Studio"], ["interview", 3]]);
});

test("Home compares current application statuses and links to collection and source sections", async t => {
  const ui = summaryDom(t);
  const opened = [];
  const data = {
    list_applications: fixture.applications, tracker_details: fixture.tracker, sent_versions: fixture.sentVersions,
    application_replies: fixture.replies, application_vacancies: fixture.vacancies,
    scheduled_sources: [{mode: "active", pending: 3}, {mode: "paused", pending: 2}, {mode: "stopped", pending: 0}],
  };
  await renderApplicationSummary({...ui, lang: "ru", isCurrent: () => true,
    library: {vacancyCount: 50000, vacancies: [], cases: [{}, {}], skills: ["Rust", "SQL", "Go"]},
    openSection: target => opened.push(target), invoke: async command => data[command],
  });
  assert.equal(ui.toolbar.children[0].textContent, "Главная");
  assert.ok(ui.find(item => item.textContent === "Недельная сводка"));
  assert.ok(ui.find(item => item.textContent === "Активных источников — 1 из 3 · В очереди — 5"));
  const totals = ui.find(node => node.className === "home-totals");
  assert.deepEqual(totals.children.map(row => row.children[1].textContent), [new Intl.NumberFormat("ru").format(50000), "2", "3"]);
  assert.deepEqual(ui.all(node => node.tag === "progress").map(bar => [bar.value, bar.max]),
    [[1, 8], [3, 8], [1, 8], [1, 8], [2, 8]]);
  for (const label of ["Вакансии", "Кейсы", "К откликам", "Поиск по расписанию"]) {
    ui.find(node => node.tag === "button" && node.textContent === label).onclick();
  }
  assert.deepEqual(opened, ["vacancies", "experience", "applications", "scheduled-search"]);
});

test("a source error does not hide weekly statistics and can be retried", async t => {
  const ui = summaryDom(t);
  let failed = true;
  await renderApplicationSummary({...ui, lang: "en", isCurrent: () => true,
    invoke: async command => {
      if (command === "scheduled_sources") {
        if (failed) throw new Error("Source data unavailable");
        return [{mode: "active", pending: 2}];
      }
      return command === "tracker_details" ? {events: [], deadlines: []} : [];
    },
  });
  assert.match(ui.find(node => node.attributes.role === "alert").textContent, /Source data unavailable/);
  assert.ok(ui.find(node => node.textContent === "No applications were sent in this period."));
  failed = false;
  await ui.find(node => node.textContent === "Retry loading sources").onclick();
  assert.ok(ui.find(node => node.textContent === "Active sources — 1 of 1 · Queued — 2"));
  assert.equal(ui.find(node => node.attributes.role === "alert"), undefined);
});

test("Home updates queued jobs without reloading the weekly summary or overwriting newer results", async t => {
  const ui = summaryDom(t);
  let refresh, pending = 0;
  const calls = [];
  await renderApplicationSummary({...ui, lang: "en", isCurrent: () => true,
    onSourcesReady: update => { refresh = update; },
    invoke: async command => {
      calls.push(command);
      if (command === "scheduled_sources") return [{mode: "active", pending}];
      return command === "tracker_details" ? {events: [], deadlines: []} : [];
    },
  });
  const weekly = ui.find(node => node.textContent === "Weekly summary");
  pending = 4;
  await refresh();
  assert.equal(calls.length, 7);
  assert.equal(calls.at(-1), "scheduled_sources");
  assert.ok(ui.find(node => node.textContent === "Active sources — 1 of 1 · Queued — 4"));
  assert.equal(ui.find(node => node.textContent === "Weekly summary"), weekly);
});
