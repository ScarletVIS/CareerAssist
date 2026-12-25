import test from "node:test";
import assert from "node:assert/strict";
import {applicationHistory, deadlineStatus, groupApplications, refreshApplicationAgenda,
  renderWorkspace, stopApplicationAgenda} from "../../desktop/components/workspace.mjs";

test("deadline badges follow the local calendar across leap day and midnight", () => {
  const evening = new Date(2028, 1, 29, 23, 59);
  assert.equal(deadlineStatus("2028-02-29", "applied", evening), "today");
  assert.equal(deadlineStatus("2028-02-28", "planned", evening), "overdue");
  assert.equal(deadlineStatus("2028-03-01", "interview", evening), null);
  assert.equal(deadlineStatus("2028-02-29", "interview", new Date(2028, 2, 1)), "overdue");
  assert.equal(deadlineStatus("2028-02-29", "closed", evening), null);
  assert.equal(deadlineStatus(null, "offer", evening), null);
});

test("history links the sent version even when the application status stayed the same", () => {
  const update = {vacancyId: 1, occurredAt: 10, status: "applied"};
  const resume = {id: 42, vacancyId: 1, sentAt: 10, kind: "resume"};
  const letter = {id: 47, vacancyId: 1, sentAt: 30, kind: "letter"};
  const other = {id: 43, vacancyId: 2, sentAt: 20, kind: "resume"};
  const history = applicationHistory([update], [resume, other, letter]);
  assert.deepEqual(history.get(1), [
    {time: 30, version: letter}, {time: 10, version: resume}, {time: 10, event: update},
  ]);
  assert.deepEqual(history.get(2), [{time: 20, version: other}]);
});

test("agenda sorts dated actions and still includes undated and closed applications", () => {
  const now = new Date(2026, 11, 11, 23, 30);
  const applications = [
    {vacancyId: 1, status: "applied"}, {vacancyId: 2, status: "planned"},
    {vacancyId: 3, status: "interview"}, {vacancyId: 4, status: "closed"},
    {vacancyId: 5, status: "applied"}, {vacancyId: 6, status: "offer"},
  ];
  const deadlines = new Map([[1, "2026-12-19"], [2, "2026-12-12"], [3, "2026-12-11"],
    [4, "2026-12-06"], [5, "2026-12-10"]]);
  const groups = day => groupApplications(applications, deadlines, day)
    .map(([key, items]) => [key, items.map(item => item.vacancyId)]);
  assert.deepEqual(groups(now), [["overdue", [5]], ["today", [3]], ["upcoming", [2, 1]],
    ["noDeadline", [6]], ["closedApplications", [4]]]);
  assert.deepEqual(groups(new Date(2026, 11, 12)), [["overdue", [5, 3]], ["today", [2]],
    ["upcoming", [1]], ["noDeadline", [6]], ["closedApplications", [4]]]);
});

function trackerDom(t) {
  class Element {
    children = [];
    attributes = {};
    dataset = {};
    offsetLeft = 0;
    style = {};
    contains(child) { return child === this || this.children.some(item => item.contains(child)); }
    getBoundingClientRect() { return {top: 410, bottom: 450}; }
    constructor(tagName) { this.tagName = tagName; }
    append(...children) {
      for (const child of children) child.parentElement = this;
      this.children.push(...children);
    }
    replaceChildren(...children) {
      for (const child of this.children) child.parentElement = undefined;
      this.children = [];
      this.append(...children);
    }
    get isConnected() { return this.root || Boolean(this.parentElement?.isConnected); }
    setAttribute(key, value) { this.attributes[key] = value; }
    add(option) {
      if (!this.children.length) this.value = option.value;
      this.append(option);
    }
    focus() { document.activeElement = this; }
  }
  globalThis.window = {innerHeight: 780};
  globalThis.document = {createElement: tag => new Element(tag)};
  globalThis.Option = class Option extends Element {
    constructor(label, value) {
      super("option");
      this.textContent = label;
      this.value = value;
    }
  };
  t.mock.method(globalThis, "setTimeout", () => 0);
  t.after(() => {
    stopApplicationAgenda();
    delete globalThis.window;
    delete globalThis.document;
    delete globalThis.Option;
  });
  const content = new Element("main");
  const toolbar = new Element("header");
  content.root = toolbar.root = true;
  const tree = node => [node, ...node.children.flatMap(tree)];
  const find = (predicate, root = content) => tree(root).find(predicate);
  const button = (label, root = content) => find(node => node.tagName === "button" && node.textContent === label, root);
  return {content, toolbar, find, button, tree};
}

