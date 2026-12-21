import assert from "node:assert/strict";
import test from "node:test";
import {createFeedPanel, renderIntake, renderLinkedInInbox} from "../../desktop/components/intake.mjs";
import {renderScheduledSources} from "../../desktop/components/scheduled-sources.mjs";
import {renderTelegramChannels} from "../../desktop/components/telegram-channels.mjs";
import {openSettings} from "../../desktop/components/settings.mjs";

class Element {
  constructor(tag, text = "") {
    this.tag = tag;
    this.textContent = text;
    this.children = [];
    this.dataset = {};
    this.value = "";
  }
  get valueAsNumber() { return Number(this.value); }
  append(...elements) {
    for (const element of elements) {
      element.parentElement = this;
      this.children.push(element);
    }
  }
  prepend(...elements) {
    for (const element of elements) element.parentElement = this;
    this.children.unshift(...elements);
  }
  replaceChildren(...elements) { this.children = []; this.append(...elements); }
  replaceWith(child) {
    const parent = this.parentElement;
    parent.children[parent.children.indexOf(this)] = child;
    child.parentElement = parent;
    this.parentElement = undefined;
  }
  contains(element) { return tree(this).includes(element); }
  querySelectorAll(selector) {
    if (selector === "button:not(:disabled)") return tree(this).filter(el => el.tag === "button" && !el.disabled);
    return [];
  }
  querySelector(selector) {
    if (selector === "button.primary") return tree(this).find(el => el.tag === "button" && el.className === "primary");
    return this.querySelectorAll(selector)[0];
  }
  add(option) { if (!this.children.length) this.value = option.value; this.append(option); }
  setAttribute(key, value) { this[key] = value; }
  removeAttribute(key) { delete this[key]; }
  closest(tag) { return this.tag === tag ? this : this.parentElement?.closest(tag); }
  focus() { this.focused = true; }
}

function installDom(t) {
  const previousGlobals = new Map(["document", "Option", "localStorage"].map(key =>
    [key, Object.getOwnPropertyDescriptor(globalThis, key)]));
  const globals = {
    document: {createElement: tag => new Element(tag), createElementNS: (_, tag) => new Element(tag),
      createTextNode: text => new Element("#text", text)},
    Option: class extends Element {
      constructor(text, value) { super("option", text); this.value = value; }
    },
    localStorage: {getItem: () => null},
  };
  for (const [key, value] of Object.entries(globals)) {
    Object.defineProperty(globalThis, key, {configurable: true, writable: true, value});
  }
  t.after(() => {
    for (const [key, descriptor] of previousGlobals) {
      if (descriptor) Object.defineProperty(globalThis, key, descriptor);
      else delete globalThis[key];
    }
  });
}

function tree(root) { return [root, ...root.children.flatMap(tree)]; }

function setup(respond, aiPreferences, view, initialProvider, lang = "en", options = {}) {
  const content = new Element("section"), toolbar = new Element("div"), calls = [];
  let active = true, refreshes = 0;
  renderIntake({content, toolbar, lang, aiPreferences, view, initialProvider, ...options, isCurrent: () => active, back() {}, refresh: () => {refreshes++;},
    invoke: async (name, args) => { calls.push([name, args]); return respond(name, args); }});
  function find(predicate, root = content) {
    const result = tree(root).find(predicate);
    assert.ok(result, "Expected matching element in the intake form");
    return result;
  }
  const field = (title, root) => find(el => el.tag === "label" && el.textContent === title, root).children[0];
  const click = title => find(el => el.tag === "button" && el.textContent === title).onclick();
  function provider(value) {
    const select = field(lang === "en" ? "Source" : "Источник");
    select.value = value;
    select.onchange();
  }
  return {calls, field, click, provider, find,
    status: () => find(el => el.role === "status").textContent,
    cards: () => tree(content).filter(el => el.tag === "article"),
    submit: () => find(el => el.tag === "form").onsubmit({preventDefault() {}}),
    refreshes: () => refreshes, leave: () => {active = false;}};
}

test("manual paste announces automatic AI analysis while locked and restores the preview on error and retry", async t => {
  installDom(t);
  let finish, fail;
  const ui = setup(command => {
    assert.equal(command, "ai_analyze_vacancy");
    return new Promise((resolve, reject) => { finish = resolve; fail = reject; });
  }, {provider:"codex"}, "manual", "paste", "ru");
  const action = ui.find(el => el.textContent === "Разобрать текст");
  const waiting = ui.find(el => el.textContent === "После анализа ИИ можно будет изменить и сохранить данные.", action.parentElement);
  assert.equal(waiting.hidden, true);
  ui.field("Текст вакансий или CSV JobSpy").value = "Инженер\nРазработка API";
  const pending = ui.submit();
  await Promise.resolve();
  assert.equal(ui.calls.length, 1);
  const progress = ui.find(el => el.role === "status" && el.textContent === "ИИ анализирует вакансию…");
  const [card] = ui.cards();
  for (let el = progress; el; el = el.parentElement) assert.ok(!el.inert);
  assert.equal(progress.parentElement["data-analyzing"], "");
  assert.equal(card["aria-busy"], "true");
  assert.equal(card.parentElement.inert, true);
  assert.equal(action.closest("form").inert, true);
  assert.equal(waiting.hidden, false);
  assert.equal(ui.find(el => el.textContent === "Остановить после текущей").hidden, true);
  await ui.click("Сохранить выбранные");
  assert.equal(ui.calls.length, 1);
  fail(new Error("Модель недоступна"));
  await pending;
  assert.match(progress.textContent, /анализ прерван/);
  assert.equal(waiting.hidden, true);
  assert.equal(card["aria-busy"], undefined);
  assert.equal(progress.parentElement["data-analyzing"], undefined);
  assert.equal(action.closest("form").inert, false);
  assert.equal(card.parentElement.inert, false);
  ui.find(el => el.textContent === "Модель недоступна", card);
  const retry = ui.click("Анализировать выбранные");
  assert.equal(waiting.hidden, false);
  assert.equal(progress.textContent, "ИИ анализирует вакансию…");
  assert.equal(ui.find(el => el.className === "intake-ai-state", card).textContent, "");
  finish({analysis:"Разработка API."});
  await retry;
  assert.equal(waiting.hidden, true);
  assert.equal(progress.textContent, "Проанализировано · 1/1");
  assert.equal(card["aria-busy"], undefined);
  assert.equal(card.parentElement.inert, false);
  assert.equal(ui.field("Анализ ИИ").value, "Разработка API.");
});

test("manual AI batch tracks the current vacancy, stops after it and resumes only unfinished work", async t => {
  installDom(t);
  let finish;
  const ui = setup(() => new Promise(resolve => { finish = resolve; }), {provider:"codex"}, "manual");
  ui.find(el => el.textContent === "Analyze vacancies with AI").parentElement.children[0].checked = false;
  ui.field("Vacancy text or JobSpy CSV").value = "First\n---\nSecond\n---\nThird";
  await ui.submit();
  assert.deepEqual(ui.calls, []);
  const [first, second, third] = ui.cards();
  const pending = ui.click("Analyze selected");
  const progress = ui.find(el => el.role === "status" && el.textContent === "AI is analyzing vacancy 1 of 3 · First");
  const stop = ui.find(el => el.textContent === "Stop after this vacancy");
  assert.equal(stop.hidden, false);
  for (let el = stop; el; el = el.parentElement) assert.ok(!el.inert);
  assert.equal(first["aria-busy"], "true");
  assert.equal(second["aria-busy"], undefined);
  finish({analysis:"First result"});
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(progress.textContent, "AI is analyzing vacancy 2 of 3 · Second");
  assert.equal(first["aria-busy"], undefined);
  assert.equal(second["aria-busy"], "true");
  stop.onclick();
  assert.equal(stop.disabled, true);
  assert.match(progress.textContent, /stopping after this vacancy/);
  finish({analysis:"Second result"});
  await pending;
  assert.equal(ui.calls.length, 2);
  assert.equal(stop.hidden, true);
  assert.equal(progress.textContent, "Analyzed · 2/3 · stopped");
  assert.equal(second["aria-busy"], undefined);
  const resume = ui.click("Analyze selected");
  assert.equal(progress.textContent, "AI is analyzing the vacancy…");
  assert.equal(third["aria-busy"], "true");
  assert.equal(ui.calls.at(-1)[1].posting.title, "Third");
  finish({analysis:"Third result"});
  await resume;
  assert.equal(progress.textContent, "Analyzed · 1/1");
  assert.equal(ui.find(el => el.textContent === "You can edit and save the details after AI analysis.").hidden, true);
  assert.equal(third["aria-busy"], undefined);
});

test("AI enriches pasted vacancies before confirmation and keeps the source stable", async t => {
  installDom(t);
  const description = "HIRING\nStudio North builds tools in Tbilisi. Rust required. 4,000 GEL monthly.";
  const ui = setup(command => command === "ai_analyze_vacancy" ? {
    title: "Platform engineer", company: "Studio North", skills: ["Rust"],
    metadata: {location: "Tbilisi", workFormat: "remote", remoteScope: {kind:"restricted", countries:["GE"], cities:["Yerevan"]},
      salaryMin: 4000, salary: 4000, currency: "GEL", period: "month"},
    conditions: {months: 24, seniority: "middle", languages: [{code: "en", level: "b2"}]},
    analysis: "Build tools. Ask about the tax basis.",
  } : {id: 12, existing: false}, {provider:"codex"});
  ui.field("Vacancy text or JobSpy CSV").value = description;
  await ui.submit();
  assert.deepEqual(ui.calls, [["ai_analyze_vacancy", {provider: "codex", language: "en",
    posting: {title: "HIRING", company: "", skills: [], description}}]]);
  assert.equal(ui.field("Vacancy title").value, "Platform engineer");
  assert.equal(ui.field("Required skills, comma-separated").value, "Rust");
  assert.equal(ui.field("City or region").value, "Tbilisi");
  assert.equal(ui.field("Remote work eligibility").value, "restricted");
  assert.equal(ui.field("Eligible cities (separated by semicolons)").value, "Yerevan");
  assert.equal(ui.field("AI analysis").value, "Build tools. Ask about the tax basis.");
  ui.field("Eligible countries (codes, e.g. US, CA)").value = "GE, AM";
  ui.field("Company").value = "Studio North Ltd.";
  await ui.click("Save selected");
  assert.deepEqual(ui.calls[1], ["save_intake", {
    item: {title: "Platform engineer", company: "Studio North Ltd.", skills: ["Rust"], url: "", description,
      metadata: {location: "Tbilisi", workFormat: "remote", remoteScope: {kind:"restricted", countries:["GE", "AM"], cities:["Yerevan"]},
        salaryMin: 4000, salary: 4000, currency: "GEL", period: "month", salaryBasisUnknown: true}},
    original: {title: "HIRING", company: "", skills: [], url: "", description},
    conditions: {months: 24, seniority: "middle", languages: [{code: "en", level: "b2", certificate: ""}]},
    analysis: "Build tools. Ask about the tax basis.",
  }]);
});

