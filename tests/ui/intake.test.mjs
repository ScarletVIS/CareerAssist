import assert from "node:assert/strict";
import test from "node:test";
import {renderIntake} from "../../desktop/components/intake.mjs";
import {renderTelegramChannels} from "../../desktop/components/telegram-channels.mjs";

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

function setup(respond, aiPreferences, inboxChannel) {
  const content = new Element("section"), toolbar = new Element("div"), calls = [];
  let active = true, refreshes = 0;
  renderIntake({content, toolbar, lang: "en", aiPreferences, inboxChannel, isCurrent: () => active, back() {}, refresh: () => {refreshes++;},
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
  assert.deepEqual(ui.calls[1], ["save_intake", {
    item: {title: "Edited engineer", skills: ["Rust"], company: "Example", description: "Build tools.", url: "https://hh.ru/vacancy/6", metadata},
    original: {title: "Engineer", skills: ["Rust"], company: "Example", description: "Build tools.", url: "https://hh.ru/vacancy/6", metadata},
  }]);
});

test("Telegram inbox saves reviewed posts and dismisses the original links of other selected posts", async t => {
  installDom(t);
  const rows = [
    {title: "Engineer", company: "", skills: [], description: "Build tools.", url: "https://t.me/example_jobs/14"},
    {title: "Announcement", company: "", skills: [], description: "Community news.", url: "https://t.me/example_jobs/13"},
  ];
  const ui = setup(command => {
    if (command === "telegram_inbox") return rows;
    if (command === "save_intake") return {id: 4, existing: false};
    assert.equal(command, "dismiss_telegram_posts");
  }, undefined, "example_jobs");
  await ui.submit();
  const [vacancy, announcement] = ui.cards();
  const checkbox = root => ui.find(el => el.type === "checkbox", root);
  await ui.click("Clear selection");
  checkbox(vacancy).checked = true;
  ui.field("Vacancy title", vacancy).value = "Platform engineer";
  await ui.click("Save selected");
  checkbox(announcement).checked = true;
  ui.field("Source link", announcement).value = "";
  await ui.click("Dismiss selected");
  assert.deepEqual(ui.calls, [
    ["telegram_inbox", {channel:"example_jobs"}],
    ["save_intake", {item: {...rows[0], title:"Platform engineer"}, original: rows[0]}],
    ["dismiss_telegram_posts", {channel:"example_jobs", urls:[rows[1].url]}],
  ]);
  assert.equal(checkbox(announcement).disabled, true);
});

test("channel settings keep the in-flight draft locked and open the persisted review queue", async t => {
  installDom(t);
  t.mock.method(globalThis, "setTimeout", () => {});
  const content = new Element("section"), toolbar = new Element("div");
  const calls = [];
  let rows = [], finish, opened;
  await renderTelegramChannels({content, toolbar, lang:"en", isCurrent: () => true,
    back() {}, openInbox: channel => { opened = channel; },
    invoke: async (name, args) => {
      calls.push([name, args]);
      if (name === "telegram_channels") return rows;
      assert.equal(name, "save_telegram_channel");
      return new Promise(resolve => { finish = resolve; });
    }});
  const find = (tag, label) => tree(content).find(element => element.tag === tag && element.textContent === label);
  const address = find("label", "Public channel").children[0];
  const interval = find("label", "Check interval in minutes").children[0];
  const filter = find("label", "Phrase in post text (optional)").children[0];
  address.value = "@Example_Jobs";
  interval.value = "20";
  filter.value = "Engineer";
  const saving = tree(content).find(element => element.tag === "form").onsubmit({preventDefault() {}});
  assert.equal(address.disabled, true);
  assert.equal(filter.disabled, true);
  assert.deepEqual(calls[1], ["save_telegram_channel", {input:"@Example_Jobs", intervalMinutes:20,
    filter:"Engineer", enabled:true}]);
  rows = [{channel:"example_jobs", intervalMinutes:20, filter:"Engineer", enabled:true, pending:1}];
  finish(rows[0]);
  await saving;
  assert.equal(address.disabled, false);
  find("button", "Review posts · 1").onclick();
  assert.equal(opened, "example_jobs");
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

test("LinkedIn searches without credentials and saves only selected vacancies after preview", async t => {
  installDom(t);
  const vacancies = [
    {title: "Backend developer", company: "Example", description: "Build web services.", skills: [],
      url: "https://www.linkedin.com/jobs/view/123"},
    {title: "Platform engineer", company: "Sample", description: "", skills: [],
      url: "https://www.linkedin.com/jobs/view/456"},
  ];
  let attempts = 0;
  const ui = setup(command => {
    if (command === "save_intake") return {id: 1, existing: false};
    if (++attempts === 1) throw new Error("Выдача недоступна / Public search is unavailable");
    return {rows: vacancies, message: "Загружена часть результатов / Showing partial results"};
  });
  ui.provider("linkedin");
  const source = ui.field("Source");
  assert.ok(source.children.some(option => option.value === "linkedin" && option.textContent === "LinkedIn"));
  assert.ok(!tree(source.closest("form")).some(el => el.type === "password"));
  const query = ui.field("Keywords or LinkedIn jobs search URL");
  query.value = "https://www.linkedin.com/jobs/search/?keywords=Rust&f_WT=2";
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
  assert.equal(ui.field("Source link", first).value, vacancies[0].url);
  assert.equal(ui.field("Source link", second).value, vacancies[1].url);
  await ui.click("Clear selection");
  ui.find(el => el.type === "checkbox", second).checked = true;
  await ui.click("Save selected");
  assert.deepEqual(ui.calls, [search, search, ["save_intake", {item: vacancies[1]}]]);
  assert.equal(ui.refreshes(), 1);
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
  ui.field("Keywords or LinkedIn jobs search URL").value = "Rust";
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
    id: null, input: "Rust", intervalMinutes: 90, limit: 100, enabled: true,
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
  assert.deepEqual(ui.calls.at(-2)[1], {id: 8, input: "Rust", intervalMinutes: 90, limit: 100, enabled: true});
  ui.click("Remove search");
  assert.ok(search);
  await ui.click("Confirm removal");
  assert.equal(search, undefined);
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