test("first application hides the empty state, keeps a failed draft and opens the saved task", async t => {
  const ui = trackerDom(t);
  let applications = [];
  let deadlines = [];
  let failSave = true;
  let vacancyRequests = 0;
  const calls = [];
  const view = {id: null};
  const expected = new Date();
  const dueDate = [expected.getFullYear(), expected.getMonth() + 1, expected.getDate()]
    .map(n => String(n).padStart(2, "0")).join("-");
  await renderWorkspace("applications", {...ui, lang: "en", isCurrent: () => true, notice() {}, applicationView: view,
    invoke: async (command, args) => {
      if (command === "list_applications") return applications;
      if (command === "tracker_vacancies") return {items: applications.length ? [{id:1, title:"Platform engineer", company:"Example"}] : [], available:!applications.length};
      if (command === "dropdown_options") {
        vacancyRequests++;
        assert.deepEqual(args, {kind:"vacancy", lang:"en", query:"", before:null, selected:null});
        return {items:[{value:"1", label:"Platform engineer · Example"}], more:false};
      }
      if (command === "tracker_details") return {deadlines, events: []};
      if (command === "sent_versions") return [];
      assert.equal(command, "save_tracked_application");
      calls.push(args);
      if (failSave) throw new Error("Try again");
      applications = [args.item];
      deadlines = [{vacancyId: args.item.vacancyId, dueDate: args.dueDate}];
    }});
  const empty = ui.find(node => node.className === "empty");
  assert.equal(vacancyRequests, 0);
  await ui.button("Add application", ui.toolbar).onclick();
  assert.equal(vacancyRequests, 1);
  assert.equal(empty.parentElement.hidden, true);
  const form = ui.find(node => node.tagName === "form");
  const next = ui.find(node => node.tagName === "textarea", form);
  const due = ui.find(node => node.type === "date", form);
  next.value = "Confirm the interview details";
  due.value = dueDate;
  await form.onsubmit({preventDefault() {}});
  assert.equal(next.value, "Confirm the interview details");
  assert.equal(ui.find(node => node.attributes.role === "alert", form).textContent, "Error: Try again");
  failSave = false;
  await form.onsubmit({preventDefault() {}});

  assert.deepEqual(calls.at(-1), {dueDate, item: {vacancyId: 1, status: "planned", nextAction: next.value}});
  assert.equal(view.id, 1);
  assert.equal(document.activeElement.attributes["aria-pressed"], "true");
  assert.ok(ui.find(node => node.dataset.bucket === "today"));
  assert.ok(ui.find(node => node.tagName === "dd" && node.textContent === next.value));
});

test("opening the tracker from a vacancy targets only that job, including the first application", async t => {
  const ui = trackerDom(t);
  const view = {id: null};
  const applications = [];
  const ctx = {...ui, lang: "ru", isCurrent: () => true, notice() {}, applicationView: view,
    library: {vacancies: [{id: 9, title: "Engineer"}, {id: 7, title: "Engineer", company: "Example"}]},
    invoke: async (command, args) => {
      if (command === "list_applications") return applications;
      if (command === "tracker_vacancies") return {items:ctx.library.vacancies, available:true};
      if (command === "tracker_details") return {deadlines: [], events: []};
      if (command === "sent_versions") return [];
      assert.equal(command, "save_tracked_application");
      applications.push(args.item);
    }};
  const open = initialVacancyId => renderWorkspace("applications", {...ctx, initialVacancyId});
  const field = name => ui.find(node => node.attributes["aria-label"] === name);
  await open(7);
  assert.equal(field("Вакансия").value, "7");
  assert.equal(field("Вакансия").disabled, true);
  assert.equal(document.activeElement, field("Статус"));
  assert.equal(field("Статус").value, "planned");
  ui.button("Отмена").onclick();
  assert.deepEqual(applications, []);
  assert.equal(ui.find(node => node.className === "empty").parentElement.hidden, false);

  applications.push({vacancyId: 9, status: "applied"});
  await open(7);
  field("Следующее действие").value = "Проверить условия";
  await ui.find(node => node.tagName === "form").onsubmit({preventDefault() {}});
  assert.deepEqual(applications[1], {vacancyId: 7, status: "planned", nextAction: "Проверить условия"});
  assert.equal(view.id, 7);
  view.id = 9;
  await open(7);
  assert.equal(view.id, 7);
  const inspector = ui.find(node => node.id === "application-inspector");
  assert.equal(document.activeElement, ui.find(node => node.tagName === "h2", inspector));
  assert.ok(ui.find(node => node.textContent === "Example", inspector));
  assert.equal(ui.find(node => node.tagName === "form"), undefined);
  assert.ok(ui.find(node => node.tagName === "dd" && node.textContent === "Проверить условия"));
  assert.equal(applications.length, 2);
  await open(404);
  assert.equal(ui.find(node => node.attributes.role === "alert").textContent, "Вакансия не найдена.");
  assert.equal(ui.find(node => node.tagName === "form"), undefined);
});

