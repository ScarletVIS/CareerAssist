import assert from "node:assert/strict";
import test from "node:test";
import {editVacancyDetails, formatVacancyPay, renderFit} from "../../desktop/components/fit.mjs";
import {createVacancyRemoval, vacancyCards, vacancyList, vacancyHeading, vacancyDetail, vacancySource, vacancySkillKey} from "../../desktop/components/vacancy-cards.mjs";
import {createVacancyAddMenu, createVacancyCollection} from "../../desktop/components/vacancy-collection.mjs";

class Element extends EventTarget {
  children = [];
  attributes = {};
  classList = {add: value => { this.className += ` ${value}`; }};
  style = {setProperty() {}};
  constructor(tag) { super(); this.tagName = tag; }
  append(...nodes) {
    nodes = nodes.map(node => typeof node === "string" ? Object.assign(new Element("#text"), {textContent: node}) : node);
    for (const node of nodes) node.parentElement = this;
    this.children.push(...nodes);
  }
  after(node) {
    node.parentElement = this.parentElement;
    this.parentElement.children.splice(this.parentElement.children.indexOf(this) + 1, 0, node);
  }
  remove() { this.parentElement.children.splice(this.parentElement.children.indexOf(this), 1); }
  add(option) { this.append(option); }
  replaceChildren(...nodes) { this.children = []; this.append(...nodes); }
  createTHead() { const head = new Element("thead"); this.append(head); return head; }
  createTBody() { const body = new Element("tbody"); this.append(body); return body; }
  insertRow() { const row = new Element("tr"); this.append(row); return row; }
  focus() { document.activeElement = this; }
  showModal() { this.open = true; }
  close() { this.open = false; }
  setAttribute(name, value) { this.attributes[name] = value; }
  getAttribute(name) { return this.attributes[name]; }
  hasAttribute(name) { return Object.hasOwn(this.attributes, name); }
  querySelector(tag) { return this.descendants().find(el => el.tagName === tag); }
  removeAttribute(name) { delete this.attributes[name]; }
  before(node) {
    node.parentElement = this.parentElement;
    this.parentElement.children.splice(this.parentElement.children.indexOf(this), 0, node);
  }
  descendants() { return this.children.flatMap(node => [node, ...node.descendants()]); }
  contains(node) { return this === node || this.descendants().includes(node); }
}

test("the add menu offers manual, pasted and file imports without jobAssist settings", t => {
  globalThis.document = Object.assign(new EventTarget(), {createElement: tag => new Element(tag)});
  t.after(() => { delete globalThis.document; });
  const actions = [];
  const {element, close} = createVacancyAddMenu({lang:"en",
    add: () => actions.push("manual"), paste: () => actions.push("paste"),
    importFile: () => actions.push("file")});
  const [trigger, options] = element.children;
  assert.equal(trigger.textContent, "Add vacancy");
  assert.equal(options.hidden, true);

  trigger.onclick();
  assert.equal(trigger.attributes["aria-expanded"], "true");
  assert.equal(options.hidden, false);
  const escape = Object.assign(new Event("keydown", {cancelable:true}), {key:"Escape"});
  document.dispatchEvent(escape);
  assert.equal(escape.defaultPrevented, true);
  assert.equal(options.hidden, true);
  assert.equal(document.activeElement, trigger);

  trigger.onclick();
  document.dispatchEvent(new Event("pointerdown"));
  assert.equal(trigger.attributes["aria-expanded"], "false");

  for (const option of options.children) {
    trigger.onclick();
    option.onclick();
    assert.equal(options.hidden, true);
  }
  assert.deepEqual(actions, ["manual", "paste", "file"]);

  trigger.onclick();
  close();
  assert.equal(options.hidden, true);
  const afterClose = Object.assign(new Event("keydown", {cancelable:true}), {key:"Escape"});
  document.dispatchEvent(afterClose);
  assert.equal(afterClose.defaultPrevented, false);
});

test("vacancy removal requires confirmation and can be retried after failure", async () => {
  globalThis.document = {createElement: tag => new Element(tag)};
  const calls = [];
  let deleted = 0;
  try {
    const {trigger, dialog} = createVacancyRemoval({item: {id: 37, title: "Backend developer"}, lang: "en",
      async invoke(...args) {
        calls.push(args);
        if (calls.length === 1) throw new Error("Database unavailable");
      },
      onDeleted: () => deleted++});
    const [cancel, confirm] = dialog.children.at(-1).children;
    const error = dialog.children.find(node => node.attributes.role === "alert");
    trigger.onclick();
    assert.equal(document.activeElement, cancel);
    cancel.onclick();
    assert.deepEqual(calls, []);
    assert.equal(dialog.open, false);

    trigger.onclick();
    await confirm.onclick();
    assert.deepEqual(calls, [["delete_vacancy", {id: 37}]]);
    assert.match(error.textContent, /Database unavailable/);
    assert.equal(dialog.open, true);
    assert.equal(deleted, 0);

    const pending = confirm.onclick();
    await confirm.onclick();
    await pending;
    assert.equal(calls.length, 2);
    assert.equal(dialog.open, false);
    assert.equal(deleted, 1);
  } finally {
    delete globalThis.document;
  }
});