test("manual intake rejects a results page and imports a single posting with the existing adapter", async t => {
  installDom(t);
  const url = "https://job-boards.greenhouse.io/example/jobs/42";
  const ui = setup(() => [{title: "Example role", company: "Example", description: "Build APIs.", skills: [], url}],
    undefined, "manual");
  ui.provider("greenhouse");
  const link = ui.field("Link to a single vacancy");
  link.value = "https://job-boards.greenhouse.io/example";
  await ui.submit();
  assert.match(ui.status(), /individual vacancy/);
  assert.deepEqual(ui.calls, []);
  link.value = url;
  await ui.submit();
  assert.deepEqual(ui.calls, [["board_vacancies", {provider: "greenhouse", input: url, filter: "", limit: 1}]]);
  assert.equal(ui.cards().length, 1);
});

test("a company website link loads a single editable preview and retains its source on save", async t => {
  installDom(t);
  const url = "https://example.tilda.ws/backendtechlead";
  const job = {title: "Backend Tech Lead", company: "", description: "Build APIs.", skills: [], url};
  const ui = setup(command => command === "company_vacancy" ? job : {id: 42, existing: false}, undefined, "manual");
  assert.equal(ui.field("Source").children[1].textContent, "Company website");
  ui.provider("company");
  const link = ui.field("Link to a single vacancy");
  for (const invalid of ["", "http://example.org/job", "https://me:pwd@example.org/job",
    "https://localhost/job", "https://127.0.0.1/job", "https://example.org:8443/job"]) {
    link.value = invalid;
    await ui.submit();
    assert.match(ui.status(), /public HTTPS/);
    assert.equal(link.value, invalid);
  }
  assert.deepEqual(ui.calls, []);
  link.value = "  " + url + " ";
  await ui.submit();
  assert.deepEqual(ui.calls, [["company_vacancy", {input: url}]]);
  assert.equal(ui.cards().length, 1);
  assert.equal(ui.field("Source link").value, url);
  ui.field("Company").value = "Sample";
  await ui.click("Save selected");
  assert.deepEqual(ui.calls.at(-1), ["save_intake", {item: {...job, company: "Sample"}, original: job}]);
});

test("company page errors offer a local paste with the original link in Russian", async t => {
  installDom(t);
  const url = "https://jobs.example.org/roles/42?lang=ru";
  const ui = setup(command => {
    if (command === "company_vacancy") throw new Error("Страница недоступна. / Page unavailable.");
    return {id: 42, existing: false};
  }, undefined, "manual", undefined, "ru");
  assert.equal(ui.field("Источник").children[1].textContent, "Сайт компании");
  ui.provider("company");
  const link = ui.field("Ссылка на одну вакансию");
  link.value = url;
  await ui.submit();
  assert.equal(ui.status(), "Страница недоступна.");
  assert.equal(link.value, url);
  assert.equal(ui.find(el => el.tag === "summary" && el.textContent === "Вставить текст вакансии").parentElement.open, true);
  const description = "Инженер\nКомпания: Пример\n---\nПоддержка API.";
  ui.field("Текст вакансии").value = description;
  await ui.click("Разобрать вставленный текст");
  assert.equal(ui.cards().length, 1);
  assert.equal(ui.field("Исходная ссылка").value, url);
  await ui.click("Сохранить выбранные");
  assert.deepEqual(ui.calls, [
    ["company_vacancy", {input: url}],
    ["save_intake", {item: {title: "Инженер", company: "Пример", description, url, skills: []}}],
  ]);
});

test("manual Talanto import accepts a job UUID and keeps the canonical link after review", async t => {
  installDom(t);
  const url = "https://talanto.work/jobs/12345678-1234-4321-abcd-abcdef123456";
  const job = {title: "Engineer", company: "Example", description: "Build tools.", skills: ["Rust"], url};
  const ui = setup(command => command === "job_board_vacancies" ? {rows: [job]} : {id: 10, existing: false},
    undefined, "manual");
  assert.ok(ui.field("Source").children.some(option => option.value === "talanto" && option.textContent === "Talanto"));
  ui.provider("talanto");
  const link = ui.field("Link to a single vacancy");
  link.value = "https://talanto.work/jobs/python";
  await ui.submit();
  assert.match(ui.status(), /individual vacancy/);
  assert.deepEqual(ui.calls, []);
  link.value = url + "?utm_source=test";
  await ui.submit();
  assert.deepEqual(ui.calls, [["job_board_vacancies", {provider: "talanto", input: link.value, limit: 1}]]);
  assert.equal(ui.field("Source link").value, url);
  await ui.click("Save selected");
  assert.deepEqual(ui.calls.at(-1), ["save_intake", {item: job}]);
});

test("manual Himalayas searches and direct imports preview the canonical source before saving", async t => {
  installDom(t);
  const url = "https://himalayas.app/companies/example/jobs/rust-engineer";
  const job = {title: "Rust engineer", company: "Example", description: "Build tools.", skills: ["Rust"], url};
  const ui = setup(command => command === "job_board_vacancies" ? {rows: [job]} : {id: 11, existing: false},
    undefined, "manual");
  assert.ok(ui.field("Source").children.some(option => option.value === "himalayas" && option.textContent === "Himalayas"));
  ui.provider("himalayas");
  const query = ui.field("Keywords or Himalayas URL");
  assert.equal(query.placeholder, "https://himalayas.app/jobs");
  assert.equal(query.required, false);
  assert.deepEqual(ui.calls, []);
  ui.field("Maximum results").value = "5";
  for (const input of ["", "Rust", query.placeholder, url + "?utm_source=api"]) {
    query.value = input;
    await ui.submit();
    assert.deepEqual(ui.calls.at(-1), ["job_board_vacancies", {provider: "himalayas", input, limit: 5}]);
    assert.equal(ui.field("Source link").value, url);
  }
  assert.equal(ui.calls.length, 4);
  await ui.click("Open on Himalayas");
  assert.deepEqual(ui.calls.at(-1), ["open_himalayas_job", {url}]);
  await ui.click("Save selected");
  assert.deepEqual(ui.calls.at(-1), ["save_intake", {item: job}]);
});

test("source preview keeps structured fields and can retry a failed AI analysis", async t => {
  installDom(t);
  const metadata = {location: "Krasnoyarsk", workFormat: "hybrid", salary: 5000, currency: "USD", period: "month", salaryNet: true};
  let attempts = 0;
  const ui = setup(command => {
    if (command === "headhunter_vacancies") {
      return [{title: "Engineer", company: "Example", description: "Build tools with Rust.",
        skills: ["SQL"], url: "https://hh.ru/vacancy/7", metadata}];
    }
    if (command === "save_intake") return {id: 7, existing: false};
    if (++attempts === 1) throw new Error("Провайдер недоступен / Provider offline");
    return {title: "Different title", company: "Different company", skills: ["Rust", "sql"],
      metadata: {location: "Moscow", workFormat: "office", currency: "RUB", salary: 100000},
      analysis: "Build tools."};
  }, {provider: "ollama", models: {ollama: "fixture"}});
  ui.provider("hh");
  ui.field("Keywords or an hh.ru search or vacancy URL").value = "https://hh.ru/vacancy/7";
  await ui.submit();
  ui.find(el => el.textContent === "Provider offline");
  assert.equal(ui.field("City or region").value, "Krasnoyarsk");
  await ui.click("Analyze selected");
  await ui.click("Save selected");
  const saved = ui.calls.at(-1)[1];
  assert.equal(saved.item.title, "Engineer");
  assert.equal(saved.item.company, "Example");
  assert.deepEqual(saved.item.metadata, metadata);
  assert.deepEqual(saved.item.skills, ["SQL", "Rust"]);
  assert.equal(saved.analysis, "Build tools.");
});

test("editing posting text clears unchanged AI suggestions and keeps reviewed pay and fields", async t => {
  installDom(t);
  const ui = setup(command => command === "ai_analyze_vacancy" ? {
    title: "Engineer", company: "Example", skills: ["Rust"],
    metadata: {location: "Tbilisi", salary: 4000, currency: "GEL", period: "month", remoteScope:{kind:"worldwide"}},
    conditions: {months: 24, languages: [{code: "en", level: "b2"}]},
    analysis: "Build tools.",
  } : {id: 1, existing: false}, {provider: "codex"});
  ui.field("Vacancy text or JobSpy CSV").value = "HIRING\nUse Rust.";
  await ui.submit();
  ui.field("Company").value = "Reviewed company";
  ui.field("Maximum pay offered").value = "4500";
  ui.click("Add language");
  const languages = tree(ui.cards()[0]).filter(el => el.tag === "label" && el.textContent === "Language code, e.g. en");
  languages[1].children[0].value = "en";
  ui.field("Description").value = "Different duties and requirements.";
  ui.field("Description").oninput();
  assert.equal(ui.field("City or region").value, "");
  assert.equal(ui.field("Remote work eligibility").value, "");
  assert.equal(ui.field("Experience in months").value, "");
  assert.equal(ui.field("Company").value, "Reviewed company");
  assert.equal(ui.field("Maximum pay offered").valueAsNumber, 4500);
  assert.equal(ui.field("Currency code, e.g. USD").value, "GEL");
  assert.equal(ui.field("Required skills, comma-separated").value, "");
  assert.equal(ui.field("AI analysis").parentElement.hidden, true);
});

test("batch preview is local, requires a title and saves only confirmed, edited rows", async t => {
  installDom(t);
  const ui = setup(name => { assert.equal(name, "save_intake"); return {id: 1, existing: false}; });
  ui.field("Vacancy text or JobSpy CSV").value = "First\nCompany: Example\n---\nSecond";
  await ui.submit();
  const [first, second] = ui.cards();
  assert.equal(ui.calls.length, 0);
  ui.field("Vacancy title", first).value = "";
  await ui.click("Save selected");
  assert.ok(ui.field("Vacancy title", first).focused);
  assert.equal(ui.calls.length, 0);
  const check = card => ui.find(el => el.type === "checkbox", card);
  await ui.click("Clear selection");
  check(first).checked = true;
  ui.field("Shared skill for selected vacancies").value = "Rust";
  await ui.click("Add skill");
  ui.field("Shared skill for selected vacancies").value = "rust";
  await ui.click("Add skill");
  assert.equal(ui.field("Required skills, comma-separated", first).value, "Rust");
  assert.equal(ui.field("Required skills, comma-separated", second).value, "");
  ui.field("Vacancy title", first).value = "Corrected title";
  ui.field("Source link", first).value = "https://jobs.example/role";
  await ui.click("Save selected");
  assert.deepEqual(ui.calls, [["save_intake", {
    item: {title: "Corrected title", company: "Example", url: "https://jobs.example/role", description: "First\nCompany: Example", skills: ["Rust"]},
    original: {title: "First", company: "Example", url: "", description: "First\nCompany: Example", skills: []},
  }]]);
  assert.equal(ui.refreshes(), 1);
  assert.equal(check(first).disabled, true);
  assert.match(ui.status(), /Added · 1/);
});