test("agenda keeps its selected inspector, open history and keyboard focus after midnight", async t => {
  const ui = trackerDom(t);
  const RealDate = Date;
  let now = new RealDate(2026, 11, 11, 23, 59);
  t.mock.property(globalThis, "Date", class extends RealDate {
    constructor(...args) { super(...(args.length ? args : [now])); }
  });
  const opened = [];
  const view = {id: 2};
  await renderWorkspace("applications", {...ui, lang: "en", isCurrent: () => true, applicationView: view,
    openDocuments: (...ids) => opened.push(ids), openVacancy: id => opened.push(id),
    invoke: async command => {
      if (command === "tracker_vacancies") return {items:[{id:1,title:"Data engineer"},{id:2,title:"Support engineer"}], available:false};
      if (command === "list_applications") return [{vacancyId: 1, status: "planned"},
        {vacancyId: 2, status: "interview", nextAction: "Confirm time"}];
      if (command === "tracker_details") return {deadlines: [{vacancyId: 2, dueDate: "2026-12-11"}], events: []};
      assert.equal(command, "sent_versions");
      return [{id: 31, vacancyId: 2, sentAt: 100, kind: "resume"}];
    }});
  const inspector = ui.find(node => node.id === "application-inspector");
  assert.equal(ui.button("Support engineer", inspector).parentElement.tagName, "h2");
  ui.button("Résumé · #31", inspector).onclick();
  ui.button("Support engineer", inspector).onclick();
  assert.deepEqual(opened, [[2, 31], 2]);

  const history = ui.find(node => node.className === "application-history", inspector);
  history.open = true;
  const current = () => ui.find(node => node.attributes["aria-pressed"] === "true");
  current().focus();
  now = new RealDate(2026, 11, 12, 0, 1);
  refreshApplicationAgenda();
  assert.equal(view.id, 2);
  assert.ok(ui.find(node => node.dataset.bucket === "overdue"));
  assert.ok(!ui.find(node => node.dataset.bucket === "today"));
  assert.equal(ui.find(node => node.className === "application-history", inspector), history);
  assert.equal(history.open, true);
  assert.equal(document.activeElement, current());
});

function observation(id, vacancyId = null) {
  return {externalId: "topic:" + id, vacancyId, hhVacancyId: String(1000 + id), title: "Remote " + id,
    company: "Company " + id, status: "Invitation", history: [{observedAt: 100, status: "Invitation"}],
    messages: [{id: "12", author: "HR", text: "Hi " + id, time: "11:10"}]};
}

function setupTracker(t, items, options = {}) {
  const ui = trackerDom(t);
  const calls = [];
  const tasks = [];
  const state = {connected: true, readMessages: true, items, partial: true, lastSync: 100};
  const applicationView = {id: null};
  let refresh;
  const ctx = {...ui, lang: "en", isCurrent: () => true, applicationView,
    library: {vacancies: [{id: 1, title: "Local engineer", company: "Example"}]},
    loadHhState: async () => state, syncHh: async () => state,
    openHhVacancy: (...args) => calls.push(args),
    registerHhRefresh: listener => { refresh = listener; },
    invoke: async (command, args) => {
      if (command === "list_applications") return tasks;
      if (command === "tracker_vacancies") return {items:ctx.library.vacancies, available:true};
      if (command === "tracker_details") return {deadlines: [], events: []};
      if (command === "sent_versions") return [];
      calls.push([command, args]);
    }, ...options};
  return {...ui, ctx, calls, tasks, state, view: applicationView, refresh: (...args) => refresh(...args),
    show: () => renderWorkspace("applications", ctx),
    choices: () => ui.tree(ui.content).filter(node => node.className === "application-choice"),
    contentWith: text => ui.find(node => node.textContent === text)};
}