test("vacancy pay distinguishes a range, one bound, and an exact amount", () => {
  assert.equal(formatVacancyPay({salaryMin: 150000, salary: 230000, currency: "USD", period: "year"}, "en"), "150,000–230,000 USD / year");
  assert.equal(formatVacancyPay({salaryMin: 100, currency: "USD"}, "en"), "from 100 USD");
  assert.equal(formatVacancyPay({salary: 100}, "en"), "up to 100");
  assert.equal(formatVacancyPay({salaryMin: 100, salary: 100}, "en"), "100");
  assert.equal(formatVacancyPay({salary: null}, "en"), "");
});

test("card previews highlight matched skills, cap tags, show zero and omit unavailable terms", () => {
  const items = [
    {id: 1, title: "Rust engineer", company: "Example", skills: Array.from({length: 12}, (_, i) => `Skill ${i + 1}`),
      location: "Krasnoyarsk", workFormat: "remote", employmentType: "partTime", description: "Develop desktop tools", source: "example.org",
      score: 0, matchedSkills: ["Skill 3"], coveredSkills: 1, requiredSkills: 12},
    {id: 2, title: "Engineer", skills: [], score: null}
  ];
  const visits = [];
  globalThis.document = {createElement: tag => new Element(tag)};
  try {
    const grid = vacancyCards(items, {lang: "en", open: id => visits.push(id)});
    const [populated, empty] = grid.children;
    const nodes = populated.descendants();
    const copy = nodes.map(node => node.textContent);
    for (const value of ["Rust engineer", "Example", "Krasnoyarsk", "Remote", "Part-time",
      "example.org", "Develop desktop tools", "0/100", "+2"]) assert.ok(copy.includes(value), value);
    assert.equal(nodes.filter(node => node.className === "vacancy-skill-chip").length, 10);
    assert.ok(!copy.includes("Skill 11"));
    const marked = nodes.filter(node => Object.hasOwn(node.attributes, "data-matched"));
    assert.equal(marked.length, 1);
    assert.equal(marked[0].attributes["aria-label"], "Skill 3, in profile or experience");
    assert.ok(!empty.descendants().some(node => ["—", "Unspecified", "Company unspecified"].includes(node.textContent)));
    const buttons = nodes.filter(node => node.tagName === "button");
    assert.equal(buttons.length, 1);
    assert.equal(buttons[0].textContent, "Rust engineer");
    buttons[0].onclick();
    assert.deepEqual(visits, [1]);
  } finally {
    delete globalThis.document;
  }
});

// Fixtures select the matching records. The UI only receives one page and filter choices.
function pageServer(items) {
  const server = {matches: items, requests: [], invoke(command, {request, kind, lang, selected}) {
    if (command === "dropdown_options") {
      const labels = new Map();
      for (const item of items) {
        if (kind === "source") {
          const {key, label} = vacancySource(item, lang);
          labels.set(key, label);
        } else for (const name of kind === "company" ? [item.company || ""] : item.skills ?? []) {
          const key = vacancySkillKey(name);
          if (key && !labels.has(key)) labels.set(key, name.trim().replace(/\s+/gu, " "));
        }
      }
      const rows = [...labels].sort((a,b) => a[1].localeCompare(b[1], lang)).map(([value,label]) => ({value,label}));
      const pinned = rows.slice(20).find(item => item.value === selected);
      return {items:rows.slice(0, pinned ? 19 : 20), selected:pinned, more:rows.length > 20, before:"next"};
    }
    assert.equal(command, "vacancy_page");
    server.requests.push(request);
    const {matches} = server;
    const index = matches.findIndex(row => row.id === request.focusId);
    const start = Math.floor((index >= 0 ? index : Math.min(request.start, Math.max(0, matches.length - 1))) / 20) * 20;
    const options = request.includeOptions ? {formats: items.map(row => row.workFormat)} : null;
    return {items: matches.slice(start, start + 20), total: items.length, filtered: matches.length, start, options};
  }};
  return server;
}