test("an unknown skill list can be saved as empty", async t => {
  installDom(t);
  const ui = setup(() => ({id: 1, existing: false}));
  ui.field("Vacancy text or JobSpy CSV").value = "Data analyst\nCreate monthly reports.";
  await ui.submit();
  await ui.click("Save selected");
  assert.deepEqual(ui.calls, [["save_intake", {item: {title: "Data analyst", skills: [], company: "",
    description: "Data analyst\nCreate monthly reports.", url: ""}}]]);
});

test("HeadHunter imports a vacancy without credentials and keeps its conditions after editing", async t => {
  installDom(t);
  const metadata = {location: "Krasnoyarsk", workFormat: "hybrid", salaryMin: 100_000,
    salary: 150_000, currency: "RUB", period: "month", salaryNet: true};
  const ui = setup(name => name === "headhunter_vacancies"
    ? [{title: "Engineer", skills: ["Rust"], company: "Example", description: "Build tools.",
        url: "https://hh.ru/vacancy/6", metadata}]
    : {id: 6, existing: false});
  ui.provider("hh");
  const query = ui.field("Keywords or an hh.ru search or vacancy URL");
  assert.equal(tree(query.closest("form")).some(el => el.type === "email" || el.type === "password"), false);
  query.value = "https://hh.ru/vacancy/6";
  await ui.submit();
  assert.deepEqual(ui.calls, [["headhunter_vacancies", {input: query.value, limit: 20}]]);
  ui.field("Vacancy title", ui.cards()[0]).value = "Edited engineer";
  await ui.click("Save selected");
  assert.deepEqual(ui.calls[1], ["save_intake", {
    item: {title: "Edited engineer", skills: ["Rust"], company: "Example", description: "Build tools.", url: "https://hh.ru/vacancy/6", metadata},
    original: {title: "Engineer", skills: ["Rust"], company: "Example", description: "Build tools.", url: "https://hh.ru/vacancy/6", metadata},
  }]);
});

test("adding a Telegram channel starts analysis immediately and shows progress on the channel", async t => {
  installDom(t);
  let poll;
  t.mock.method(globalThis, "setTimeout", callback => { poll = callback; });
  const content = new Element("section"), toolbar = new Element("div");
  const calls = [];
  const storage = new Map();
  const profile = {getItem: key => storage.get(key), setItem: (key, value) => storage.set(key, value)};
  const settings = await openSettings(profile, {dataset:{}}, () => null);
  let rows = [], finishSave, finishScan, refreshed = 0;
  let scanStarted;
  const scanning = new Promise(resolve => { scanStarted = resolve; });
  await renderTelegramChannels({content, toolbar, lang:"en", isCurrent: () => true,
    back() {}, settings, aiPreferences: {provider:"codex"}, refresh: () => { refreshed++; },
    invoke: async (name, args) => {
      calls.push([name, args]);
      if (name === "telegram_channels") return rows;
      if (name === "save_telegram_channel") return new Promise(resolve => { finishSave = resolve; });
      assert.equal(name, "scan_telegram_channel");
      scanStarted();
      return new Promise(resolve => { finishScan = resolve; });
    }});
  const find = (tag, label) => tree(content).find(element => element.tag === tag && element.textContent === label);
  const address = find("label", "Public channel").children[0];
  const interval = find("label", "Check interval in minutes").children[0];
  const filter = find("label", "Phrase in post text (optional)").children[0];
  address.value = "@Example_Jobs";
  interval.value = "20";
  filter.value = "Engineer";
  find("label", "").children[0].checked = false;
  const saving = tree(content).find(element => element.tag === "form").onsubmit({preventDefault() {}});
  assert.equal(address.disabled, true);
  assert.equal(filter.disabled, true);
  assert.deepEqual(calls[1], ["save_telegram_channel", {input:"@Example_Jobs", intervalMinutes:20,
    filter:"Engineer", enabled:false}]);
  const channel = {id:12, channel:"example_jobs", intervalMinutes:20, filter:"Engineer", enabled:false, pending:2};
  rows = [{...channel, progress:{processed:0, total:null}}];
  finishSave(rows[0]);
  await scanning;
  assert.deepEqual(settings.telegramAnalysisChannels, [12]);
  const reopened = await openSettings(profile, {dataset:{}}, () => null);
  assert.deepEqual(reopened.telegramAnalysisChannels, [12]);
  assert.deepEqual(calls[2], ["scan_telegram_channel", {channel:"example_jobs", options:{provider:"codex"}, language:"en"}]);
  await poll();
  assert.equal(find("progress", "").hidden, false);
  assert.ok(find("p", "Loading posts…"));
  rows = [{...channel, progress:{processed:1, total:2}}];
  await poll();
  assert.equal(find("progress", "").value, 1);
  assert.equal(find("progress", "").max, 2);
  assert.ok(find("p", "Posts processed · 1/2"));
  assert.equal(find("button", "Check now").disabled, true);
  rows = [{...channel, pending:0}];
  finishScan({imported:1, skipped:1});
  await saving;
  assert.equal(refreshed, 1);
  assert.equal(address.disabled, false);
  assert.equal(find("progress", "").hidden, true);
  assert.ok(find("p", "Vacancies added · 1. Posts skipped · 1."));
  assert.ok(!tree(content).some(element => element.textContent.includes("Review posts")));
});

test("a saved Telegram channel keeps posts waiting for a configured provider", async t => {
  installDom(t);
  t.mock.method(globalThis, "setTimeout", () => {});
  const content = new Element("section"), toolbar = new Element("div");
  const channel = {id:2, channel:"example_jobs", intervalMinutes:60, filter:"", enabled:true, pending:3};
  const settings = await openSettings({getItem: () => null, setItem() {}}, {dataset:{}}, () => null);
  let rows = [], settingsOpened = false;
  await renderTelegramChannels({content, toolbar, lang:"en", isCurrent: () => true,
    back() {}, settings, openSettings: () => { settingsOpened = true; },
    invoke: async (name, args) => {
      if (name === "telegram_channels") return rows;
      if (name === "save_telegram_channel") return channel;
      assert.equal(name, "scan_telegram_channel");
      assert.deepEqual(args, {channel:"example_jobs", options:null, language:"en"});
      rows = [channel];
      return {added:3, imported:0, skipped:0};
    }});
  const find = (tag, label) => tree(content).find(el => el.tag === tag && el.textContent === label);
  find("label", "Public channel").children[0].value = "@example_jobs";
  await find("form", "").onsubmit({preventDefault() {}});
  assert.ok(find("p", "Posts awaiting analysis · 3"));
  assert.ok(find("p", "New posts · 3. Connect AI to analyze them."));
  find("button", "Set up AI").onclick();
  assert.equal(settingsOpened, true);
});

test("a legacy Telegram channel requires an explicit action to enable AI analysis", async t => {
  installDom(t);
  t.mock.method(globalThis, "setTimeout", () => {});
  const content = new Element("section"), toolbar = new Element("div");
  const channel = {id:2, channel:"example_jobs", intervalMinutes:60, filter:"", enabled:true, pending:3};
  const settings = await openSettings({getItem: () => null, setItem() {}}, {dataset:{}}, () => null);
  let scans = 0;
  await renderTelegramChannels({content, toolbar, lang:"en", isCurrent: () => true, settings,
    back() {}, aiPreferences: {provider:"codex"}, invoke: async (name, args) => {
      if (name === "telegram_channels") return [channel];
      assert.equal(name, "scan_telegram_channel");
      assert.deepEqual(args, {channel:"example_jobs", options:{provider:"codex"}, language:"en"});
      scans++;
      return {imported:0, skipped:3};
    }});
  assert.equal(scans, 0);
  assert.deepEqual(settings.telegramAnalysisChannels, []);
  await tree(content).find(el => el.tag === "button" && el.textContent === "Check and enable AI analysis").onclick();
  assert.equal(scans, 1);
  assert.deepEqual(settings.telegramAnalysisChannels, [2]);
});

test("after mixed results a retry sends only the failed row, even after repeated clicks", async t => {
  installDom(t);
  let finish, firstRun = true;
  const ui = setup((name, {item}) => {
    assert.equal(name, "save_intake");
    if (item.title === "Existing") return new Promise(resolve => {finish = resolve;});
    if (firstRun) throw new Error("Ошибка / Storage busy");
    return {id: 4, existing: false};
  });
  ui.field("Vacancy text or JobSpy CSV").value = "Existing\nSkills: SQL\n---\nRetry me\nSkills: Go";
  await ui.submit();
  const pending = ui.click("Save selected");
  await ui.click("Save selected");
  assert.equal(ui.calls.length, 1);
  finish({id: 3, existing: true});
  await pending;
  assert.match(ui.status(), /Added · 0, already present · 1, failed · 1/);
  assert.ok(tree(ui.cards()[1]).some(el => el.textContent === "Storage busy"));
  firstRun = false;
  await ui.click("Select all");
  await ui.click("Save selected");
  assert.deepEqual(ui.calls.map(([, args]) => args.item.title), ["Existing", "Retry me", "Retry me"]);
  assert.equal(ui.refreshes(), 2);
  assert.match(ui.status(), /Added · 1, already present · 0, failed · 0/);
});

test("requesting a board preview passes the source, filter and limit without saving jobs", async t => {
  installDom(t);
  let finish;
  const ui = setup(() => new Promise(resolve => {finish = resolve;}));
  ui.provider("greenhouse");
  ui.field("Greenhouse board or job URL").value = "https://job-boards.greenhouse.io/example";
  ui.field("Words in the title (optional)").value = "Backend";
  ui.field("Maximum results").value = "4";
  const pending = ui.submit();
  assert.deepEqual(ui.calls, [["board_vacancies", {provider: "greenhouse", input: "https://job-boards.greenhouse.io/example",
    filter: "Backend", limit: 4}]]);
  ui.leave();
  finish([{title: "Backend dev", skills: [], company: "", description: "", url: ""}]);
  await pending;
  assert.equal(ui.cards().length, 0);
  assert.equal(ui.refreshes(), 0);
});