test("rows select details, with independent job and company links and one status menu", async t => {
  const opened = [];
  const ui = setupTracker(t, [observation(8)], {
    library: {vacancies: [{id: 1, title: "Engineer"}, {id: 2, title: "Designer", company: "Example"}]},
    openVacancy: id => opened.push(["job", id]),
    openCompany: name => opened.push(["company", name]),
    openInterview: id => opened.push(["interview", id]),
    openDocuments: id => opened.push(["documents", id]),
  });
  ui.tasks.push({vacancyId: 1, status: "applied"}, {vacancyId: 2, status: "applied", nextAction: "Confirm time"});
  await ui.show();
  const second = ui.choices()[1];
  assert.equal(second.tagName, "button");
  assert.match(second.attributes["aria-label"], /Application details.*Designer.*Confirm time/);
  assert.equal(ui.button("…"), undefined);
  second.onclick();
  assert.deepEqual(opened, []);
  const inspector = ui.find(node => node.id === "application-inspector");
  assert.equal(ui.view.id, 2);
  const row = ui.choices()[1].parentElement.parentElement;
  assert.equal(second.attributes["aria-pressed"], "true");
  for (const area of [row, inspector]) {
    ui.button("Designer", area).onclick();
    ui.button("Example", area).onclick();
    assert.deepEqual(opened.splice(0), [["job", 2], ["company", "Example"]]);
  }
  for (const button of ui.tree(ui.content).filter(node => node.tagName === "button")) {
    assert.ok(!ui.tree(button).slice(1).some(node => node.tagName === "button"));
  }
  for (const label of ["Interview", "Edit application", "Edit reply", "Record employer reply"]) {
    assert.equal(ui.button(label, inspector), undefined);
  }
  assert.ok(ui.button("Change status", inspector));
  ui.button("Documents", ui.find(node => node.className === "application-history", inspector)).onclick();
  ui.choices()[0].onclick();
  assert.equal(ui.view.id, 1);
  assert.equal(second.attributes["aria-pressed"], "false");
  assert.ok(ui.button("Engineer", inspector));
  ui.choices()[2].onclick();
  assert.equal(ui.view.id, "topic:8");
  assert.ok(ui.contentWith("Hi 8"));
  assert.deepEqual(opened, [["documents", 2]]);
});

test("tracker attaches each matching conversation to one local task and preserves its manual status", async t => {
  const ui = setupTracker(t, [observation(4, 1), observation(5, 1), observation(6)]);
  ui.tasks.push({vacancyId: 1, status: "offer", nextAction: "Read contract"});
  await ui.show();
  assert.equal(ui.choices().length, 2);
  assert.equal(ui.view.id, 1);
  for (const label of ["Offer", "Read contract", "Hi 4", "Hi 5", "HR · 11:10", "hh.ru status history", "Conversation"]) {
    assert.ok(ui.contentWith(label), label);
  }
  assert.ok(!ui.contentWith("Hi 6"));
  await ui.button("View job on hh.ru").onclick();
  assert.deepEqual(ui.calls, [["browser_open_hh", {vacancyId: "1004"}]]);
  ui.choices()[1].onclick();
  assert.equal(ui.view.id, "topic:6");
  assert.ok(ui.contentWith("Hi 6"));
  assert.ok(!ui.contentWith("Hi 4"));
  assert.ok(!ui.button("Change status"));
  assert.equal(ui.button("Manage hh.ru", ui.toolbar), undefined);
  assert.ok(!ui.button("Refresh hh.ru", ui.toolbar).hidden);
});

test("tracker shows site-only entries without a local vacancy and returns to the requested conversation", async t => {
  const entries = Array.from({length: 24}, (_, i) => observation(i, i === 22 ? 1 : null));
  const ui = setupTracker(t, entries, {initialHhThread: "topic:22"});
  await ui.show();
  assert.equal(ui.view.id, "topic:22");
  assert.equal(ui.choices().length, 4);
  assert.ok(ui.contentWith("Hi 22"));
  ui.button("Remote 22").onclick();
  assert.deepEqual(ui.calls.at(-1), [1, "topic:22"]);
  ui.button("Previous").onclick();
  assert.equal(ui.view.id, "topic:0");
  assert.ok(ui.contentWith("Hi 0"));
  assert.ok(!ui.button("Remote 0"));
  assert.equal(ui.choices().length, 20);
  ui.button("Next").onclick();
  assert.equal(ui.view.id, "topic:20");
});