test("both views share search and filters, preserve the selected skill, and open the same vacancy", async () => {
  const items = [
    {id: 10, title: "Platform engineer", company: "Example", skills: ["Rust", "C++"], matchedSkills: ["Rust"],
      source:"t.me", workFormat:"remote", workLocation:"currentLocation", score: 63},
    {id: 11, title: "Data engineer", company: "Example", skills: ["SQL"], source:"hh.ru", workFormat:"hybrid", workLocation:"relocationRequired", score: 85},
    {id: 12, title: "Office engineer", company: "Local", skills: ["Rust"], sourceKind:"manual", workFormat:"office", workLocation:"unknown"},
  ];
  const filters = {query:"", company:"", source:"", format:"", workLocation:"", skill:"", scoreAbove:"", archive:""};
  const modes = [], visits = [];
  let root;
  globalThis.document = {createElement: tag => new Element(tag),
    getElementById: id => root.descendants().find(node => node.id === id)};
  globalThis.Option = class extends Element {
    constructor(label, value) { super("option"); this.textContent = label; this.value = value; }
  };
  try {
    const server = pageServer(items);
    const view = createVacancyCollection({lang:"en", layout:"list", filters, invoke: server.invoke, open: id => visits.push(id),
      onLayoutChange: mode => modes.push(mode)});
    root = view.element;
    const byText = (tag, label) => root.descendants().find(node => node.tagName === tag && node.textContent === label);
    const field = label => byText("label", label).children.at(-1);
    const table = () => root.descendants().find(node => node.tagName === "table");
    const change = async (label, value, matches = [items[0]]) => {
      server.matches = matches;
      const input = field(label);
      input.value = value;
      await input.onchange();
    };
    await view.reload();
    assert.ok(table());
    assert.deepEqual(field("Source").children.map(node => node.textContent), ["All sources", "hh.ru", "Local entry", "Telegram"]);
    assert.deepEqual(field("Company").children.map(node => node.textContent), ["All companies", "Example", "Local"]);
    await change("Company", "example", items.slice(0, 2));
    assert.equal(byText("button", "Office engineer"), undefined);
    assert.ok(byText("button", "Data engineer"));
    await change("Location eligibility", "relocationRequired", [items[1]]);
    assert.ok(byText("button", "Data engineer"));
    assert.ok(byText("small", "Relocation required"));
    assert.equal(byText("button", "Platform engineer"), undefined);
    await change("Location eligibility", "unknown", []);
    assert.ok(byText("h2", "No matching vacancies"));
    await change("Company", "", [items[2]]);
    assert.ok(byText("button", "Office engineer"));
    assert.equal(byText("button", "Data engineer"), undefined);
    await change("Location eligibility", "currentLocation");
    await change("Source", "telegram");
    await change("Company", "example");
    await change("Work format", "remote");
    await change("Profile fit", "75", []);
    assert.ok(byText("h2", "No matching vacancies"));
    await change("Profile fit", "50");
    const search = field("Search");
    search.value = "EXAMPLE  C＋＋";
    await search.oninput();
    const rust = () => root.descendants().find(node => node.attributes["data-skill"] === "Rust");
    await rust().onclick();
    assert.deepEqual(server.requests.at(-1), {
      start: 0, includeOptions: false, focusId: null,
      filters: {query: "example c++", company: "example", source: "telegram", format: "remote",
        workLocation: "currentLocation", skill: "rust", scoreAbove: "50", archive: ""},
    });
    assert.equal(field("Skill").value, "rust");
    assert.deepEqual(visits, []);
    assert.equal(rust().attributes["aria-pressed"], "true");
    assert.ok(byText("p", "1 of 3 vacancies"));
    const calls = server.requests.length;
    byText("button", "Cards").onclick();
    assert.equal(server.requests.length, calls);
    assert.equal(table(), undefined);
    assert.deepEqual(modes, ["cards"]);
    assert.equal(byText("button", "Cards").attributes["aria-pressed"], "true");
    assert.equal(search.value, "EXAMPLE  C＋＋");
    assert.equal(field("Source").value, "telegram");
    assert.equal(field("Company").value, "example");
    assert.equal(field("Work format").value, "remote");
    assert.equal(field("Location eligibility").value, "currentLocation");
    assert.equal(field("Profile fit").value, "50");
    assert.ok(byText("span", "Can work from your location"));
    assert.equal(rust().attributes["aria-pressed"], "true");
    rust().focus();
    server.matches = [items[0], {...items[0], id:14, title:"New platform vacancy"}];
    await view.reload();
    assert.equal(server.requests.at(-1).focusId, 10);
    assert.equal(document.activeElement, rust());
    byText("button", "Platform engineer").onclick();
    assert.deepEqual(visits, [10]);
    await view.reload(10);
    assert.equal(document.activeElement, byText("button", "Platform engineer"));
    server.matches = [];
    await view.reload();
    assert.equal(field("Location eligibility").value, "currentLocation");
    assert.ok(byText("h2", "No matching vacancies"));
    await view.reload();

    search.value = "DOES NOT EXIST";
    await search.oninput();
    assert.ok(byText("h2", "No matching vacancies"));
    server.matches = items;
    await byText("button", "Clear filters").onclick();
    assert.deepEqual(filters, {query:"", company:"", source:"", format:"", workLocation:"", skill:"", scoreAbove:"", archive:""});
    assert.equal(field("Profile fit").value, "");
    assert.equal(document.activeElement, search);
    assert.equal(root.descendants().filter(node => node.tagName === "article").length, 3);
    byText("button", "List").onclick();
    assert.ok(table());
    assert.deepEqual(modes, ["cards", "list"]);
  } finally {
    delete globalThis.document;
    delete globalThis.Option;
  }
});

test("clicking a skill in a large collection focuses its visible filter and company choices normalize spaces and case", async t => {
  globalThis.document = {createElement: tag => new Element(tag)};
  t.after(() => { delete globalThis.document; });
  const filters = {query:"", company:"", skill:""};
  const server = pageServer(Array.from({length:80}, (_, i) => ({
    id:i+1, title:"Job " + i, company:i % 2 ? " Acme   Co " : "ACME CO", skills:["Skill " + i],
  })));
  const view = createVacancyCollection({lang:"en", layout:"cards", filters, invoke: server.invoke, open() {}});
  await view.reload();
  const find = predicate => view.element.descendants().find(predicate);
  const company = find(n => n.textContent === "Company" && n.tagName === "label").children.at(-1);
  assert.deepEqual(company.children.map(n => n.textContent), ["All companies", "ACME CO"]);
  await find(n => n.attributes["data-skill"] === "Skill 0").onclick();
  assert.equal(filters.skill, "skill 0");
  assert.equal(document.activeElement.attributes.role, "combobox");
  assert.equal(document.activeElement.value, "Skill 0");
  assert.equal(document.activeElement.hidden, undefined);
});

