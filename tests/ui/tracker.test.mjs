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
    delete globalThis.document;
    delete globalThis.Option;
  });
  const content = new Element("main");
  const toolbar = new Element("header");
  content.root = toolbar.root = true;
  const tree = node => [node, ...node.children.flatMap(tree)];
  const find = (predicate, root = content) => tree(root).find(predicate);
  const button = (label, root = content) => find(node => node.tagName === "button" && node.textContent === label, root);
  return {content, toolbar, find, button};
}

test("first application hides the empty state, keeps a failed draft and opens the saved task", async t => {
  const ui = trackerDom(t);
  let applications = [];
  let deadlines = [];
  let failSave = true;
  const calls = [];
  const view = {id: null};
  const expected = new Date();
  const dueDate = [expected.getFullYear(), expected.getMonth() + 1, expected.getDate()]
    .map(n => String(n).padStart(2, "0")).join("-");
  await renderWorkspace("applications", {...ui, lang: "en", isCurrent: () => true, notice() {}, applicationView: view,
    library: {vacancies: [{id: 1, title: "Platform engineer", company: "Example"}]},
    invoke: async (command, args) => {
      if (command === "list_applications") return applications;
      if (command === "tracker_details") return {deadlines, events: []};
      if (command === "sent_versions") return [];
      assert.equal(command, "save_tracked_application");
      calls.push(args);
      if (failSave) throw new Error("Try again");
      applications = [args.item];
      deadlines = [{vacancyId: args.item.vacancyId, dueDate: args.dueDate}];
    }});
  const empty = ui.find(node => node.className === "empty");
  ui.button("Add application", ui.toolbar).onclick();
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
    library: {vacancies: [{id: 1, title: "Data engineer"}, {id: 2, title: "Support engineer"}]},
    openDocuments: (...ids) => opened.push(ids), openVacancy: id => opened.push(id),
    invoke: async command => {
      if (command === "list_applications") return [{vacancyId: 1, status: "planned"},
        {vacancyId: 2, status: "interview", nextAction: "Confirm time"}];
      if (command === "tracker_details") return {deadlines: [{vacancyId: 2, dueDate: "2026-12-11"}], events: []};
      assert.equal(command, "sent_versions");
      return [{id: 31, vacancyId: 2, sentAt: 100, kind: "resume"}];
    }});
  const inspector = ui.find(node => node.id === "application-inspector");
  assert.equal(ui.find(node => node.tagName === "h2", inspector).textContent, "Support engineer");
  ui.button("Résumé · #31", inspector).onclick();
  ui.button("Open vacancy", inspector).onclick();
  assert.deepEqual(opened, [[2, 31], 2]);

  const history = ui.find(node => node.tagName === "details", inspector);
  history.open = true;
  const current = () => ui.find(node => node.attributes["aria-pressed"] === "true");
  current().focus();
  now = new RealDate(2026, 11, 12, 0, 1);
  refreshApplicationAgenda();
  assert.equal(view.id, 2);
  assert.ok(ui.find(node => node.dataset.bucket === "overdue"));
  assert.ok(!ui.find(node => node.dataset.bucket === "today"));
  assert.equal(ui.find(node => node.tagName === "details", inspector), history);
  assert.equal(history.open, true);
  assert.equal(document.activeElement, current());
});
