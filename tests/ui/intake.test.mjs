import assert from "node:assert/strict";
import test from "node:test";
import {renderIntake} from "../../desktop/components/intake.mjs";

class Element {
  constructor(tag, text = "") {
    this.tag = tag;
    this.textContent = text;
    this.children = [];
    this.value = "";
  }
  get valueAsNumber() { return Number(this.value); }
  append(...elements) {
    for (const element of elements) {
      element.parentElement = this;
      this.children.push(element);
    }
  }
  replaceChildren(...elements) { this.children = []; this.append(...elements); }
  add(option) { if (!this.children.length) this.value = option.value; this.append(option); }
  setAttribute(key, value) { this[key] = value; }
  closest(tag) { return this.tag === tag ? this : this.parentElement?.closest(tag); }
  focus() { this.focused = true; }
}

function installDom(t) {
  const previousGlobals = new Map(["document", "Option", "localStorage"].map(key =>
    [key, Object.getOwnPropertyDescriptor(globalThis, key)]));
  const globals = {
    document: {createElement: tag => new Element(tag), createTextNode: text => new Element("#text", text)},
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

function setup(respond, aiPreferences) {
  const content = new Element("section"), toolbar = new Element("div"), calls = [];
  let active = true, refreshes = 0;
  renderIntake({content, toolbar, lang: "en", aiPreferences, isCurrent: () => active, back() {}, refresh: () => {refreshes++;},
    invoke: async (name, args) => { calls.push([name, args]); return respond(name, args); }});
  function find(predicate, root = content) {
    const result = tree(root).find(predicate);
    assert.ok(result, "Expected matching element in the intake form");
    return result;
  }
  const field = (title, root) => find(el => el.tag === "label" && el.textContent === title, root).children[0];
  const click = title => find(el => el.tag === "button" && el.textContent === title).onclick();
  function provider(value) {
    const select = field("Source");
    select.value = value;
    select.onchange();
  }
  return {calls, field, click, provider, find,
    status: () => find(el => el.role === "status").textContent,
    cards: () => tree(content).filter(el => el.tag === "article"),
    submit: () => find(el => el.tag === "form").onsubmit({preventDefault() {}}),
    refreshes: () => refreshes, leave: () => {active = false;}};
}

test("AI enriches pasted vacancies before confirmation and keeps the source stable", async t => {
  installDom(t);
  const description = "HIRING\nStudio North builds tools in Tbilisi. Rust required. 4,000 GEL monthly.";
  const ui = setup(command => command === "ai_analyze_vacancy" ? {
    title: "Platform engineer", company: "Studio North", skills: ["Rust"],
    metadata: {location: "Tbilisi", salaryMin: 4000, salary: 4000, currency: "GEL", period: "month"},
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
  assert.equal(ui.field("AI analysis").value, "Build tools. Ask about the tax basis.");
  ui.field("Company").value = "Studio North Ltd.";
  await ui.click("Save selected");
  assert.deepEqual(ui.calls[1], ["save_intake", {
    item: {title: "Platform engineer", company: "Studio North Ltd.", skills: ["Rust"], url: "", description,
      metadata: {location: "Tbilisi", salaryMin: 4000, salary: 4000, currency: "GEL", period: "month", salaryBasisUnknown: true}},
    original: {title: "HIRING", company: "", skills: [], url: "", description},
    conditions: {months: 24, seniority: "middle", languages: [{code: "en", level: "b2", certificate: ""}]},
    analysis: "Build tools. Ask about the tax basis.",
  }]);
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
  ui.field("Search terms or an hh.ru vacancy URL").value = "https://hh.ru/vacancy/7";
  ui.field("hh.ru application developer email").value = "dev@example.com";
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
    metadata: {location: "Tbilisi", salary: 4000, currency: "GEL", period: "month"},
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
  assert.deepEqual(ui.calls, [["save_intake", {item: {title: "Corrected title", company: "Example",
    url: "https://jobs.example/role", description: "First\nCompany: Example", skills: ["Rust"]}}]]);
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

test("HeadHunter conditions are retained with an edited vacancy after confirmation", async t => {
  installDom(t);
  const metadata = {location: "Krasnoyarsk", workFormat: "hybrid", salaryMin: 100_000,
    salary: 150_000, currency: "RUB", period: "month", salaryNet: true};
  const ui = setup(name => name === "headhunter_vacancies"
    ? [{title: "Engineer", skills: ["Rust"], company: "Example", description: "Build tools.",
        url: "https://hh.ru/vacancy/6", metadata}]
    : {id: 6, existing: false});
  ui.provider("hh");
  ui.field("Search terms or an hh.ru vacancy URL").value = "https://hh.ru/vacancy/6";
  ui.field("hh.ru application developer email").value = "dev@example.com";
  await ui.submit();
  assert.equal(ui.calls.length, 1);
  ui.field("Vacancy title", ui.cards()[0]).value = "Edited engineer";
  await ui.click("Save selected");
  assert.deepEqual(ui.calls[1], ["save_intake", {item: {title: "Edited engineer", skills: ["Rust"],
    company: "Example", description: "Build tools.", url: "https://hh.ru/vacancy/6", metadata}}]);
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
  assert.equal(ui.calls.length, 1);
});

test("a custom feed is selectable and removable in a newly opened form", async t => {
  installDom(t);
  const storage = new Map();
  globalThis.localStorage = {getItem: key => storage.get(key), setItem: (key, value) => storage.set(key, value)};
  const first = setup(() => {throw new Error("Saving a source must stay local.");});
  first.provider("custom");
  const url = "https://jobs.example/public.xml";
  const sourceLabel = "Public HTTPS URL of an RSS feed, Atom feed or JobPosting page";
  first.field(sourceLabel).value = url;
  first.field("Name for saved source").value = "Our jobs";
  await first.click("Save source");
  const second = setup(() => []);
  second.provider("custom");
  const select = second.field("My sources");
  assert.ok(select.children.some(option => option.value === url && option.textContent === "Our jobs"));
  select.value = url;
  select.onchange();
  assert.equal(second.field(sourceLabel).value, url);
  await second.submit();
  assert.deepEqual(second.calls[0], ["board_vacancies", {provider: "custom", input: url, filter: "", limit: 20}]);
  await second.click("Remove saved source");
  const third = setup(() => []);
  third.provider("custom");
  assert.ok(third.field("My sources").children.every(option => option.value !== url));
});

test("combined feeds keep successes, skip repeated addresses and fill the limit with distinct jobs", async t => {
  installDom(t);
  const feeds = ["first", "unavailable", "overlap", "beyond-limit"].map(id => "https://jobs.example/" + id);
  const jobs = ["Shared", "Another", "Beyond limit"].map((title, id) =>
    ({title, company: "", description: "", skills: [], url: "https://jobs.example/role/" + id}));
  const ui = setup((name, args) => {
    assert.equal(name, "board_vacancies");
    if (args.input === feeds[1]) throw new Error("Недоступно / Temporarily unavailable");
    return (args.input === feeds[0] ? jobs.slice(0, 1) : jobs).slice(0, args.limit);
  });
  ui.provider("custom");
  ui.field("Public HTTPS URL of an RSS feed, Atom feed or JobPosting page").value =
    [feeds[0], feeds[0], ...feeds.slice(1)].join("\n");
  ui.field("Maximum results").value = "2";
  await ui.submit();
  assert.deepEqual(ui.calls.map(([, args]) => args.input), feeds.slice(0, 3));
  assert.deepEqual(ui.cards().map(card => ui.field("Vacancy title", card).value), ["Shared", "Another"]);
  assert.match(ui.status(), /Source errors.*#2.*Temporarily unavailable/);
});