test("profile fit filters send the strict thresholds and display unscored vacancies by default", async t => {
  globalThis.document = {createElement: tag => new Element(tag)};
  globalThis.Option = class extends Element {
    constructor(label, value) { super("option"); this.textContent = label; this.value = value; }
  };
  t.after(() => { delete globalThis.document; delete globalThis.Option; });
  const items = [null, 0, 50, 51, 75, 76].map((score, id) => ({id, score, title: `Score ${score}`, skills: []}));
  const server = pageServer(items);
  const view = createVacancyCollection({lang: "ru", layout: "list", filters: {query: "", scoreAbove: ""}, open() {}, invoke: server.invoke});
  await view.reload();
  const nodes = () => view.element.descendants();
  const fit = nodes().find(node => node.tagName === "label" && node.textContent === "Соответствие").children.at(-1);
  const results = () => nodes().filter(node => node.className === "vacancy-open").map(node => node.textContent);
  assert.deepEqual(Object.fromEntries(fit.children.map(option => [option.value, option.textContent])),
    {"": "Не важно", "50": "Больше 50", "75": "Больше 75"});
  assert.equal(results().length, 6);
  fit.value = "50";
  server.matches = items.slice(3);
  await fit.onchange();
  assert.equal(server.requests.at(-1).filters.scoreAbove, "50");
  assert.deepEqual(results(), ["Score 51", "Score 75", "Score 76"]);
  fit.value = "75";
  server.matches = items.slice(5);
  await fit.onchange();
  assert.equal(server.requests.at(-1).filters.scoreAbove, "75");
  assert.deepEqual(results(), ["Score 76"]);
  fit.value = "";
  server.matches = items;
  await fit.onchange();
  assert.equal(server.requests.at(-1).filters.scoreAbove, "");
  assert.equal(results().length, 6);
});

test("vacancy pagination searches all pages and restores the opened vacancy", async t => {
  const items = Array.from({length: 44}, (_, index) => {
    const id = index + 1;
    return {id, title: `Role ${id}`, company: id <= 20 ? "Other" : "Target", skills: [id === 44 ? "Zig" : "Rust"]};
  });
  const filters = {query: "", source: "", format: "", workLocation: "", skill: "", scoreAbove: ""};
  const viewState = {start: 0};
  const visited = [];
  let root;
  globalThis.document = {createElement: tag => new Element(tag),
    getElementById: id => root.descendants().find(node => node.id === id)};
  globalThis.Option = class extends Element {
    constructor(label, value) { super("option"); this.textContent = label; this.value = value; }
  };
  t.after(() => { delete globalThis.document; delete globalThis.Option; });

  let server;
  async function openCollection(layout, vacancies = items, returnFocusId) {
    server = pageServer(vacancies);
    const view = createVacancyCollection({
      lang: "en", layout, filters, viewState, invoke: server.invoke, open: id => visited.push(id), onLayoutChange: () => {},
    });
    root = view.element;
    await view.reload(returnFocusId);
  }
  const byText = (tag, label) => root.descendants().find(node => node.tagName === tag && node.textContent === label);
  const vacancies = () => root.descendants().filter(node => node.className === "vacancy-open");
  const pager = () => root.descendants().find(node => node.tagName === "nav");
  const pageChoice = () => pager().descendants().find(node => node.tagName === "select");
  const jump = value => {
    const choice = pageChoice();
    choice.value = value;
    return choice.onchange();
  };
  const next = () => byText("button", "Next").onclick();

  await openCollection("list");
  assert.equal(vacancies().length, 20);
  assert.equal(vacancies()[0].textContent, "Role 1");
  assert.ok(byText("span", "Page 1 of 3"));
  assert.equal(pageChoice().attributes["aria-label"], "Go to page");
  assert.deepEqual(pageChoice().children.map(option => option.value), ["1", "2", "3"]);
  assert.equal(byText("button", "First").disabled, true);
  assert.equal(byText("button", "Previous").disabled, true);
  await next();
  assert.equal(vacancies()[0].textContent, "Role 21");
  assert.equal(document.activeElement.attributes["aria-label"], "Vacancy results");
  byText("button", "Cards").onclick();
  assert.equal(vacancies()[0].textContent, "Role 21");
  assert.ok(byText("span", "Page 2 of 3"));
  assert.equal(pageChoice().value, "2");

  await byText("button", "Last").onclick();
  assert.equal(vacancies()[0].textContent, "Role 41");
  assert.equal(pageChoice().value, "3");
  assert.equal(byText("button", "Next").disabled, true);
  assert.equal(byText("button", "Last").disabled, true);
  await byText("button", "Previous").onclick();
  assert.equal(vacancies()[0].textContent, "Role 21");
  await byText("button", "First").onclick();
  assert.equal(vacancies()[0].textContent, "Role 1");
  await jump("3");
  assert.equal(vacancies()[0].textContent, "Role 41");
  assert.equal(document.activeElement.attributes["aria-label"], "Vacancy results");

  const search = byText("label", "Search").children[0];
  search.value = "Target";
  server.matches = items.slice(20);
  await search.oninput();
  assert.equal(server.requests.at(-1).start, 0);
  assert.equal(server.requests.at(-1).filters.query, "target");
  assert.ok(byText("span", "Page 1 of 2"));
  assert.deepEqual(pageChoice().children.map(option => option.value), ["1", "2"]);
  assert.equal(pageChoice().value, "1");
  assert.ok(byText("p", "24 of 44 vacancies"));
  const skill = byText("label", "Skill").children.at(-1);
  assert.ok(skill.children.some(option => option.textContent === "Zig"));
  skill.value = "zig";
  server.matches = items.slice(-1);
  await skill.onchange();
  assert.equal(server.requests.at(-1).filters.skill, "zig");
  assert.deepEqual(vacancies().map(item => item.textContent), ["Role 44"]);
  assert.equal(pager().hidden, true);
  server.matches = items;
  await byText("button", "Clear filters").onclick();
  await jump("3");
  byText("button", "Role 44").onclick();
  assert.deepEqual(visited, [44]);

  viewState.start = 0;
  await openCollection("cards", items, 44);
  assert.equal(server.requests[0].focusId, 44);
  assert.ok(byText("span", "Page 3 of 3"));
  assert.equal(document.activeElement, byText("button", "Role 44"));
  await openCollection("cards", items.slice(0, 40), 44);
  assert.ok(byText("span", "Page 2 of 2"));
  assert.equal(vacancies().length, 20);
  assert.equal(vacancies()[0].textContent, "Role 21");
});