test("sync updates an existing tracker in place without losing a draft or duplicating an imported task", async t => {
  const ui = setupTracker(t, [observation(1, 1)], {initialHhThread: "topic:1"});
  await ui.show();
  ui.button("Add application").onclick();
  const next = ui.find(node => node.tagName === "textarea");
  next.value = "Draft stays here";
  ui.tasks.push({vacancyId: 1, status: "applied"});
  const invite = {...ui.state.items[0], status: "Interview"};
  await ui.refresh({...ui.state, items: [observation(2), invite]});
  assert.equal(ui.find(node => node.tagName === "textarea"), next);
  assert.equal(next.value, "Draft stays here");
  ui.button("Cancel").onclick();
  assert.equal(ui.view.id, 1);
  assert.equal(ui.choices().length, 2);
  assert.ok(ui.button("Change status"));
  assert.ok(ui.contentWith("hh.ru · Interview"));
  assert.ok(ui.contentWith("Hi 1"));
  openTask(ui);
  const edit = ui.find(node => node.tagName === "textarea");
  edit.value = "Call tomorrow";
  await ui.refresh({...ui.state, items: [invite]});
  assert.equal(ui.find(node => node.tagName === "textarea").value, "Call tomorrow");
  assert.equal(ui.choices().length, 1);
});

test("tracker reloads the cache on failed manual sync, retaining the selection and any prior messages", async t => {
  const ui = setupTracker(t, [observation(1), observation(2)], {syncHh: async () => {
    ui.state.needsLogin = true;
    ui.state.readMessages = false;
    throw new Error("Session expired");
  }});
  await ui.show();
  ui.choices()[1].onclick();
  const refresh = ui.button("Refresh hh.ru", ui.toolbar);
  await refresh.onclick();
  assert.ok(refresh.hidden);
  assert.equal(ui.view.id, "topic:2");
  assert.ok(ui.contentWith("Hi 2"));
  assert.ok(ui.contentWith("New message downloads are off in hh.ru settings."));
  assert.ok(ui.contentWith("Session expired"));
  assert.ok(ui.find(node => node.textContent?.includes("Sign in to hh.ru again")));
});

test("the disconnected tracker only offers adding an application in either language", async t => {
  const ui = setupTracker(t, [], {loadHhState: async () => ({connected:false, items:[]})});
  for (const [lang, add] of [["ru", "Добавить отклик"], ["en", "Add application"]]) {
    ui.ctx.lang = lang;
    ui.toolbar.replaceChildren();
    await ui.show();
    const buttons = ui.tree(ui.toolbar).filter(node => node.tagName === "button" && !node.hidden);
    assert.deepEqual(buttons.map(node => node.textContent), [add]);
  }
});

test("local tasks stay usable when hh.ru cannot load or has been disconnected", async t => {
  const ui = setupTracker(t, [], {loadHhState: async () => { throw new Error("Unavailable"); }});
  ui.tasks.push({vacancyId: 1, status: "interview"});
  await ui.show();
  assert.ok(ui.contentWith("Unavailable"));
  assert.ok(ui.button("Change status"));
  await ui.refresh({connected: false, items: []});
  assert.equal(ui.button("Connect hh.ru", ui.toolbar), undefined);
  assert.ok(ui.button("Refresh hh.ru", ui.toolbar).hidden);
  assert.equal(ui.choices().length, 1);
  assert.ok(ui.contentWith("Interview"));
});

test("a connection completed during tracker loading wins over the older state and reloads local tasks", async t => {
  let finishInitial;
  const initial = new Promise(resolve => { finishInitial = resolve; });
  const ui = setupTracker(t, [], {loadHhState: () => initial});
  const invoke = ui.ctx.invoke;
  let reads = 0;
  ui.ctx.invoke = async command => {
    if (command === "list_applications") {
      reads++;
      return ui.tasks.slice();
    }
    return invoke(command);
  };
  const showing = ui.show();
  ui.tasks.push({vacancyId: 1, status: "applied"});
  ui.refresh({...ui.state, items: [observation(2, 1)]});
  finishInitial({connected: false, items: []});
  await showing;
  assert.equal(reads, 2);
  assert.equal(ui.choices().length, 1);
  assert.equal(ui.view.id, 1);
  assert.ok(ui.button("Change status"));
  assert.ok(ui.contentWith("Hi 2"));
  assert.ok(!ui.button("Refresh hh.ru", ui.toolbar).hidden);
});