test("LinkedIn from Settings opens signed-in jobs on demand and keeps public preview drafts", async t => {
  installDom(t);
  const url = "https://de.linkedin.com/jobs/view/platform-123?trk=example";
  let close;
  const ui = setup(command => {
    if (command === "linkedin_browser_open") return new Promise(resolve => { close = resolve; });
    assert.equal(command, "linkedin_vacancies");
    return {rows: [{title: "Platform", company: "Example", url, description: "Build tools.", skills: []}]};
  }, undefined, "manual", "linkedin");
  assert.equal(ui.field("Source").value, "linkedin");
  const query = ui.field("Keywords or a LinkedIn posting or search URL");
  query.value = "  QA Berlin  ";
  assert.deepEqual(ui.calls, []);
  const pending = ui.click("Browse on LinkedIn");
  await ui.click("Browse on LinkedIn");
  assert.deepEqual(ui.calls, [["linkedin_browser_open", {input: "QA Berlin"}]]);
  close({connected: true});
  await pending;
  await ui.submit();
  assert.deepEqual(ui.calls[1], ["linkedin_vacancies", {input: query.value, limit: 20}]);
  ui.field("Vacancy title").value = "My draft";
  await ui.click("Clear selection");
  const open = ui.click("Open in LinkedIn");
  assert.deepEqual(ui.calls[2], ["linkedin_browser_open", {input: "https://www.linkedin.com/jobs/view/123"}]);
  close({connected: true});
  await open;
  assert.equal(ui.field("Vacancy title").value, "My draft");
  assert.equal(ui.find(el => el.type === "checkbox", ui.cards()[0]).checked, false);
  ui.field("Source link").value = "https://example.org/jobs/view/678";
  await ui.click("Open in LinkedIn");
  assert.equal(ui.calls.length, 3);
  ui.field("Source link").value = "https://www.linkedin.com/jobs/view/678/";
  const edited = ui.click("Open in LinkedIn");
  assert.deepEqual(ui.calls[3], ["linkedin_browser_open", {input: "https://www.linkedin.com/jobs/view/678"}]);
  close({connected: true});
  await edited;
});

test("signed-in LinkedIn search previews results without AI and saves only the reviewed selection", async t => {
  installDom(t);
  const rows = [1, 2].map(id => ({title: "Engineer " + id, company: "Example", skills: [],
    url: "https://www.linkedin.com/jobs/view/" + id, description: "Build tools."}));
  const ui = setup(command => {
    if (command === "save_intake") return {id: 1, existing: false};
    assert.equal(command, "linkedin_browser_vacancies");
    return {rows, message: "Загружена часть вакансий. / Partial results."};
  }, {provider: "codex"}, "manual", "linkedin");
  const query = ui.field("Keywords or a LinkedIn posting or search URL");
  query.value = "  ";
  await ui.click("Load with account");
  assert.match(ui.status(), /Enter keywords/);
  assert.ok(query.focused);
  const limit = ui.field("Maximum results");
  query.value = "  Rust Developer  ";
  for (const invalid of ["", "0", "101", "1.5"]) {
    limit.value = invalid;
    await ui.click("Load with account");
    await ui.click("Load recommendations");
    assert.match(ui.status(), /whole number/);
  }
  assert.deepEqual(ui.calls, []);
  limit.value = "2";
  await ui.click("Load with account");
  assert.deepEqual(ui.calls, [["linkedin_browser_vacancies", {input: "Rust Developer", limit: 2, recommendations: false}]]);
  assert.equal(ui.status(), "Partial results.");
  const [first, second] = ui.cards();
  assert.equal(ui.field("Description", first).value, rows[0].description);
  ui.find(el => el.type === "checkbox", first).checked = false;
  ui.field("Company", second).value = "Edited";
  await ui.click("Save selected");
  assert.deepEqual(ui.calls.slice(1), [["save_intake", {item: {...rows[1], company: "Edited"}, original: rows[1]}]]);
  assert.equal(ui.refreshes(), 1);
});

test("LinkedIn recommendations ignore the search field and keep individual and batch descriptions in the account", async t => {
  installDom(t);
  const rows = [1, 2, 3, 4].map(id => ({title: "Engineer " + id, company: "Example", skills: [],
    url: "https://www.linkedin.com/jobs/view/" + id, description: id === 4 ? "Already loaded." : ""}));
  const ui = setup((command, {input, recommendations}) => {
    assert.equal(command, "linkedin_browser_vacancies");
    if (recommendations) return {rows};
    return {rows: [{...rows.find(row => row.url === input), description: "Description for " + input}]};
  }, undefined, "manual", "linkedin");
  const query = ui.field("Keywords or a LinkedIn posting or search URL");
  query.value = "My draft";
  ui.field("Maximum results").value = "4";
  await ui.click("Load recommendations");
  assert.equal(query.value, "My draft");
  assert.deepEqual(ui.calls, [["linkedin_browser_vacancies", {input: "", limit: 4, recommendations: true}]]);
  await ui.click("Load description");
  await ui.click("Load selected descriptions");
  assert.deepEqual(ui.calls.slice(1), rows.slice(0, 3).map(({url}) =>
    ["linkedin_browser_vacancies", {input: url, limit: 1, recommendations: false}]));
  for (const [index, card] of ui.cards().entries()) {
    assert.equal(ui.field("Description", card).value, rows[index].description || "Description for " + rows[index].url);
  }
  query.value = "https://www.linkedin.com/jobs/view/2";
  await ui.click("Load with account");
  assert.deepEqual(ui.calls.at(-1), ["linkedin_browser_vacancies", {input: query.value, limit: 1, recommendations: false}]);
});

test("LinkedIn account errors keep the query and edited preview without falling back to public search", async t => {
  installDom(t);
  const job = {title: "Engineer", company: "Example", skills: [], url: "https://www.linkedin.com/jobs/view/7", description: ""};
  const ui = setup((command, {input}) => {
    assert.equal(command, "linkedin_browser_vacancies");
    if (input === "Rust") return {rows: [job]};
    throw new Error("Требуется вход. / Please sign in.");
  }, undefined, "manual", "linkedin");
  const query = ui.field("Keywords or a LinkedIn posting or search URL");
  query.value = "Rust";
  await ui.click("Load with account");
  ui.field("Company").value = "Edited";
  await ui.click("Load recommendations");
  assert.equal(ui.status(), "Please sign in.");
  assert.equal(query.value, "Rust");
  assert.equal(ui.field("Company").value, "Edited");
  for (let el = ui.cards()[0]; el; el = el.parentElement) assert.ok(!el.inert);
  await ui.click("Load description");
  ui.find(el => el.textContent === "Please sign in.", ui.cards()[0]);
  assert.equal(ui.field("Description").value, "");
  assert.equal(ui.calls.length, 3);
});

test("LinkedIn recommendations work without keywords and ignore repeated clicks and late replies", async t => {
  installDom(t);
  let finish;
  const ui = setup(() => new Promise(resolve => { finish = resolve; }), undefined, "manual", "linkedin");
  const pending = ui.click("Load recommendations");
  assert.match(ui.status(), /Chromium.*Close the window/);
  await ui.click("Load recommendations");
  await ui.submit();
  ui.leave();
  finish({rows: [{title: "Engineer", company: "Example", skills: [], url: "https://www.linkedin.com/jobs/view/7", description: ""}]});
  await pending;
  assert.deepEqual(ui.calls, [["linkedin_browser_vacancies", {input: "", limit: 20, recommendations: true}]]);
  assert.equal(ui.cards().length, 0);
});

test("LinkedIn searches without credentials and saves only selected vacancies after preview", async t => {
  installDom(t);
  const vacancies = [
    {title: "Backend developer", company: "Example", description: "Build web services.", skills: [],
      url: "https://www.linkedin.com/jobs/view/123"},
    {title: "Platform engineer", company: "Sample", description: "", skills: [], metadata: {location:"Berlin"}, publishedAt:"2026-12-12",
      url: "https://www.linkedin.com/jobs/view/456"},
  ];
  let attempts = 0;
  const ui = setup(command => {
    if (command === "save_intake") return {id: 1, existing: false};
    if (++attempts === 1) throw new Error("Выдача недоступна / Public search is unavailable");
    return {rows: vacancies, message: "Загружена часть результатов / Showing partial results"};
  }, undefined, "manual");
  ui.provider("linkedin");
  const source = ui.field("Source");
  assert.ok(source.children.some(option => option.value === "linkedin" && option.textContent === "LinkedIn"));
  assert.ok(!tree(source.closest("form")).some(el => el.type === "password"));
  const query = ui.field("Keywords or a LinkedIn posting or search URL");
  query.value = "https://www.linkedin.com/jobs/search-results/?keywords=Rust&f_WT=2";
  ui.field("Maximum results").value = "4";
  assert.deepEqual(ui.calls, []);
  await ui.submit();
  const search = ["linkedin_vacancies", {input: query.value, limit: 4}];
  assert.deepEqual(ui.calls, [search]);
  assert.equal(ui.status(), "Public search is unavailable");
  assert.equal(ui.cards().length, 0);
  assert.equal(query.value, search[1].input);
  await ui.submit();
  assert.deepEqual(ui.calls, [search, search]);
  assert.equal(ui.status(), "Showing partial results");
  const [first, second] = ui.cards();
  ui.find(el => el.textContent === "Sample · Berlin · 2026-12-12", second);
  assert.equal(ui.field("Source link", first).value, vacancies[0].url);
  assert.equal(ui.field("Source link", second).value, vacancies[1].url);
  await ui.click("Clear selection");
  ui.find(el => el.type === "checkbox", second).checked = true;
  await ui.click("Save selected");
  assert.deepEqual(ui.calls, [search, search, ["save_intake", {item: vacancies[1]}]]);
  assert.equal(ui.refreshes(), 1);
});

test("a LinkedIn posting link can update a vacancy with a missing description", async t => {
  installDom(t);
  const url = "https://www.linkedin.com/jobs/view/123";
  const posting = {title: "Developer", company: "Example", skills: [],
    url, description: "Build web services.\n\nRequirements\nExperience with PostgreSQL."};
  const ui = setup(command => command === "linkedin_vacancies"
    ? {rows: [posting]}
    : {id: 1, existing: true, descriptionUpdated: true});
  ui.provider("linkedin");
  ui.field("Keywords or a LinkedIn posting or search URL").value = url;
  await ui.submit();
  assert.equal(ui.field("Description", ui.cards()[0]).value, posting.description);
  await ui.click("Save selected");
  assert.deepEqual(ui.calls, [
    ["linkedin_vacancies", {input: url, limit: 1}],
    ["save_intake", {item: posting}],
  ]);
  ui.find(el => el.textContent === "Description updated");
  assert.equal(ui.refreshes(), 1);
});