test("50,000 results need only one page, including the jump to the last 20", async t => {
  globalThis.document = {createElement: tag => new Element(tag)};
  t.after(() => { delete globalThis.document; });
  const requests = [];
  const {element, reload} = createVacancyCollection({
    lang: "en", layout: "cards", filters: {query: "", archive: ""}, open() {},
    invoke(command, {request}) {
      if (command === "dropdown_options") return {items:[], more:false};
      requests.push([command, request]);
      const items = Array.from({length: 20}, (_, i) => {
        const id = request.start + i + 1;
        return {id, title: `Role ${id}`, skills: []};
      });
      const options = request.includeOptions ? {formats: []} : null;
      return {items, start: request.start, filtered: 50000, total: 50000, options};
    },
  });
  await reload();
  const cards = () => element.descendants().filter(node => node.tagName === "article");
  assert.equal(cards().length, 20);
  assert.ok(element.descendants().some(node => node.textContent === "Page 1 of 2500"));
  await element.descendants().find(node => node.textContent === "Last").onclick();
  assert.equal(cards().length, 20);
  assert.ok(cards().at(-1).descendants().some(node => node.textContent === "Role 50000"));
  assert.deepEqual(requests.map(([command, {start, includeOptions}]) => [command, start, includeOptions]),
    [["vacancy_page", 0, true], ["vacancy_page", 49980, false]]);
});

test("archive changes ignore stale pages, debounce typing, retry failures and stop after navigation", async t => {
  globalThis.document = {createElement: tag => new Element(tag)};
  t.after(() => { delete globalThis.document; });
  const all = [{id: 1, title: "Active role", skills: []}, {id: 2, title: "Old role", skills: []}];
  const server = pageServer(all);
  const errors = [];
  let current = true, complete, failure;
  const {element, reload} = createVacancyCollection({
    lang: "en", layout: "cards", filters: {query: "", archive: ""}, open() {},
    isCurrent: () => current, onError: error => errors.push(error),
    invoke(command, args) {
      if (command === "dropdown_options") return server.invoke(command, args);
      const {archive} = args.request.filters;
      server.matches = archive === "all" ? all : archive === "archived" ? all.slice(1) : all.slice(0, 1);
      const page = server.invoke(command, args);
      if (failure) throw failure;
      if (archive === "archived") return new Promise(resolve => { complete = () => resolve(page); });
      return page;
    },
  });
  const find = label => element.descendants().find(node => node.textContent === label);
  await reload();
  const select = find("Show").children.at(-1);
  assert.deepEqual(select.children.map(option => option.textContent), ["Active", "Archived", "All vacancies"]);
  assert.ok(find("Active role"));
  assert.equal(find("Old role"), undefined);
  select.value = "archived";
  const stale = select.onchange();
  select.value = "all";
  await select.onchange();
  complete();
  await stale;
  assert.ok(find("Active role"));
  assert.ok(find("Old role"));
  const search = find("Search").children[0];
  search.value = "r";
  const first = search.oninput();
  search.value = "ROLE";
  await Promise.all([first, search.oninput()]);
  assert.deepEqual(server.requests.map(request => request.filters.query), ["", "", "", "role"]);
  failure = new Error("Busy");
  await reload();
  assert.deepEqual(errors, [failure]);
  assert.equal(search.value, "ROLE");
  failure = null;
  await find("Retry loading").onclick();
  assert.equal(find("Retry loading").hidden, true);
  assert.equal(errors.at(-1), "");
  assert.ok(find("Active role"));
  select.value = "archived";
  const left = select.onchange();
  current = false;
  complete();
  await left;
  assert.ok(find("Active role"));
});