test("selection follows a unique vacancy fallback promoted to a topic on sync and return from a vacancy", async t => {
  const fallback = {...observation(2), externalId: "vacancy:1002"};
  const ui = setupTracker(t, [observation(1), fallback]);
  await ui.show();
  ui.choices()[1].onclick();
  assert.equal(ui.view.id, "vacancy:1002");
  ui.state.items = [observation(1), observation(2)];
  await ui.refresh(ui.state);
  assert.equal(ui.view.id, "topic:2");
  assert.ok(ui.contentWith("Hi 2"));
  ui.tasks.push({vacancyId: 1, status: "applied"});
  ui.ctx.initialHhThread = fallback.externalId;
  await ui.show();
  assert.equal(ui.view.id, "topic:2");
  assert.ok(ui.contentWith("Hi 2"));
  ui.state.items.push({...observation(3), hhVacancyId: "1002"});
  await ui.show();
  assert.equal(ui.view.id, 1);
  assert.ok(!ui.contentWith("Hi 2") && !ui.contentWith("Hi 3"));
  ui.state.items = [observation(1), observation(2, 1)];
  await ui.show();
  assert.equal(ui.view.id, 1);
  assert.ok(ui.contentWith("Hi 2"));
});

function openTask(ui) {
  const details = ui.find(node => node.className === "application-task");
  details.open = true;
  details.ontoggle();
}

test("a status change preserves the task, deadline and note, updates the list and shows errors in place", async t => {
  const events = [];
  let replies = [{vacancyId: 1, receivedAt: 42, kind: "received", note: "Позвонить"}];
  const ui = setupTracker(t, [], {lang: "ru", loadReplies: async () => replies});
  ui.tasks.push({vacancyId: 1, status: "planned", nextAction: "Написать HR"});
  const invoke = ui.ctx.invoke;
  let fail = true;
  ui.ctx.invoke = async (command, args) => {
    if (command === "tracker_details") return {events, deadlines: [{vacancyId: 1, dueDate: "2030-01-03"}]};
    if (command !== "save_tracked_application") return invoke(command, args);
    if (fail) throw new Error("Busy");
    const {item, dueDate, reply} = args;
    events.push({...item, dueDate, reply, occurredAt: 50});
    if (reply) replies = reply.kind === "none" ? [] : [{vacancyId: 1, receivedAt: 42, ...reply}];
    ui.tasks[0] = item;
  };
  await ui.show();
  const inspector = ui.find(node => node.id === "application-inspector");
  const choose = async label => {
    ui.button("Сменить статус").onclick();
    assert.equal(ui.button("Сменить статус").attributes["aria-expanded"], "true");
    await ui.button(label).onclick();
    assert.equal(ui.button("Сменить статус").attributes["aria-expanded"], "false");
    assert.equal(ui.find(node => node.id === "application-inspector"), inspector);
    assert.equal(ui.find(node => node.tagName === "form"), undefined);
    assert.equal(ui.view.id, 1);
  };
  ui.find(node => node.className === "application-history").open = true;
  await choose("Техническое интервью");
  assert.ok(ui.contentWith("Error: Busy"));
  assert.ok(ui.contentWith("Запланирован"));
  assert.equal(events.length, 0);
  fail = false;
  await choose("Техническое интервью");
  assert.deepEqual(events, [{vacancyId: 1, status: "interview", nextAction: "Написать HR",
    dueDate: "2030-01-03", occurredAt: 50,
    reply: {kind: "invitation", stage: "technical", note: "Позвонить"}}]);
  assert.ok(ui.find(node => node.className === "application-history").open);
  const summary = "Приглашение на собеседование · Техническое интервью";
  assert.equal(ui.tree(ui.content).filter(node => node.textContent === summary).length, 2);
  assert.ok(ui.find(node => node.tagName === "li" && node.textContent?.includes(summary + " · Позвонить")));
  await choose("Уточняющий вопрос");
  assert.deepEqual(events.at(-1).reply, {kind: "question", stage: "technical", note: "Позвонить"});
  await choose("HR-скрининг");
  assert.deepEqual(events.at(-1).reply, {kind: "question", stage: "hr", note: "Позвонить"});
  await choose("Техническое интервью");
  await choose("Отказ");
  assert.deepEqual(events.at(-1).reply, {kind: "rejection", stage: "technical", note: "Позвонить"});
  assert.equal(events.at(-1).status, "closed");
  assert.ok(ui.find(node => node.dataset.bucket === "closedApplications"));
  ui.button("Сменить статус").onclick();
  assert.equal(ui.button("Отказ").attributes["aria-current"], "true");
  assert.equal(ui.button("Техническое интервью").attributes["aria-current"], undefined);
  ui.button("Сменить статус").onclick();
  await choose("Отправлен");
  assert.equal(events.at(-1).reply, undefined);
  assert.equal(events.at(-1).status, "applied");
  assert.ok(ui.contentWith("Отказ · Техническое интервью"));
  await choose("Снять отметку об ответе");
  assert.deepEqual(events.at(-1).reply, {kind: "none"});
  assert.ok(!ui.contentWith("Отказ · Техническое интервью"));
  assert.ok(ui.find(node => node.tagName === "li" && node.textContent?.includes("Отметка об ответе снята")));
});