test("pasting a LinkedIn posting works in both import views while LinkedIn is rate limiting", async t => {
  installDom(t);
  const description = "Platform engineer\nCompany: Sample\nBuild APIs.\n---\nRust and PostgreSQL are required.";
  const url = "https://www.linkedin.com/jobs/view/123";
  for (const view of ["manual", undefined]) {
    const ui = setup(command => {
      if (command === "linkedin_vacancies") throw new Error("LinkedIn ответил HTTP 429. / LinkedIn returned HTTP 429.");
      assert.equal(command, "save_intake");
      return {id: 1, existing: true, descriptionUpdated: true};
    }, undefined, view);
    ui.provider("linkedin");
    const link = ui.field("Keywords or a LinkedIn posting or search URL");
    link.value = "https://de.linkedin.com/jobs/view/platform-engineer-123/?trackingId=example#details";
    await ui.submit();
    assert.match(ui.status(), /429/);
    const fallback = ui.find(el => el.tag === "summary" && el.textContent === "Paste a LinkedIn posting").parentElement;
    assert.equal(fallback.open, true);
    await ui.click("Preview pasted vacancy");
    assert.match(ui.status(), /Paste vacancy text/);
    const paste = ui.field("LinkedIn vacancy text");
    paste.value = description;
    const originalInput = link.value;
    link.value = "https://www.linkedin.com.example.org/jobs/view/123";
    await ui.click("Preview pasted vacancy");
    assert.match(ui.status(), /individual LinkedIn vacancy/);
    assert.equal(paste.value, description);
    link.value = originalInput;
    await ui.click("Preview pasted vacancy");
    assert.equal(ui.cards().length, 1);
    const card = ui.cards()[0];
    assert.equal(ui.field("Description", card).value, description);
    assert.equal(ui.field("Source link", card).value, url);
    await ui.click("Save selected");
    assert.deepEqual(ui.calls, [
      ["linkedin_vacancies", {input: originalInput, limit: 1}],
      ["save_intake", {item: {title: "Platform engineer", company: "Sample", description, url, skills: []}}],
    ]);
  }
});

test("a blank LinkedIn result can be completed in place while AI analyzes other selected postings", async t => {
  installDom(t);
  const brief = {title: "Platform engineer", company: "Sample", description: "", skills: [],
    url: "https://www.linkedin.com/jobs/view/123"};
  const full = {...brief, title: "Backend engineer", description: "Improve backend performance.",
    url: "https://www.linkedin.com/jobs/view/456"};
  const ui = setup((command, {input, posting}) => {
    if (command === "linkedin_vacancies" && input === "Rust") return {rows: [brief, full]};
    if (command === "linkedin_vacancies") throw new Error("LinkedIn ответил HTTP 429. / LinkedIn returned HTTP 429.");
    if (command === "ai_analyze_vacancy") {
      assert.ok(posting.description);
      return {analysis: "Analysis", skills: []};
    }
    assert.equal(command, "save_intake");
    return {id: 1, existing: true, descriptionUpdated: true};
  }, {provider: "codex"});
  ui.provider("linkedin");
  ui.field("Keywords or a LinkedIn posting or search URL").value = "Rust";
  await ui.submit();
  assert.deepEqual(ui.calls.map(([command]) => command), ["linkedin_vacancies", "ai_analyze_vacancy"]);
  const [first, second] = ui.cards();
  ui.field("Company", second).value = "Edited company";
  await ui.click("Load description");
  assert.deepEqual(ui.calls.at(-1), ["linkedin_vacancies", {input: brief.url, limit: 1}]);
  ui.find(el => el.textContent === "LinkedIn returned HTTP 429.", first);
  assert.equal(ui.field("Company", second).value, "Edited company");
  ui.click("Paste description");
  const description = ui.field("Description", first);
  assert.equal(description.closest("details").open, true);
  assert.equal(description.focused, true);
  description.value = "Maintain platform infrastructure.";
  description.oninput();
  await ui.click("Analyze selected");
  assert.equal(ui.calls.at(-1)[1].posting.description, description.value);
  ui.click("Clear selection");
  ui.find(el => el.type === "checkbox", first).checked = true;
  await ui.click("Save selected");
  assert.deepEqual(ui.calls.at(-1), ["save_intake", {
    item: {...brief, description: description.value}, original: brief, analysis: "Analysis",
  }]);
});

test("loading one LinkedIn description preserves the rest of the preview and reviewed fields", async t => {
  installDom(t);
  const brief = {title: "Platform engineer", company: "Sample", description: "", skills: ["SQL"],
    url: "https://www.linkedin.com/jobs/view/123", metadata: {location: "Krasnoyarsk"}};
  const other = {...brief, title: "Backend engineer", url: "https://www.linkedin.com/jobs/view/456"};
  const posting = {...brief, description: "Maintain our infrastructure.", skills: ["sql", "Rust"],
    metadata: {location: "Remote", employmentType: "fullTime"}};
  const ui = setup((command, {input}) => {
    if (command === "linkedin_vacancies") return {rows: input === "Rust" ? [brief, other] : [posting]};
    assert.equal(command, "save_intake");
    return {id: 1, existing: false};
  });
  ui.provider("linkedin");
  ui.field("Keywords or a LinkedIn posting or search URL").value = "Rust";
  await ui.submit();
  const [first, second] = ui.cards();
  ui.find(el => el.type === "checkbox", second).checked = false;
  ui.field("Company", first).value = "Reviewed company";
  await ui.click("Load description");
  const description = ui.field("Description", first);
  assert.equal(description.value, posting.description);
  assert.equal(description.closest("details").open, true);
  assert.equal(ui.field("Description", second).value, "");
  await ui.click("Save selected");
  assert.deepEqual(ui.calls.at(-1), ["save_intake", {
    item: {...brief, company: "Reviewed company", description: posting.description, skills: ["SQL", "Rust"],
      metadata: {location: "Krasnoyarsk", employmentType: "fullTime"}}, original: brief,
  }]);
});

test("a LinkedIn preview caption follows downloaded details and manual edits", async t => {
  installDom(t);
  const brief = {title: "Engineer", company: "", description: "", skills: [], url: "https://www.linkedin.com/jobs/view/123"};
  const posting = {...brief, company: "Example", metadata: {location: "Berlin"}, publishedAt: "2026-12-12", description: "Build tools."};
  const ui = setup((command, {input}) => {
    assert.equal(command, "linkedin_vacancies");
    return {rows: [input === "Rust" ? brief : posting]};
  });
  ui.provider("linkedin");
  ui.field("Keywords or a LinkedIn posting or search URL").value = "Rust";
  await ui.submit();
  await ui.click("Load description");
  const caption = ui.find(el => el.textContent === "Example · Berlin · 2026-12-12", ui.cards()[0]);
  const company = ui.field("Company");
  company.value = "Edited";
  company.oninput();
  assert.equal(caption.textContent, "Edited · Berlin · 2026-12-12");
  const city = ui.field("City or region");
  city.value = "Hamburg";
  city.closest("div").oninput();
  assert.equal(caption.textContent, "Edited · Hamburg · 2026-12-12");
});

test("LinkedIn batch loads only missing selected descriptions and stops at the first error", async t => {
  installDom(t);
  const jobs = [1, 2, 3, 4, 5, 6, 7].map(id => ({
    title: "Engineer " + id, company: "", description: id === 2 ? "Already loaded." : "",
    skills: [], url: "https://www.linkedin.com/jobs/view/" + id,
  }));
  const ui = setup((name, {input}) => {
    assert.equal(name, "linkedin_vacancies");
    if (input === "Rust") return {rows: jobs};
    if (input === jobs[5].url) throw new Error("LinkedIn ответил HTTP 429. / LinkedIn returned HTTP 429.");
    return {rows: [{...jobs[0], url: input, company: "From LinkedIn", description: "Build tools."}]};
  }, undefined, "manual");
  ui.provider("linkedin");
  ui.field("Keywords or a LinkedIn posting or search URL").value = "Rust";
  await ui.submit();
  assert.equal(ui.calls.length, 1);
  const [first, complete, pasted, changed, skipped, failed, remaining] = ui.cards();
  ui.field("Company", first).value = "Edited company";
  ui.field("Description", pasted).value = "Pasted text.";
  ui.field("Description", pasted).oninput();
  ui.field("Source link", changed).value = "https://www.linkedin.com/jobs/view/8";
  ui.field("Source link", changed).oninput();
  assert.equal(ui.find(el => el.textContent === "Load description", changed).disabled, true);
  ui.find(el => el.type === "checkbox", skipped).checked = false;
  await ui.click("Load selected descriptions");
  assert.deepEqual(ui.calls.slice(1), [0, 5].map(index =>
    ["linkedin_vacancies", {input: jobs[index].url, limit: 1}]));
  assert.equal(ui.field("Description", first).value, "Build tools.");
  assert.equal(ui.field("Company", first).value, "Edited company");
  assert.equal(ui.field("Description", complete).value, "Already loaded.");
  assert.equal(ui.field("Description", pasted).value, "Pasted text.");
  assert.equal(ui.field("Description", remaining).value, "");
  ui.find(el => el.textContent === "LinkedIn returned HTTP 429.", failed);
  ui.find(el => el.role === "status" && /Loading stopped · 1\/3 .*429/.test(el.textContent));
});

test("LinkedIn batch finishes the current request on stop and can resume without reloading it", async t => {
  installDom(t);
  const jobs = [1, 2].map(id => ({title: "Engineer", company: "", description: "", skills: [],
    url: "https://www.linkedin.com/jobs/view/" + id}));
  let finish;
  const ui = setup((name, {input}) => {
    assert.equal(name, "linkedin_vacancies");
    if (input === "Rust") return {rows: jobs};
    return new Promise(resolve => {finish = () => resolve({rows: [{...jobs[0], url: input, description: "Build APIs."}]});});
  });
  ui.provider("linkedin");
  ui.field("Keywords or a LinkedIn posting or search URL").value = "Rust";
  await ui.submit();
  const pending = ui.click("Load selected descriptions");
  ui.find(el => el.textContent === "Loading LinkedIn descriptions · 1/2");
  const stop = ui.find(el => el.textContent === "Stop after this vacancy");
  assert.equal(stop.hidden, false);
  for (let el = stop; el; el = el.parentElement) assert.ok(!el.inert);
  await ui.click("Load selected descriptions");
  await ui.click("Load description");
  await ui.click("Save selected");
  assert.equal(ui.calls.length, 2);
  stop.onclick();
  finish();
  await pending;
  assert.equal(ui.calls.length, 2);
  assert.equal(ui.field("Description", ui.cards()[0]).value, "Build APIs.");
  assert.equal(ui.field("Description", ui.cards()[1]).value, "");
  assert.equal(stop.hidden, true);
  ui.find(el => el.textContent === "Descriptions loaded · 1/2 · stopped");
  const resumed = ui.click("Load selected descriptions");
  assert.deepEqual(ui.calls.at(-1), ["linkedin_vacancies", {input: jobs[1].url, limit: 1}]);
  finish();
  await resumed;
  assert.equal(ui.field("Description", ui.cards()[1]).value, "Build APIs.");
  assert.equal(ui.find(el => el.textContent === "Load selected descriptions").hidden, true);
});

test("a LinkedIn source can run manually while automatic checks are paused", async t => {
  installDom(t);
  const content = new Element("section"), toolbar = new Element("div"), calls = [];
  const blockedUntil = Math.floor(Date.now() / 1000) + 3600;
  const source = {provider: "linkedin", id: 7, query: "Rust", limit: 20, interval: 30,
    mode: "active", blockedUntil, nextRun: blockedUntil};
  t.after(renderScheduledSources({content, toolbar, lang: "en", isCurrent: () => true,
    async invoke(command, args) {
      if (command === "scheduled_sources") return [source];
      calls.push([command, args]);
    }}));
  await Promise.resolve();

  const elements = tree(content);
  assert.equal(elements.find(el => el.className === "scheduled-mode").textContent, "Automatic search paused");
  assert.match(elements.find(el => el.className === "scheduled-cooldown").textContent,
    /^Automatic checks are paused until /);
  const run = elements.find(el => el.textContent === "Run now");
  assert.equal(run.disabled, false);
  await run.onclick();
  assert.deepEqual(calls, [["scan_scheduled_source", {
    provider: "linkedin", id: 7, options: null, language: "en", analyzeTelegram: false,
  }]]);
});