test("an empty active collection links directly to archived vacancies", async t => {
  globalThis.document = {createElement: tag => new Element(tag)};
  t.after(() => { delete globalThis.document; });
  const items = [{id: 12, title: "Archived role", skills: []}];
  const server = pageServer(items);
  server.matches = [];
  const {element, reload} = createVacancyCollection({
    lang: "en", layout: "list", filters: {query: "", archive: ""}, invoke: server.invoke, open() {},
  });
  const find = label => element.descendants().find(node => node.textContent === label);
  await reload();
  assert.ok(find("All vacancies are archived"));
  server.matches = items;
  await find("View archive").onclick();
  assert.equal(server.requests.at(-1).filters.archive, "archived");
  assert.ok(find("Archived role"));
  assert.equal(find("Show").children.at(-1).value, "archived");
});

test("source badges group corresponding domains and keep unrelated hosts distinct", () => {
  assert.equal(vacancySource({source:"spb.hh.ru"}, "en").key, "hh");
  assert.equal(vacancySource({source:"www.t.me"}, "en").icon, "telegram");
  assert.deepEqual(vacancySource({source:"talanto.work"}, "en"), {key:"talanto", label:"Talanto", icon:"talanto"});
  assert.deepEqual(vacancySource({source:"himalayas.app"}, "ru"), {key:"himalayas", label:"Himalayas", icon:"himalayas"});
  assert.equal(vacancySource({source:"himalayas.app.example"}, "en").key, "web:himalayas.app.example");
  assert.equal(vacancySource({source:"not-t.me"}, "en").key, "web:not-t.me");
  assert.equal(vacancySource({sourceKind:"manual"}, "en").key, "manual");
});

test("full cards show every skill, both descriptions and saved analysis", () => {
  const original = `Develop desktop tools\n${"Original source text. ".repeat(40)}`;
  const item = {id: 1, title: "Rust engineer", skills: Array.from({length: 12}, (_, i) => `Skill ${i + 1}`),
    employmentType: "partTime", salaryMin: 100, salaryBasisUnknown: true, customDescription: "Edited description",
    requirements: {months: 24, languages: [{code: "en", level: "b2"}], seniority: "senior"}};
  globalThis.document = {createElement: tag => new Element(tag)};
  try {
    const card = vacancyDetail(item, [{description: original, analysis: "Remote development role", url: "https://example.org/jobs/1"}], "en");
    const nodes = card.descendants();
    const copy = nodes.map(node => node.textContent);
    for (const value of ["Part-time", "Pay · Tax basis unspecified", "24 mo.", "EN B2", "senior", "Edited description", "AI analysis", "Remote development role",
      original, "https://example.org/jobs/1", "Skill 12"]) assert.ok(copy.includes(value), value);
    const readers = nodes.filter(node => node.tagName === "button" && node.textContent === "Read");
    assert.deepEqual(readers.map(node => node.attributes["aria-label"]), [
      "Read · Short description · Rust engineer", "Read · AI analysis · Rust engineer",
      "Read · Original description · Rust engineer",
    ]);
    assert.equal(nodes.filter(node => node.className === "tag").length, 12);
    assert.ok(!copy.includes("+2"));
  } finally {
    delete globalThis.document;
  }
});

test("vacancy links open only on activation, preserve the text and work in the reader", async t => {
  globalThis.document = {createElement: tag => new Element(tag), body: new Element("body")};
  t.after(() => { delete globalThis.document; });
  const calls = [];
  const url = "https://hh.ru/vacancy/42?from=search&area=1#apply";
  const inline = "https://example.org/role_(PHP)?a=1&b=2#team";
  const description = `Вакансия (${inline}).\nКонтакт «t.me/example_jobs/1», www.example.org/jobs!`;
  const card = vacancyDetail({id: 7, skills: [], customDescription: "Портфолио http://example.org/cv"},
    [{description, url}], "ru", null, async (...args) => {
      calls.push(args);
      if (calls.length === 1) throw new Error("Нет браузера / Browser unavailable");
    });
  const links = root => root.descendants().filter(el => el.tagName === "a");
  const targets = [inline, "https://t.me/example_jobs/1", "https://www.example.org/jobs", url];
  assert.deepEqual(links(card).map(el => el.href), ["http://example.org/cv", ...targets]);
  const paragraph = links(card)[1].parentElement;
  assert.equal(paragraph.children.map(el => el.textContent).join(""), description);
  card.descendants().find(el => el.attributes["aria-label"] === "Читать · Исходное описание").onclick();
  assert.deepEqual(links(document.body).map(el => el.href), targets);
  assert.deepEqual(calls, []);
  const source = links(card).at(-1);
  const click = new Event("click", {cancelable: true});
  await Promise.all([source.onclick(click), source.onclick(click)]);
  assert.equal(click.defaultPrevented, true);
  assert.deepEqual(calls, [["open_vacancy_link", {url}]]);
  const error = () => card.descendants().find(el => el.attributes.role === "alert");
  assert.equal(error().textContent, "Нет браузера");
  await source.onclick(click);
  assert.equal(error(), undefined);
  await links(document.body)[0].onclick(click);
  assert.deepEqual(calls.slice(1), [["open_vacancy_link", {url}], ["open_vacancy_link", {url: inline}]]);
});