test("the status dropdown closes on Escape or focus loss and ignores repeated clicks while saving", async t => {
  const ui = setupTracker(t, []);
  ui.tasks.push({vacancyId: 1, status: "planned"});
  await ui.show();
  const trigger = ui.button("Change status");
  const menu = trigger.parentElement;
  const press = key => menu.onkeydown({key, preventDefault() {}});
  press("ArrowDown");
  assert.equal(document.activeElement, ui.button("Planned", menu));
  press("ArrowDown");
  assert.equal(document.activeElement, ui.button("Applied"));
  press("Escape");
  assert.equal(document.activeElement, trigger);
  assert.equal(trigger.attributes["aria-expanded"], "false");
  trigger.onclick();
  menu.onfocusout({relatedTarget: ui.choices()[0]});
  assert.equal(trigger.attributes["aria-expanded"], "false");
  assert.deepEqual(ui.calls, []);
  trigger.onclick();
  const close = ui.button("Closed");
  await Promise.all([close.onclick(), close.onclick()]);
  assert.deepEqual(ui.calls, [["save_tracked_application", {
    item: {vacancyId: 1, status: "closed", nextAction: ""}, dueDate: null,
  }]]);
});

test("inline changes to task, deadline and comment preserve status and reply classification", async t => {
  const ui = setupTracker(t, [], {loadReplies: async () => [{vacancyId: 1, receivedAt: 42, kind: "question"}]});
  ui.tasks.push({vacancyId: 1, status: "planned"});
  await ui.show();
  openTask(ui);
  const field = label => ui.find(node => node.attributes["aria-label"] === label);
  field("Comment").value = "Await confirmation";
  field("Next action").value = "Check email";
  field("Next action due").value = "2030-05-04";
  await ui.find(node => node.tagName === "form").onsubmit({preventDefault() {}});
  assert.deepEqual(ui.calls, [["save_tracked_application", {
    item: {vacancyId: 1, status: "planned", nextAction: "Check email"}, dueDate: "2030-05-04",
    reply: {kind: "question", stage: undefined, note: "Await confirmation"},
  }]]);
});

test("a failed history refresh keeps the committed status for the next edit", async t => {
  const notices = [];
  const ui = setupTracker(t, [], {notice: message => notices.push(message)});
  ui.tasks.push({vacancyId: 1, status: "planned"});
  const invoke = ui.ctx.invoke;
  let reads = 0;
  ui.ctx.invoke = async (command, args) => {
    if (command === "tracker_details" && ++reads === 2) throw new Error("Busy");
    return invoke(command, args);
  };
  await ui.show();
  ui.button("Change status").onclick();
  await ui.button("Applied").onclick();
  assert.match(notices[0], /saved.*history/i);
  assert.ok(ui.contentWith("Applied"));
  openTask(ui);
  assert.equal(ui.find(node => node.className === "card application-schedule").inert, true);
  ui.find(node => node.attributes["aria-label"] === "Next action").value = "Write";
  await ui.find(node => node.tagName === "form").onsubmit({preventDefault() {}});
  assert.equal(ui.calls.at(-1)[1].item.status, "applied");
  assert.equal(ui.find(node => node.className === "card application-schedule").inert, false);
});