test("the scheduled source opens its pending LinkedIn postings for manual recovery", async t => {
  installDom(t);
  const content = new Element("section"), toolbar = new Element("div"), calls = [];
  const source = {provider: "linkedin", id: 7, query: "Rust", limit: 20, interval: 30,
    mode: "active", pending: 2, blockedUntil: Math.floor(Date.now() / 1000) + 3600};
  const posting = {title: "Platform engineer", company: "Sample", description: "", skills: [],
    url: "https://www.linkedin.com/jobs/view/123"};
  const other = {...posting, title: "Another platform engineer", url: "https://www.linkedin.com/jobs/view/124"};
  const context = {content, toolbar, lang: "en", isCurrent: () => true, refresh() {}, back() {},
    async invoke(command, args) {
      calls.push([command, args]);
      if (command === "scheduled_sources") return [source, {...source, provider: "hh", id: 8}];
      if (command === "linkedin_search_inbox") return [posting, other];
      if (command === "save_intake") return {id: 2, existing: false};
      assert.equal(command, "dismiss_linkedin_posts");
    }};
  const dispose = renderScheduledSources({...context, openLinkedInInbox: id => {
    dispose();
    return renderLinkedInInbox(context, id);
  }});
  t.after(dispose);
  await Promise.resolve();
  const buttons = tree(content).filter(el => el.tag === "button" && el.textContent === "Review vacancies");
  assert.equal(buttons.length, 1);
  await buttons[0].onclick();
  assert.equal(toolbar.children[0].textContent, "LinkedIn queue");
  const choices = tree(content).filter(el => el.tag === "input" && el.type === "checkbox");
  assert.deepEqual(choices.map(el => el.checked), [false, false]);
  const batch = tree(content).find(el => el.textContent === "Load selected descriptions");
  assert.equal(batch.disabled, true);
  tree(content).find(el => el.textContent === "Select all").onclick();
  assert.equal(batch.disabled, false);
  tree(content).find(el => el.textContent === "Clear selection").onclick();
  assert.equal(batch.disabled, true);
  tree(content).find(el => el.textContent === "Paste description").onclick();
  const description = tree(content).find(el => el.tag === "label" && el.textContent === "Description").children[0];
  description.value = "Maintain infrastructure.";
  description.oninput();
  assert.deepEqual(choices.map(el => el.checked), [true, false]);
  await tree(content).find(el => el.textContent === "Save selected").onclick();
  assert.deepEqual(calls, [
    ["scheduled_sources", undefined],
    ["linkedin_search_inbox", {id: 7}],
    ["save_intake", {item: {...posting, description: description.value}, original: posting}],
    ["dismiss_linkedin_posts", {id: 7, urls: [posting.url]}],
  ]);
});

test("scheduled LinkedIn descriptions use the source mode without sending it to saved drafts", async t => {
  installDom(t);
  for (const linkedinMode of [undefined, "public", "account", "recommendations"]) {
    const content = new Element("section"), toolbar = new Element("div"), calls = [];
    const posts = [10, 11].map(id => ({title: "Role " + id, company: "Sample", skills: [], description: "",
      url: "https://www.linkedin.com/jobs/view/" + id}));
    const connected = linkedinMode === "account" || linkedinMode === "recommendations";
    await renderLinkedInInbox({content, toolbar, lang: "en", isCurrent: () => true, back() {}, refresh() {},
      async invoke(command, args) {
        calls.push([command, args]);
        if (command === "linkedin_search_inbox") return posts.map(row => ({...row, linkedinMode}));
        if (command === "save_intake") return {id: 1, existing: false};
        if (command === "dismiss_linkedin_posts") return;
        const job = posts.find(post => post.url === (args.url ?? args.input));
        return {rows: [{...job, description: "New description"}]};
      }}, 9);
    const click = text => tree(content).find(el => el.tag === "button" && el.textContent === text).onclick();
    await click("Load description");
    await click("Select all");
    await click("Load selected descriptions");
    assert.deepEqual(calls.slice(1), posts.map(({url}) => connected
      ? ["linkedin_search_description", {id: 9, url}] : ["linkedin_vacancies", {input: url, limit: 1}]));
    await click("Save selected");
    assert.deepEqual(calls.slice(3, 5), posts.map(original => ["save_intake",
      {item: {...original, description: "New description"}, original}]));
    assert.deepEqual(calls.at(-1), ["dismiss_linkedin_posts", {id: 9, urls: posts.map(post => post.url)}]);
  }
});

test("Telegram source analysis preserves the previous choice and updates it only after saving", async t => {
  installDom(t);
  const content = new Element("section"), toolbar = new Element("div"), calls = [];
  const channels = new Set([8]);
  const changed = [];
  let rows = [
    {provider: "telegram", id: 7, query: "https://t.me/existing", limit: 20, interval: 30, mode: "active"},
    {provider: "telegram", id: 8, query: "https://t.me/enabled", limit: 20, interval: 30, mode: "active"},
  ];
  const context = {content, toolbar, lang: "en", isCurrent: () => true,
    aiPreferences: {provider: "codex"},
    settings: {
      telegramAnalysisEnabled: id => channels.has(id),
      setTelegramAnalysis(id, enabled) { if (enabled) channels.add(id); else channels.delete(id); },
    },
    onAnalysisChanged: () => changed.push([...channels]),
    async invoke(command, args) {
      if (command === "scheduled_sources") return rows;
      calls.push([command, args]);
      if (command === "save_scheduled_source") {
        assert.equal(args.source.id, 7);
        const row = {...args.source, mode: "active"};
        rows = [...rows.filter(existing => existing.id !== row.id), row];
        return row;
      }
      if (command === "remove_scheduled_source") {
        rows = rows.filter(row => row.id !== args.id);
        return;
      }
      assert.equal(command, "scan_scheduled_source");
    }};
  t.after(renderScheduledSources(context));
  await Promise.resolve();
  const card = id => tree(content).find(el => el.dataset.sourceKey === "telegram-" + id);
  const button = (root, title) => tree(root).find(el => el.tag === "button" && el.textContent === title);
  const checkbox = () => tree(content).find(el => el.textContent === "Automatically analyze posts with AI").parentElement.children[0];
  const form = () => tree(content).find(el => el.tag === "form");
  const submit = () => form().onsubmit({preventDefault() {}});

  await button(card(7), "Run now").onclick();
  assert.equal(calls.at(-1)[1].analyzeTelegram, false);
  await button(card(8), "Run now").onclick();
  assert.equal(calls.at(-1)[1].analyzeTelegram, true);
  assert.deepEqual(calls.at(-1)[1].options, {provider: "codex"});
  assert.deepEqual(changed, []);

  button(card(7), "Settings").onclick();
  assert.equal(checkbox().checked, false);
  checkbox().checked = true;
  assert.equal(channels.has(7), false);
  await submit();
  assert.deepEqual(changed, [[8, 7]]);
  await button(card(7), "Run now").onclick();
  assert.equal(calls.at(-1)[1].analyzeTelegram, true);

  assert.equal(button(toolbar, "Add source"), undefined);
  button(card(7), "Remove source").onclick();
  await button(card(7), "Remove").onclick();
  assert.deepEqual(changed, [[8, 7], [8]]);
});

test("LinkedIn schedules persist settings and review queued vacancies before storing them", async t => {
  installDom(t);
  const job = {title: "Platform engineer", company: "Sample", description: "", skills: [],
    url: "https://www.linkedin.com/jobs/view/456"};
  const other = {...job, title: "Other vacancy", url: "https://www.linkedin.com/jobs/view/789"};
  const reviewedUrl = "https://company.example/platform";
  let search;
  const ui = setup((command, args) => {
    if (command === "linkedin_searches") return search ? [search] : [];
    if (command === "save_linkedin_search") {
      search = {...args, id: 8, nextAt: 1_800_000_000, pending: search?.pending ?? 0};
      return search;
    }
    if (command === "scan_linkedin_search") {
      assert.deepEqual(args, {id: 8});
      search = {...search, pending: 2, lastError: "Поиск отложен / Search postponed"};
      return search;
    }
    if (command === "linkedin_search_inbox") {
      assert.deepEqual(args, {id: 8});
      return [job, other];
    }
    if (command === "save_intake") {
      if (args.item.title === other.title) throw new Error("Storage busy");
      assert.deepEqual(args, {item: {...job, url: reviewedUrl}, original: job});
      return {id: 52, existing: true};
    }
    if (command === "dismiss_linkedin_posts") {
      assert.deepEqual(args, {id: 8, urls: [search.pending === 2 ? job.url : other.url]});
      search = {...search, pending: search.pending - 1};
      return;
    }
    if (command === "remove_linkedin_search") {
      assert.deepEqual(args, {id: 8});
      search = undefined;
      return;
    }
    assert.fail(`Unexpected command ${command}`);
  }, {provider: "codex"});
  ui.provider("linkedin");
  ui.field("Keywords or a LinkedIn posting or search URL").value = "Rust";
  ui.field("Maximum results").value = "100";
  const section = ui.find(el => el.tag === "summary" && el.textContent === "Scheduled searches").parentElement;
  assert.deepEqual(ui.calls, []);
  section.open = true;
  await section.ontoggle();
  const query = ui.field("Scheduled search query");
  const interval = ui.field("Check interval in minutes");
  const form = query.closest("form");
  const submit = () => form.onsubmit({preventDefault() {}});
  assert.equal(query.value, "Rust");
  assert.equal(ui.field("Maximum jobs per check").value, 100);
  interval.value = "90";
  await submit();
  assert.deepEqual(ui.calls[1], ["save_linkedin_search", {
    id: null, input: "Rust", intervalMinutes: 90, limit: 100, enabled: true, linkedinMode: "public",
  }]);
  assert.equal(ui.find(el => el.textContent === "Review vacancies · 0").disabled, true);
  await ui.click("Check now");
  ui.find(el => el.textContent === "Search postponed");
  await ui.click("Review vacancies · 2");
  assert.equal(ui.field("Source link").value, job.url);
  ui.field("Source link").value = reviewedUrl;
  assert.ok(!ui.calls.some(([command]) => command === "save_intake"));
  await ui.click("Save selected");
  ui.find(el => el.textContent === "Storage busy");
  ui.find(el => el.textContent === "Review vacancies · 1");
  await ui.click("Dismiss selected");
  assert.equal(ui.find(el => el.textContent === "Review vacancies · 0").disabled, true);
  ui.click("Edit settings");
  assert.equal(query.readOnly, true);
  assert.equal(interval.value, 90);
  await submit();
  assert.deepEqual(ui.calls.at(-2)[1], {id: 8, input: "Rust", intervalMinutes: 90, limit: 100, enabled: true, linkedinMode: "public"});
  ui.click("Remove search");
  assert.ok(search);
  await ui.click("Confirm removal");
  assert.equal(search, undefined);
});