test("malformed URLs, credentials, HTML and non-web schemes remain inert in vacancy descriptions", t => {
  globalThis.document = {createElement: tag => new Element(tag)};
  t.after(() => { delete globalThis.document; });
  const description = "Node.js/Express ASP.NET/C# www., <script>alert(1)</script> file:///tmp/test javascript:alert(1) ftp://example.org/jobs " +
    "https://user:pass@example.org/ https://@example.org/ https:///example.org https://bad\\path https://example.org:bad";
  const card = vacancyDetail({id: 2, skills: []}, [{description, url: "file:///tmp/test"}, {site: "jobAssist"}],
    "en", null, () => assert.fail("unexpected command"));
  assert.ok(card.descendants().some(el => el.textContent === description));
  assert.ok(card.descendants().some(el => el.textContent === "jobAssist"));
  assert.ok(!card.descendants().some(el => ["a", "script"].includes(el.tagName)));
});

test("the reader preserves URL commas in skill lists and separates adjacent web addresses", t => {
  globalThis.document = {createElement: tag => new Element(tag), body: new Element("body")};
  t.after(() => { delete globalThis.document; });
  const description = "Stack: Rust, •https://example.org/jobs?tags=rust,sql,https://example.org/apply.";
  const card = vacancyDetail({id: 1, skills: [], customDescription: description}, [], "en", null, () => {});
  card.descendants().find(el => el.textContent === "Read").onclick();
  for (const root of [card, document.body]) {
    assert.deepEqual(root.descendants().filter(el => el.tagName === "a").map(el => el.href),
      ["https://example.org/jobs?tags=rust,sql", "https://example.org/apply"]);
  }
});

test("vacancy details save and clear employment independently of work arrangement", () => {
  globalThis.document = {createElement: tag => new Element(tag)};
  globalThis.Option = class Option {
    constructor(text, value) {
      this.textContent = text;
      this.value = value;
    }
  };
  try {
    const fields = new Element("div");
    const readDetails = editVacancyDetails(fields, {workFormat: "hybrid", employmentType: "fullTime"}, "ru", "Описание");
    const employment = fields.children.find(node => node.textContent === "Тип занятости").children.at(-1);
    assert.deepEqual(employment.children.map(option => [option.value, option.textContent]), [
      ["", "Не указано"], ["fullTime", "Полная занятость"], ["partTime", "Частичная занятость"], ["internship", "Стажировка"]
    ]);
    assert.equal(readDetails().employmentType, "fullTime");
    employment.value = "internship";
    assert.equal(readDetails().employmentType, "internship");
    assert.equal(readDetails().workFormat, "hybrid");
    employment.value = "";
    assert.equal(readDetails().employmentType, null);
  } finally {
    delete globalThis.document;
    delete globalThis.Option;
  }
});

test("vacancy details restore and clear remote location restrictions", t => {
  globalThis.document = {createElement: tag => new Element(tag)};
  globalThis.Option = class Option {
    constructor(text, value) { this.textContent = text; this.value = value; }
  };
  t.after(() => { delete globalThis.document; delete globalThis.Option; });
  const fields = new Element("div");
  const remoteScope = {kind: "restricted", countries: ["CA"], cities: ["New York, NY"]};
  const readDetails = editVacancyDetails(fields, {workFormat: "remote", remoteScope}, "en", "Description");
  const field = label => fields.children.find(node => node.textContent === label)
    .children.find(node => ["input", "select"].includes(node.tagName));
  const scope = field("Remote work eligibility");
  const countries = field("Eligible countries (codes, e.g. US, CA)");
  const cities = field("Eligible cities (separated by semicolons)");
  const locations = field("Eligible regions (separated by semicolons)");
  assert.equal(scope.value, "restricted");
  assert.equal(countries.value, "CA");
  assert.equal(cities.value, "New York, NY");
  assert.equal(locations.value, "");
  countries.value = "ca, us, ca";
  cities.value += "; Austin";
  locations.value = "Quebec";
  assert.deepEqual(readDetails().remoteScope, {kind:"restricted", countries:["CA", "US"], cities:["New York, NY", "Austin"], locations:["Quebec"]});
  cities.value = "";
  assert.deepEqual(readDetails().remoteScope, {kind:"restricted", countries:["CA", "US"], locations:["Quebec"]});
  scope.value = "worldwide";
  scope.onchange();
  assert.equal(countries.disabled, true);
  assert.equal(locations.parentElement.hidden, true);
  assert.deepEqual(readDetails().remoteScope, {kind:"worldwide"});
  scope.value = "";
  assert.equal(readDetails().remoteScope, null);
});

test("the vacancy fit report displays and preserves remote eligibility when saving requirements", async t => {
  globalThis.document = {createElement: tag => new Element(tag)};
  globalThis.Option = class Option extends Element {
    constructor(text, value) { super("option"); this.textContent = text; this.value = value; }
  };
  t.after(() => { delete globalThis.document; delete globalThis.Option; });
  const content = new Element("div"), calls = [];
  const remoteScope = {kind:"worldwide"};
  await renderFit({content, id:17, isCurrent:() => true, lang:"en", async invoke(command, args) {
    calls.push([command, args]);
    if (command === "get_fit") return {profile:{country:"CA", languages:[]}, vacancy:{workFormat:"remote", languages:[], remoteScope},
      coveredSkills:0, requiredSkills:0, assessment:{overall:null, workLocation:"currentLocation"}};
  }});
  assert.ok(content.descendants().some(node => node.textContent === "Can work from your location"));
  assert.ok(content.descendants().some(node => node.textContent === "Remote · From any country"));
  const [profile, vacancy] = content.descendants().filter(node => node.tagName === "form");
  await profile.onsubmit({preventDefault() {}});
  assert.equal(calls[1][0], "save_fit");
  assert.ok(!Object.hasOwn(calls[1][1].item, "country"));
  await vacancy.onsubmit({preventDefault() {}});
  assert.deepEqual(calls[3][1].item.remoteScope, remoteScope);
});

test("posting history separates known dates from first sightings and pages recent days first", async t => {
  globalThis.document = {createElement: tag => new Element(tag)};
  t.after(() => { delete globalThis.document; });
  const {publicationHistory} = await import("../../desktop/components/publication-history.mjs");
  const events = Array.from({length: 9}, (_, i) => ({
    day: "2026-02-0" + (i + 1), source: "https://hh.ru/vacancy/" + i, confirmed: i > 0,
  }));
  const history = publicationHistory(events, "en", new Date(2026, 1, 10));
  const items = history.descendants();
  assert.ok(items.some(n => n.textContent === "Postings · 9"));
  assert.ok(items.some(n => n.textContent === "First seen · 9 days ago"));
  const list = items.find(n => n.tagName === "ol");
  assert.equal(list.children.length, 8);
  assert.equal(list.children[0].children[0].dateTime, "2026-02-09");
  assert.equal(list.children[0].children[1].textContent, "Published · hh.ru");
  const more = items.find(n => n.tagName === "button");
  more.onclick();
  assert.equal(list.children.length, 9);
  assert.equal(list.children[8].children[1].textContent, "First seen · hh.ru");
  assert.ok(more.hidden);
  assert.ok(publicationHistory([], "ru").descendants().some(n => n.textContent === "Пока нет данных о публикациях."));
});

test("a saved Himalayas vacancy opens only the original job on click and allows retry", async t => {
  globalThis.document = {createElement: tag => new Element(tag)};
  t.after(() => { delete globalThis.document; });
  const calls = [];
  const url = "https://himalayas.app/companies/example/jobs/engineer-123";
  const card = vacancyDetail({id: 9, title: "Engineer", skills: []}, [
    {url: "https://himalayas.app.example/companies/example/jobs/engineer"},
    {url: "https://himalayas.app/jobs"},
    {url: url + "/apply"},
    {url: url + "?utm_source=feed"},
  ], "ru", null, async (...args) => {
    calls.push(args);
    if (calls.length === 1) throw new Error("Нет браузера / Browser unavailable");
  });
  const buttons = card.descendants().filter(node => node.textContent === "Открыть на Himalayas");
  assert.equal(buttons.length, 1);
  assert.deepEqual(calls, []);
  const [open] = buttons;
  await Promise.all([open.onclick(), open.onclick()]);
  assert.deepEqual(calls, [["open_himalayas_job", {url}]]);
  const error = open.parentElement.children.find(node => node.attributes.role === "alert");
  assert.equal(error.textContent, "Нет браузера");
  await open.onclick();
  assert.equal(calls.length, 2);
  assert.equal(error.textContent, "");
});

test("a saved vacancy opens only its LinkedIn source in the connected browser", async t => {
  globalThis.document = {createElement: tag => new Element(tag)};
  t.after(() => { delete globalThis.document; });
  const calls = [];
  const card = vacancyDetail({id: 9, title: "Engineer", skills: []}, [
    {url: "https://www.linkedin.com.evil.example/jobs/view/321/"},
    {url: "https://fr.linkedin.com/jobs/view/engineer-123?trk=example"},
  ], "en", null, async (...args) => { calls.push(args); return {connected: true}; });
  const buttons = card.descendants().filter(node => node.textContent === "Open in LinkedIn");
  assert.equal(buttons.length, 1);
  assert.deepEqual(calls, []);
  await buttons[0].onclick();
  assert.deepEqual(calls, [["linkedin_browser_open", {input: "https://www.linkedin.com/jobs/view/123"}]]);
});

test("the company opens independently from both collection layouts and the overview", t => {
  globalThis.document = {createElement: tag => new Element(tag)};
  t.after(() => { delete globalThis.document; });
  const item = {id: 8, title: "Engineer", company: "Studio", skills: []};
  const visits = [];
  const options = {lang: "en", open: id => visits.push(id), openCompany: name => visits.push(name)};
  for (const render of [vacancyCards, vacancyList]) {
    const nodes = render([item], options).descendants();
    nodes.find(el => el.className === "vacancy-open").onclick();
    nodes.find(el => el.className === "vacancy-name-link").onclick();
  }
  vacancyHeading(item, "en", options.openCompany).querySelector("button").onclick();
  assert.deepEqual(visits, [8, "Studio", 8, "Studio", "Studio"]);
});