test("the inline scheduler creates query-free recommendations and fetches descriptions without opening Chromium", async t => {
  installDom(t);
  const job = {title: "Developer", company: "Sample", skills: [], url: "https://www.linkedin.com/jobs/view/11", description: ""};
  let search;
  const ui = setup((command, args) => {
    if (command === "linkedin_searches") return search ? [search] : [];
    if (command === "save_linkedin_search") return search = {...args, id: 14, pending: 1};
    if (command === "linkedin_search_inbox") return [{...job, linkedinMode: search.linkedinMode}];
    if (command === "linkedin_search_description") return {rows: [{...job, description: "Tools"}]};
    assert.fail(command);
  });
  ui.provider("linkedin");
  ui.field("Keywords or a LinkedIn posting or search URL").value = "Unused draft";
  const section = ui.find(el => el.tag === "summary" && el.textContent === "Scheduled searches").parentElement;
  section.open = true;
  await section.ontoggle();
  const mode = ui.field("LinkedIn mode");
  const query = ui.field("Scheduled search query");
  assert.equal(mode.value, "public");
  mode.value = "recommendations";
  mode.onchange();
  assert.equal(query.required, false);
  assert.equal(query.disabled, true);
  await query.closest("form").onsubmit({preventDefault() {}});
  assert.deepEqual(ui.calls[1], ["save_linkedin_search", {id: null, input: "", intervalMinutes: 60,
    limit: 20, enabled: true, linkedinMode: "recommendations"}]);
  assert.equal(mode.value, "public");
  ui.find(el => el.tag === "h3" && el.textContent === "LinkedIn recommendations");
  await ui.click("Edit settings");
  assert.equal(mode.value, "recommendations");
  assert.equal(mode.disabled, true);
  await ui.click("Review vacancies · 1");
  await ui.click("Load description");
  assert.deepEqual(ui.calls.at(-1), ["linkedin_search_description", {id: 14, url: job.url}]);
  assert.equal(ui.field("Description").value, "Tools");
});

test("job catalogs load direct results for review", async t => {
  installDom(t);
  const cases = [
    {provider: "geekjob", label: "GeekJob", input: "", url: "https://geekjob.ru/vacancy/123"},
    {provider: "getmatch", label: "getmatch", input: "https://getmatch.ru/vacancies/42", url: "https://getmatch.ru/vacancies/42"},
    {provider: "talanto", label: "Talanto", input: "Rust", url: "https://talanto.work/jobs/12345678-1234-4321-abcd-abcdef123456"},
  ];
  for (const {provider, label, input, url} of cases) {
    const job = {title: "Backend engineer", company: "Example", skills: [], description: "Work with Rust", url};
    const ui = setup(command => {
      if (command === "job_board_vacancies") return {rows: [job]};
      assert.equal(command, "save_intake");
      return {id: 11, existing: false};
    });
    ui.provider(provider);
    const query = ui.field(`Keywords or ${label} URL`);
    assert.equal(query.required, false);
    query.value = input;
    ui.field("Maximum results").value = "5";
    await ui.submit();
    assert.deepEqual(ui.calls, [["job_board_vacancies", {provider, input, limit: 5}]]);
    assert.equal(ui.field("Source link").value, url);
    await ui.click("Save selected");
    assert.deepEqual(ui.calls.at(-1), ["save_intake", {item: job}]);
  }
});

test("new source schedules use a provider-specific list and acknowledge original vacancy links", async t => {
  installDom(t);
  const job = {title: "Platform engineer", company: "Example", description: "Build services.", skills: [],
    url: "https://geekjob.ru/vacancy/123"};
  const alternateLink = "https://company.example/platform";
  const saved = {id: 20, provider: "geekjob", input: "", limit: 20, intervalMinutes: 60, enabled: true, pending: 0};
  let search;
  const ui = setup((command, args) => {
    if (command === "vacancy_searches") return search?.provider === args.provider ? [search] : [];
    if (command === "save_vacancy_search") return search = saved;
    if (command === "scan_vacancy_search") return search = {...search, pending: 1};
    if (command === "vacancy_search_inbox") return [job];
    if (command === "save_intake") return {id: 12, existing: false};
    if (command === "dismiss_vacancy_search_posts") {
      search = {...search, pending: 0};
      return;
    }
    assert.fail(`Unexpected command ${command}`);
  });
  ui.provider("geekjob");
  let section = ui.find(el => el.tag === "summary" && el.textContent === "Scheduled searches").parentElement;
  section.open = true;
  await section.ontoggle();
  const query = ui.field("Scheduled search query");
  assert.equal(query.required, false);
  await query.closest("form").onsubmit({preventDefault() {}});
  assert.deepEqual(ui.calls.slice(0, 2), [
    ["vacancy_searches", {provider: "geekjob"}],
    ["save_vacancy_search", {provider: "geekjob", id: null, input: "", intervalMinutes: 60, limit: 20,
      enabled: true}],
  ]);
  ui.find(el => el.tag === "h3" && el.textContent === "Latest vacancies");
  await ui.click("Check now");
  assert.ok(ui.calls.some(([command, args]) => command === "scan_vacancy_search" && args.id === 20));
  await ui.click("Review vacancies · 1");
  assert.deepEqual(ui.calls.at(-1), ["vacancy_search_inbox", {id: 20}]);
  ui.field("Source link").value = alternateLink;
  await ui.click("Save selected");
  assert.deepEqual(ui.calls.slice(-3), [
    ["save_intake", {item: {...job, url: alternateLink}, original: job}],
    ["dismiss_vacancy_search_posts", {id: 20, urls: [job.url]}],
    ["vacancy_searches", {provider: "geekjob"}],
  ]);
  ui.provider("getmatch");
  section = ui.find(el => el.tag === "summary" && el.textContent === "Scheduled searches").parentElement;
  section.open = true;
  await section.ontoggle();
  assert.deepEqual(ui.calls.at(-1), ["vacancy_searches", {provider: "getmatch"}]);
  assert.equal(tree(section).some(el => el.tag === "h3"), false);
});

test("hh.ru searches and schedules work without credentials and preserve the query after an error", async t => {
  installDom(t);
  let search;
  let attempts = 0;
  const ui = setup((command, args) => {
    if (command === "headhunter_vacancies") return [];
    if (command === "vacancy_searches") return search ? [search] : [];
    assert.equal(command, "save_vacancy_search");
    if (++attempts === 1) throw new Error("Недоступна база данных / Database unavailable");
    search = {...args, id: 40, pending: 0};
    return search;
  });
  ui.provider("hh");
  const input = "https://hh.ru/search/vacancy?text=Rust&area=1";
  ui.field("Keywords or an hh.ru search or vacancy URL").value = input;
  await ui.submit();
  assert.deepEqual(ui.calls, [["headhunter_vacancies", {input, limit: 20}]]);
  const section = ui.find(el => el.tag === "summary" && el.textContent === "Scheduled searches").parentElement;
  section.open = true;
  await section.ontoggle();
  const query = ui.field("Scheduled search query");
  const submit = () => query.closest("form").onsubmit({preventDefault() {}});
  assert.equal(tree(section).some(el => el.type === "email" || el.type === "password"), false);
  assert.equal(query.value, input);
  await submit();
  ui.find(el => el.textContent === "Database unavailable");
  assert.equal(query.value, input);
  await submit();
  assert.deepEqual(ui.calls.at(-2), ["save_vacancy_search", {provider: "hh", id: null, input,
    intervalMinutes: 60, limit: 20, enabled: true}]);
  ui.click("Edit settings");
  assert.equal(query.value, input);
  ui.field("Check interval in minutes").value = "90";
  await submit();
  assert.deepEqual(ui.calls.at(-2), ["save_vacancy_search", {provider: "hh", id: 40, input,
    intervalMinutes: 90, limit: 20, enabled: true}]);
});

test("switching source discards an unfinished CSV read and permits a new preview", async t => {
  installDom(t);
  const ui = setup(command => {assert.equal(command, "telegram_vacancies"); return [];});
  const file = ui.field("CSV file");
  let finish;
  file.files = [{size: 32, text: () => new Promise(resolve => {finish = resolve;})}];
  const reading = file.onchange();
  ui.provider("telegram");
  ui.field("Public channel or post URL").value = "https://t.me/s/example_jobs";
  finish("title,company\nOld,Example");
  await reading;
  await ui.submit();
  assert.deepEqual(ui.calls, [["telegram_vacancies", {input: "https://t.me/s/example_jobs"}]]);
  assert.equal(ui.cards().length, 0);
  ui.find(el => el.textContent === "No vacancies matched this request.");
});

test("the Telegram preview filters original post text before confirmation", async t => {
  installDom(t);
  const ui = setup(() => [
    {title: "Analyst", skills: [], company: "", description: "Build dashboards.", url: "https://t.me/example_jobs/1"},
    {title: "Developer", skills: [], company: "", description: "Use Rust daily.", url: "https://t.me/example_jobs/2"},
  ]);
  ui.provider("telegram");
  ui.field("Public channel or post URL").value = "https://t.me/s/example_jobs";
  ui.field("Words in post text (optional)").value = "RUST";
  await ui.submit();
  assert.deepEqual(ui.cards().map(card => ui.field("Vacancy title", card).value), ["Developer"]);
  assert.deepEqual(ui.calls, [["telegram_vacancies", {input:"https://t.me/s/example_jobs", filter:"rust"}]]);
});

const feedLabel = "Feed or vacancy page URLs";

function setupFeed(provider, respond, aiPreferences) {
  const calls = [], busy = [];
  let active = true, refreshes = 0;
  const {form, preview} = createFeedPanel({provider, lang: "en", aiPreferences, isCurrent: () => active,
    refresh() { refreshes++; }, setBusy(value) { busy.push(value); },
    async invoke(command, args) { calls.push([command, args]); return respond(command, args); }});
  const content = new Element("div");
  content.append(form, preview);
  const field = (label, root = content) => tree(root).find(el => el.tag === "label" && el.textContent === label).children[0];
  const click = label => tree(content).find(el => el.tag === "button" && el.textContent === label).onclick();
  return {calls, busy, form, preview, field, click, content,
    status: () => tree(form).find(el => el.role === "status").textContent,
    cards: () => tree(preview).filter(el => el.tag === "article"),
    submit: () => form.onsubmit({preventDefault() {}}),
    refreshes: () => refreshes, leave: () => {active = false;}};
}

test("a custom feed is selectable and removable in a newly opened directory panel", async t => {
  installDom(t);
  const storage = new Map();
  globalThis.localStorage = {getItem: key => storage.get(key), setItem: (key, value) => storage.set(key, value)};
  const first = setupFeed("custom", () => {throw new Error("Saving a feed must stay local.");});
  const url = "https://jobs.example/public.xml";
  first.field(feedLabel).value = url;
  first.field("Feed name").value = "Our jobs";
  await first.click("Save feed");
  assert.deepEqual(first.calls, []);
  assert.deepEqual(JSON.parse(storage.get("careerassist.publicFeeds")), [{name: "Our jobs", url}]);
  const second = setupFeed("custom", () => []);
  await second.click("Our jobs");
  assert.equal(second.field(feedLabel).value, url);
  assert.equal(second.field("Feed name").value, "Our jobs");
  await second.submit();
  assert.deepEqual(second.calls[0], ["board_vacancies", {provider: "custom", input: url, filter: "", limit: 20}]);
  assert.equal(second.preview.hidden, false);
  assert.ok(tree(second.preview).some(el => el.textContent === "No vacancies matched this request."));
  await second.click("Remove");
  const third = setupFeed("custom", () => []);
  assert.ok(!tree(third.form).some(el => el.textContent === "Our jobs"));
  assert.deepEqual(JSON.parse(storage.get("careerassist.publicFeeds")), []);
});

test("the custom feed form rejects invalid, credentialed or oversized lists before importing or saving", async t => {
  installDom(t);
  const ui = setupFeed("custom", () => []);
  ui.field("Feed name").value = "Private";
  for (const value of ["", "http://jobs.example/", "https://user:token@jobs.example/", "invalid",
    Array.from({length: 11}, (_, i) => "https://jobs.example/" + i).join("\n")]) {
    ui.field(feedLabel).value = value;
    await ui.submit();
    assert.match(ui.status(), /1 to 10 public HTTPS URLs/);
    await ui.click("Save feed");
    assert.match(ui.status(), /1 to 10 public HTTPS URLs/);
    assert.equal(ui.preview.hidden, true);
  }
  ui.field(feedLabel).value = "https://jobs.example/one\nhttps://jobs.example/two";
  await ui.click("Save feed");
  assert.match(ui.status(), /single URL and a name/);
  assert.deepEqual(ui.calls, []);
});

test("combined feeds keep successes, skip repeated addresses and fill the limit with distinct jobs", async t => {
  installDom(t);
  const feeds = ["first", "unavailable", "overlap", "beyond-limit"].map(id => "https://jobs.example/" + id);
  const jobs = ["Shared", "Another", "Beyond limit"].map((title, id) =>
    ({title, company: "", description: "", skills: [], url: "https://jobs.example/role/" + id}));
  const ui = setupFeed("custom", (name, args) => {
    assert.equal(name, "board_vacancies");
    if (args.input === feeds[1]) throw new Error("Недоступно / Temporarily unavailable");
    return (args.input === feeds[0] ? jobs.slice(0, 1) : jobs).slice(0, args.limit);
  });
  ui.field(feedLabel).value = [feeds[0], feeds[0], ...feeds.slice(1)].join("\n");
  ui.field("Maximum vacancies").value = "2";
  await ui.submit();
  assert.deepEqual(ui.calls.map(([, args]) => args.input), feeds.slice(0, 3));
  assert.deepEqual(ui.cards().map(card => ui.field("Vacancy title", card).value), ["Shared", "Another"]);
  assert.match(ui.status(), /Source errors.*#2.*Temporarily unavailable/);
  ui.field(feedLabel).oninput();
  assert.equal(ui.preview.hidden, true);
  assert.equal(ui.cards().length, 0);
});

test("preset feeds show a real editable preview and only analyze and save the selected jobs", async t => {
  installDom(t);
  const jobs = ["Rust developer", "Rust lead"].map((title, id) =>
    ({title, company: "Example", description: "Build Rust tools.", skills: [], url: "https://jobs.example/" + id}));
  for (const [provider, input] of [["wwr", "https://weworkremotely.com/remote-jobs.rss"], ["himalayas-rss", "https://himalayas.app/jobs/rss"]]) {
    const ui = setupFeed(provider, command => {
      if (command === "board_vacancies") return jobs;
      if (command === "ai_analyze_vacancy") return {analysis: "Build tools.", skills: ["Rust"]};
      assert.equal(command, "save_intake");
      return {id: 1, existing: false};
    }, {provider: "codex"});
    assert.ok(tree(ui.form).some(el => el.textContent === input));
    assert.equal(ui.preview.hidden, true);
    ui.field("Words in the title (optional)").value = "Rust";
    await ui.submit();
    assert.deepEqual(ui.calls, [["board_vacancies", {provider: "custom", input, filter: "Rust", limit: 20}]]);
    assert.equal(ui.preview.hidden, false);
    assert.equal(ui.cards().length, 2);
    tree(ui.cards()[1]).find(el => el.type === "checkbox").checked = false;
    ui.field("Company").value = "Reviewed";
    await ui.click("Analyze selected");
    assert.equal(ui.calls[1][0], "ai_analyze_vacancy");
    assert.equal(ui.calls[1][1].posting.company, "Reviewed");
    assert.equal(ui.field("AI analysis").value, "Build tools.");
    await ui.click("Save selected");
    assert.deepEqual(ui.calls.slice(2), [["save_intake", {item: {...jobs[0], company: "Reviewed", skills: ["Rust"]},
      original: jobs[0], analysis: "Build tools."}]]);
    assert.equal(ui.refreshes(), 1);
    assert.deepEqual(ui.busy, [true, false, true, false, true, false]);
    assert.equal(ui.form.inert, false);
    await ui.click("Save selected");
    assert.equal(ui.calls.length, 3);
  }
});

test("feed analysis requires opt-in, preserves a failed save and releases the directory after retry", async t => {
  installDom(t);
  const job = {title: "QA", company: "Example", description: "Test apps.", skills: [], url: "https://jobs.example/qa"};
  let fail = true;
  const ui = setupFeed("wwr", command => {
    if (command === "board_vacancies") return [job];
    if (command === "ai_analyze_vacancy") return {analysis: "Testing."};
    if (fail) throw new Error("Cannot save");
    return {existing: true};
  }, {provider: "codex"});
  const ai = tree(ui.form).find(el => el.type === "checkbox");
  assert.equal(ai.checked, false);
  ai.checked = true;
  await ui.submit();
  assert.deepEqual(ui.calls.map(([command]) => command), ["board_vacancies", "ai_analyze_vacancy"]);
  assert.deepEqual(ui.busy, [true, false]);
  ui.field("Vacancy title").value = "QA Engineer";
  await ui.click("Save selected");
  assert.ok(tree(ui.preview).some(el => el.textContent === "Cannot save"));
  assert.equal(ui.field("Vacancy title").value, "QA Engineer");
  assert.equal(ui.form.inert, false);
  fail = false;
  await ui.click("Save selected");
  assert.equal(ui.calls.at(-1)[1].item.title, "QA Engineer");
  assert.equal(ui.refreshes(), 1);
  assert.match(ui.status(), /already present · 1/);
});

test("leaving a feed preview stops the pending batch before the next URL and drops the late result", async t => {
  installDom(t);
  let finish;
  const ui = setupFeed("custom", () => new Promise(resolve => { finish = resolve; }));
  ui.field(feedLabel).value = "https://jobs.example/one\nhttps://jobs.example/two";
  const pending = ui.submit();
  await ui.submit();
  assert.equal(ui.form.inert, true);
  ui.leave();
  finish([]);
  await pending;
  assert.equal(ui.preview.hidden, true);
  assert.equal(ui.calls.length, 1);
  assert.deepEqual(ui.busy, [true, false]);
});

test("cached directory panels retain independent URLs, selections and edits when switched", async t => {
  installDom(t);
  const job = {title: "QA", company: "Example", description: "Test apps.", skills: ["Rust"], url: "https://jobs.example/qa"};
  const custom = setupFeed("custom", () => [job]);
  const preset = setupFeed("wwr", () => [job]);
  const directory = new Element("div");
  const mount = panel => directory.replaceChildren(panel.form, panel.preview);
  mount(custom);
  custom.field(feedLabel).value = "https://jobs.example/qa.xml";
  await custom.submit();
  custom.field("Company").value = "My edit";
  await custom.click("Clear selection");
  mount(preset);
  await preset.submit();
  assert.equal(preset.field("Company").value, "Example");
  assert.equal(tree(preset.cards()[0]).find(el => el.type === "checkbox").checked, true);
  mount(custom);
  assert.equal(custom.field(feedLabel).value, "https://jobs.example/qa.xml");
  assert.equal(custom.field("Company").value, "My edit");
  assert.equal(tree(custom.cards()[0]).find(el => el.type === "checkbox").checked, false);
  assert.equal(custom.calls.length, 1);
});

test("a feed listing reflects downloaded LinkedIn skills and the selected count", async t => {
  installDom(t);
  const listing = {title: "Engineer", company: "Example", skills: ["SQL"], description: "",
    url: "https://www.linkedin.com/jobs/view/456"};
  const ui = setupFeed("wwr", command => {
    if (command === "board_vacancies") return [listing];
    assert.equal(command, "linkedin_vacancies");
    return {rows: [{...listing, description: "Sample", skills: ["Rust"]}]};
  });
  await ui.submit();
  await ui.click("Load description");
  const row = tree(ui.cards()[0]);
  assert.equal(row.find(el => el.className === "feed-skills").textContent, "SQL, Rust");
  const save = tree(ui.preview).find(el => el.textContent === "Save selected");
  assert.equal(save.children[0].textContent, " · 1");
  const checkbox = row.find(el => el.type === "checkbox");
  checkbox.checked = false;
  checkbox.onchange();
  assert.equal(save.disabled, true);
  assert.equal(save.children[0].textContent, " · 0");
});

test("opening a catalog link pre-fills the editable intake, with no downloads or automatic AI", async t => {
  installDom(t);
  for (const [source, initialUrl, command] of [
    ["hh", "https://hh.ru/vacancy/123", "headhunter_vacancies"],
    ["company", "https://career.habr.com/vacancies/123", "company_vacancy"],
    ["company", "https://job-boards.eu.greenhouse.io/example/jobs/123", "company_vacancy"],
    ["lever", "https://jobs.lever.co/example/123", "board_vacancies"],
    ["greenhouse", "https://job-boards.greenhouse.io/example/jobs/123", "board_vacancies"],
  ]) {
    const ui = setup(() => { throw Error("offline"); }, {provider:"codex"}, "manual", source, "en",
      {initialUrl, enableAnalysisByDefault:false});
    assert.equal(ui.field("Source").value, source);
    assert.equal(ui.find(node => node.type === "checkbox").checked, false);
    const input = ui.field("Link to a single vacancy");
    assert.equal(input.value, initialUrl);
    assert.deepEqual(ui.calls, []);
    await ui.submit();
    assert.equal(ui.calls[0][0], command);
    assert.equal(ui.calls[0][1].input, initialUrl);
    assert.equal(input.value, initialUrl);
  }
});
