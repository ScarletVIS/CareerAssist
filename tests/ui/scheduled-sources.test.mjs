import assert from "node:assert/strict";
import test from "node:test";
import {renderSourceDirectory} from "../../desktop/components/source-directory.mjs";
import {renderScheduledSources} from "../../desktop/components/scheduled-sources.mjs";

class Element {
  children = [];
  dataset = {};
  value = "";

  constructor(tag) { this.tag = tag; }
  setAttribute(name, value) { this[name] = value; }
  focus(options) { document.activeElement = this; this.preventScroll = options?.preventScroll; }
  scrollIntoView({block}) { this.scrollBlock = block; }
  contains(element) { return tree(this).includes(element); }
  closest(selector) {
    assert.equal(selector, "[data-source-key]");
    return this.dataset.sourceKey ? this : this.parentElement?.closest(selector);
  }
  append(...children) {
    for (const child of children) child.parentElement = this;
    this.children.push(...children);
  }
  prepend(...children) {
    for (const child of children) child.parentElement = this;
    this.children.unshift(...children);
  }
  replaceWith(child) {
    if (this.contains(document.activeElement)) document.body.focus();
    const parent = this.parentElement;
    parent.children[parent.children.indexOf(this)] = child;
    child.parentElement = parent;
    this.parentElement = undefined;
  }
  replaceChildren(...children) {
    if (this.children.some(child => child.contains(document.activeElement))) document.body.focus();
    for (const child of this.children) child.parentElement = undefined;
    this.children = [];
    this.append(...children);
  }
  querySelectorAll(selector) {
    if (selector === "[data-provider]") return tree(this).filter(element => element.dataset.provider);
    const buttons = tree(this).filter(element => element.tag === "button");
    if (selector === "button.primary") return buttons.filter(button => button.className === "primary");
    assert.equal(selector, "button:not(:disabled)");
    return buttons.filter(button => !button.disabled);
  }
  querySelector(selector) { return this.querySelectorAll(selector)[0]; }
}

function installDom(t) {
  const body = new Element("body");
  globalThis.document = {body, activeElement: body, createElement: tag => new Element(tag),
    createElementNS: (_, tag) => new Element(tag)};
  t.after(() => { delete globalThis.document; });
  return body;
}

const tree = element => [element, ...element.children.flatMap(tree)];
const waitForRender = () => new Promise(resolve => setImmediate(resolve));

test("the source list has no toolbar actions and editing an existing source returns to the list", async t => {
  const body = installDom(t);
  const content = new Element("main"), toolbar = new Element("header"), sectionNavigation = new Element("nav");
  body.append(toolbar, sectionNavigation, content);
  const close = renderScheduledSources({content, toolbar, sectionNavigation, lang: "en", isCurrent: () => true,
    openFeeds() {}, openDirectory() {}, async invoke(command) {
      assert.equal(command, "scheduled_sources");
      return [{id: 1, provider: "linkedin", mode: "active", interval: 60, query: "Rust"}];
    }});
  t.after(close);
  await waitForRender();
  const actions = () => tree(toolbar).filter(el => el.tag === "button");
  assert.equal(actions().length, 0);
  assert.equal(sectionNavigation.hidden, false);
  const row = tree(content).find(el => el.dataset.sourceKey === "linkedin-1");
  const group = tree(row).find(el => el.role === "group");
  assert.equal(group["aria-labelledby"], tree(row).find(el => el.tag === "h2").id);
  const labels = {run: "Run now", schedule: "Pause", stop: "Stop", settings: "Settings", remove: "Remove source"};
  for (const [action, label] of Object.entries(labels)) {
    const control = tree(group).find(el => el.dataset.action === action);
    assert.equal(control["aria-label"], label);
    assert.equal(control.title, label);
    const icon = control.children.find(el => el.tag === "svg");
    assert.equal(icon["aria-hidden"], "true");
    assert.ok(icon.children.find(el => el.tag === "path").d);
  }
  tree(group).find(el => el.dataset.action === "settings").onclick();
  assert.equal(sectionNavigation.hidden, true);
  actions().find(el => el.textContent === "Back to sources").onclick();
  await waitForRender();
  assert.equal(sectionNavigation.hidden, false);
  assert.equal(actions().length, 0);
  assert.equal(document.activeElement, tree(content).find(el => el.dataset.action === "settings"));
});

function sourceCreation(t, content, toolbar, sources, overrides = {}) {
  let close;
  t.after(() => close?.());
  const context = {content, toolbar, lang: "en", isCurrent: () => true,
    async invoke(command, args) {
      if (command === "scheduled_sources") return [...sources];
      assert.equal(command, "save_scheduled_source");
      const saved = {...args.source, id: sources.length + 1, mode: "active"};
      sources.push(saved);
      return saved;
    },
    onSourceSaved(saved) {
      close = renderScheduledSources({...context, addedSourceKey: saved.provider + "-" + saved.id});
    }, ...overrides};
  return () => {
    close?.();
    renderSourceDirectory(context);
  };
}

test("the unified directory searches sites, companies, feeds and channels and preserves each draft", async t => {
  const body = installDom(t);
  const content = new Element("main"), toolbar = new Element("header");
  body.append(toolbar, content);
  const calls = [];
  sourceCreation(t, content, toolbar, [], {async invoke(command) {
    calls.push(command);
    if (command === "scheduled_sources") return [];
    if (command === "get_profile") return {role: "", skills: []};
    assert.fail(command);
  }})();
  const find = predicate => tree(content).find(predicate);
  const provider = id => find(el => el.dataset.provider === id);
  const group = key => find(el => el.dataset.group === key).onclick();
  const query = find(el => el.type === "search");
  const search = value => { query.value = value; query.oninput(); };
  assert.equal(toolbar.children.length, 1);
  assert.equal(toolbar.children[0].textContent, "Scheduled search");
  assert.equal(provider("hh")["aria-pressed"], "true");
  assert.equal(content.querySelectorAll("[data-provider]").length, 13);
  const request = find(el => el.placeholder === "For example, PHP developer");
  request.value = "Backend developer";
  search("lever");
  assert.deepEqual(content.querySelectorAll("[data-provider]").map(el => el.dataset.provider), ["lever"]);
  provider("lever").onclick();
  assert.equal(find(el => el.type === "checkbox").checked, true);
  group("feeds");
  assert.deepEqual(content.querySelectorAll("[data-provider]").map(el => el.dataset.provider), ["wwr", "himalayas-rss", "custom"]);
  const feed = find(el => el.placeholder === "For example, Backend");
  feed.value = "Rust";
  group("sites");
  assert.equal(find(el => el.placeholder === "For example, PHP developer").value, request.value);
  group("feeds");
  assert.equal(find(el => el.placeholder === "For example, Backend").value, "Rust");
  assert.deepEqual(calls, []);
  group("all");
  search("@phpdevjob");
  await waitForRender();
  const check = find(el => el.type === "checkbox");
  check.checked = true;
  check.onchange();
  const filter = find(el => el.tag === "textarea");
  filter.value = "PHP";
  group("companies");
  group("telegram");
  assert.equal(find(el => el.tag === "textarea").value, "PHP");
  assert.ok(find(el => el.textContent === "Channels selected · 1"));
  assert.deepEqual(calls, ["scheduled_sources", "get_profile"]);
});

test("Himalayas site and RSS keep separate drafts and the saved search reopens without AI", async t => {
  const body = installDom(t);
  const content = new Element("main"), toolbar = new Element("header"), sources = [];
  body.append(toolbar, content);
  sourceCreation(t, content, toolbar, sources)();
  const find = predicate => tree(content).find(predicate);
  const search = find(el => el.type === "search");
  search.value = "Himalayas";
  search.oninput();
  const [site, rss] = content.querySelectorAll("[data-provider]");
  assert.equal(site.dataset.provider, "himalayas");
  assert.equal(rss.dataset.provider, "himalayas-rss");
  site.onclick();
  const query = () => find(el => el.textContent === "Query or search URL").children[0];
  assert.equal(query().required, false);
  assert.equal(query().placeholder, "https://himalayas.app/jobs");
  assert.ok(find(el => el.textContent?.includes("Matching jobs will appear in your collection")));
  const url = "https://himalayas.app/jobs?q=Rust";
  query().value = url;
  rss.onclick();
  assert.ok(find(el => el.textContent === "https://himalayas.app/jobs/rss"));
  site.onclick();
  assert.equal(query().value, url);
  await find(el => el.tag === "form").onsubmit({preventDefault() {}});
  await waitForRender();
  assert.deepEqual(sources, [{provider: "himalayas", name: "", query: url, filter: "", interval: 60, limit: 20,
    id: 1, mode: "active"}]);
  const row = find(el => el.dataset.sourceKey === "himalayas-1");
  assert.ok(tree(row).some(el => el["data-source-icon"] === "himalayas"));
  find(el => el.dataset.action === "settings").onclick();
  assert.ok(find(el => el.tag === "h2" && el.textContent === "Himalayas"));
  assert.equal(query().value, url);
});

test("save failure retains the site form and allows resubmission without duplicates", async t => {
  installDom(t);
  const content = new Element("main"), toolbar = new Element("header");
  const calls = [];
  let done;
  sourceCreation(t, content, toolbar, [], {
    async invoke(command, args) {
      calls.push([command, args]);
      if (calls.length === 1) throw new Error("fixture failure");
      return {...args.source, id: 42};
    },
    onSourceSaved(row) { done = row; },
  })();
  const form = tree(content).find(el => el.tag === "form");
  const query = tree(form).find(el => el.type === "text");
  const submit = () => form.onsubmit({preventDefault() {}});
  query.value = " PHP ";
  await submit();
  assert.ok(tree(form).some(el => el.role === "alert" && el.textContent.includes("fixture failure")));
  assert.equal(query.value, " PHP ");
  await Promise.all([submit(), submit()]);
  assert.equal(calls.length, 2);
  assert.deepEqual(calls[1], ["save_scheduled_source", {source: {
    provider: "hh", id: null, name: "", query: "PHP", filter: "", interval: 60, limit: 20,
  }}]);
  assert.equal(done.id, 42);
});

test("company boards require a board URL and preserve the filter and schedule when reopened", async t => {
  const body = installDom(t);
  const content = new Element("main"), toolbar = new Element("header");
  body.append(toolbar, content);
  const sources = [];
  const addSource = sourceCreation(t, content, toolbar, sources);
  const find = predicate => tree(body).find(predicate);
  const click = label => find(el => el.tag === "button" && el.textContent === label).onclick();
  const inputWithLabel = label => find(el => el.tag === "label" && el.textContent === label).children[0];
  const filterInput = () => find(el => el.maxLength === 200);
  for (const [provider, brand, host] of [
    ["greenhouse", "Greenhouse", "job-boards.greenhouse.io"],
    ["lever", "Lever", "jobs.eu.lever.co"],
    ["ashby", "Ashby", "jobs.ashbyhq.com"],
  ]) {
    addSource();
    const row = find(el => el.dataset.provider === provider);
    assert.ok(tree(row).some(el => el.textContent === brand));
    row.onclick();
    const directory = find(el => el.type === "checkbox");
    directory.checked = false;
    directory.onchange();
    const url = find(el => el.type === "url");
    assert.equal(url.required, true);
    assert.ok(url.parentElement.textContent === "Company job board URL");
    const form = find(el => el.tag === "form");
    let invalid = false;
    url.reportValidity = () => { invalid = true; };
    await form.onsubmit({preventDefault() {}});
    assert.equal(invalid, true);
    url.value = `https://${host}/example`;
    filterInput().value = "  PHP  ";
    inputWithLabel("Interval in minutes").value = "90";
    inputWithLabel("Maximum jobs per check").value = "10";
    assert.ok(find(el => el.textContent?.includes("Matching jobs will appear in your collection")));
    await form.onsubmit({preventDefault() {}});
    await waitForRender();
    const {id, ...source} = sources.at(-1);
    assert.deepEqual(source, {provider, name: "", query: url.value, filter: "PHP", interval: 90, limit: 10, mode: "active"});
    const card = find(el => el.dataset.sourceKey === `${provider}-${id}`);
    const edit = tree(card).find(el => el.dataset.action === "settings");
    assert.equal(document.activeElement, edit);
    edit.onclick();
    assert.equal(find(el => el.type === "url").value, url.value);
    assert.equal(filterInput().value, "PHP");
    assert.equal(inputWithLabel("Maximum jobs per check").value, 10);
    click("Back to sources");
    await waitForRender();
  }
});

test("company directory is the default and keeps a separate board URL draft for each provider", async t => {
  const body = installDom(t);
  const content = new Element("main"), toolbar = new Element("header");
  body.append(toolbar, content);
  const sources = [];
  const addSource = sourceCreation(t, content, toolbar, sources);
  const find = predicate => tree(body).find(predicate);
  const click = label => find(el => el.tag === "button" && el.textContent === label).onclick();
  const directory = () => find(el => el.textContent === "Search the company directory").parentElement.children[0];
  const select = value => find(el => el.dataset.provider === value).onclick();
  const toggle = checked => {
    directory().checked = checked;
    directory().onchange();
  };
  const submit = () => find(el => el.tag === "form").onsubmit({preventDefault() {}});
  for (const provider of ["greenhouse", "lever", "ashby"]) {
    addSource();
    assert.ok(!find(el => el.textContent === "Search the company directory"));
    select(provider);
    assert.equal(directory().checked, true);
    toggle(false);
    const url = find(el => el.type === "url");
    url.value = "catalog:ats-directory";
    const count = sources.length;
    await submit();
    assert.equal(sources.length, count);
    url.value = "https://example.org/jobs";
    toggle(true);
    assert.equal(url.required, false);
    assert.equal(url.disabled, true);
    assert.equal(url.parentElement.hidden, true);
    assert.ok(find(el => el.textContent?.includes("up to 10 companies")));
    toggle(false);
    assert.equal(url.value, "https://example.org/jobs");
    assert.equal(url.required, true);
    assert.equal(url.disabled, false);
    select(provider === "lever" ? "ashby" : "lever");
    assert.equal(directory().checked, true);
    select("geekjob");
    assert.ok(!find(el => el.textContent === "Search the company directory"));
    select(provider);
    assert.equal(directory().checked, false);
    assert.equal(find(el => el.type === "url").value, "https://example.org/jobs");
    toggle(true);
    const filter = find(el => el.maxLength === 200);
    filter.value = "  Rust  ";
    await submit();
    await waitForRender();
    const {id, ...saved} = sources.at(-1);
    assert.deepEqual(saved, {provider, name: "", query: "catalog:ats-directory", filter: "Rust",
      interval: 60, limit: 20, mode: "active"});
    const card = find(el => el.dataset.sourceKey === `${provider}-${id}`);
    assert.ok(tree(card).some(el => el.textContent === "Company directory · Rust"));
    const edit = tree(card).find(el => el.dataset.action === "settings");
    assert.equal(document.activeElement, edit);
    edit.onclick();
    assert.equal(directory().checked, true);
    assert.equal(directory().disabled, true);
    assert.equal(find(el => el.type === "url").parentElement.hidden, true);
    assert.equal(find(el => el.maxLength === 200).value, "Rust");
    click("Back to sources");
    await waitForRender();
  }
});

test("directory checks show the number of companies processed and preserve generic fetching status", async t => {
  const body = installDom(t);
  const content = new Element("main"), toolbar = new Element("header");
  body.append(toolbar, content);
  const source = {provider: "lever", mode: "active", running: true, interval: 60};
  const close = renderScheduledSources({content, toolbar, lang: "ru", isCurrent: () => true,
    async invoke() {
      return [
        {...source, id: 1, query: "catalog:ats-directory", progress: {phase: "fetching", processed: 3, total: 10}},
        {...source, id: 2, query: "https://jobs.lever.co/example", progress: {phase: "fetching", processed: 0}},
      ];
    }});
  t.after(close);
  await waitForRender();
  const elements = tree(body);
  assert.ok(elements.some(el => el.textContent === "Каталог компаний"));
  assert.ok(elements.some(el => el.textContent === "Проверка компаний · 3 из 10"));
  assert.ok(elements.some(el => el.tag === "progress" && el.max === 10 && el.value === 3));
  assert.ok(elements.some(el => el.textContent === "Загружаем объявления…"));
});

test("source queues count all pages, follow progress and let a waiting channel be stopped", async t => {
  const body = installDom(t);
  const content = new Element("main"), toolbar = new Element("header");
  body.append(toolbar, content);
  let poll, delay;
  t.mock.method(globalThis, "setTimeout", (callback, ms) => { poll = callback; delay = ms; });
  const channel = (id, phase) => ({id, provider: "telegram", query: `https://t.me/example_${id}`,
    mode: "active", interval: 60, running: true, progress: {phase}, pending: 5});
  let sources = Array.from({length: 300}, (_, i) => channel(i + 1, "waitingFetch"));
  sources[1] = channel(2, "waitingAnalysis");
  sources[2] = channel(3, "saving");
  sources[298] = channel(299, "fetching");
  sources[299] = channel(300, "analyzing");
  const close = renderScheduledSources({content, toolbar, lang: "ru", isCurrent: () => true,
    settings: {telegramAnalysisEnabled: () => true}, async invoke(command, args) {
      if (command === "scheduled_sources") return sources;
      assert.equal(command, "set_scheduled_source_mode");
      assert.deepEqual(args, {provider: "telegram", id: 1, mode: "stopped"});
      const stopped = {...sources[0], mode: "stopped", running: false, progress: null};
      sources = [stopped, ...sources.slice(1)];
      return stopped;
    }});
  t.after(close);
  await waitForRender();
  const summary = () => tree(content).find(el => el["aria-label"] === "Очереди источников").children
    .map(group => group.children.map(el => el.textContent));
  const row = id => tree(tree(content).find(el => el.dataset.sourceKey === `telegram-${id}`));
  const mode = id => row(id).find(el => el.className === "scheduled-mode").textContent;
  const action = name => row(1).find(el => el.dataset.action === name);
  assert.equal(delay, 1000);
  assert.deepEqual(summary(), [["Загрузка", "В работе 1 · В очереди 296"], ["ИИ-разбор", "В работе 1 · В очереди 1"]]);
  assert.equal(mode(1), "Ждёт загрузки");
  assert.equal(mode(2), "Ждёт ИИ-разбора");
  assert.ok(!row(1).some(el => el.tag === "progress"));
  assert.equal(action("run").disabled, true);
  assert.equal(action("stop").disabled, false);
  await action("stop").onclick();
  assert.equal(mode(1), "Остановлен");
  assert.equal(summary()[0][1], "В работе 1 · В очереди 295");

  sources = [sources[0], {...channel(2, "analyzing"), progress: {phase: "analyzing", processed: 1, total: 5}}];
  await poll();
  assert.deepEqual(summary(), [["Загрузка", "В работе 0 · В очереди 0"], ["ИИ-разбор", "В работе 1 · В очереди 0"]]);
  assert.ok(row(2).some(el => el.tag === "progress" && el.max === 5 && el.value === 1));
  sources = [sources[0], {...channel(2, "fetching"), analysisProgress: {phase: "waitingAnalysis"}}];
  await poll();
  assert.deepEqual(summary(), [["Загрузка", "В работе 1 · В очереди 0"], ["ИИ-разбор", "В работе 0 · В очереди 1"]]);
  assert.ok(row(2).some(el => el.textContent === "Ждёт ИИ-разбора"));
  sources = sources.map(source => ({...source, running: false, progress: null}));
  await poll();
  assert.deepEqual(summary(), []);
  assert.equal(delay, 3000);
});

test("polling keeps the reading position and focused control when the clipped row above changes", async t => {
  const body = installDom(t);
  const content = new Element("main"), toolbar = new Element("header");
  body.append(toolbar, content);
  let poll, finish;
  t.mock.method(globalThis, "setTimeout", callback => { poll = callback; });
  const sources = Array.from({length: 21}, (_, i) => ({
    id: i + 1, provider: "hh", mode: "active", query: "Rust", interval: 60,
  }));
  const row = id => tree(content).find(el => el.dataset.sourceKey === `hh-${id}`);
  const close = renderScheduledSources({content, toolbar, lang: "en", isCurrent: () => true,
    invoke: () => new Promise(resolve => { finish = resolve; })});
  t.after(close);
  finish(sources);
  await waitForRender();

  globalThis.window = {scrollY: 200, innerHeight: 400, scrollBy({top}) { this.scrollY += top; }};
  t.after(() => { delete globalThis.window; });
  // Row 15 starts above the viewport. Its progress bar adds 40 px before row 16.
  Element.prototype.getBoundingClientRect = function () {
    const index = Number(this.dataset.sourceKey.slice(3)) - 1;
    const expanded = tree(row(15)).some(el => el.tag === "progress");
    const top = index * 60 + (expanded && index >= 15 ? 40 : 0) - window.scrollY;
    return {top, bottom: top + 60 + (expanded && index === 14 ? 40 : 0)};
  };
  t.after(() => { delete Element.prototype.getBoundingClientRect; });
  const control = row(16).querySelector("button:not(:disabled)");
  control.focus();
  const update = poll();
  window.scrollY = 880;
  const running = sources.map(source => source.id === 15
    ? {...source, running: true, progress: {phase: "fetching"}} : source);
  finish(running);
  await update;
  assert.equal(window.scrollY, 920);
  assert.equal(row(16).getBoundingClientRect().top, 20);
  assert.equal(document.activeElement, control);
  assert.ok(content.contains(control));

  const complete = poll();
  finish(sources);
  await complete;
  assert.equal(window.scrollY, 880);
  assert.equal(document.activeElement, control);
});

test("a manual check on a paused schedule shows its queue until it starts", async t => {
  const body = installDom(t);
  const content = new Element("main"), toolbar = new Element("header");
  body.append(toolbar, content);
  let poll;
  t.mock.method(globalThis, "setTimeout", callback => { poll = callback; });
  let phase = "waitingFetch";
  const close = renderScheduledSources({content, toolbar, lang: "en", isCurrent: () => true,
    async invoke() {
      return [{id: 1, provider: "hh", mode: "paused", interval: 60, query: "Rust", running: true, progress: {phase}}];
    }});
  t.after(close);
  await waitForRender();
  const has = text => tree(content).some(el => el.textContent === text);
  assert.ok(has("Waiting to fetch") && has("Fetching") && has("Active 0 · Queued 1"));
  phase = "waitingAnalysis";
  await poll();
  assert.ok(has("Waiting for AI") && has("AI analysis"));
  assert.ok(!has("Fetching postings…"));
  phase = "analyzing";
  await poll();
  assert.ok(has("Analyzing postings…") && has("Active 1 · Queued 0"));
  assert.ok(has("Resume"));
});

test("Talanto can schedule the latest jobs without a query and reopen the saved source", async t => {
  const body = installDom(t);
  const content = new Element("main"), toolbar = new Element("header");
  body.append(toolbar, content);
  const sources = Array.from({length: 20}, (_, i) => ({
    id: i + 1, provider: "linkedin", mode: "active", interval: 60, query: "Rust",
  }));
  const addSource = sourceCreation(t, content, toolbar, sources);
  const find = predicate => tree(body).find(predicate);
  addSource();
  find(el => el.dataset.provider === "talanto").onclick();
  assert.ok(find(el => el.textContent?.includes("Matching jobs will appear in your collection")));
  const query = () => find(el => el.textContent === "Query or search URL").children[0];
  assert.equal(query().required, false);
  await find(el => el.tag === "form").onsubmit({preventDefault() {}});
  await waitForRender();
  assert.deepEqual(sources.at(-1), {provider: "talanto", name: "", query: "", filter: "", interval: 60, limit: 20,
    id: 21, mode: "active"});
  const edit = find(el => el.dataset.action === "settings");
  assert.equal(edit.closest("[data-source-key]").dataset.sourceKey, "talanto-21");
  assert.equal(document.activeElement, edit);
  edit.onclick();
  assert.ok(find(el => el.tag === "h2" && el.textContent === "Talanto"));
  assert.equal(query().value, "");
});

test("scheduled sources preserve the current page, reveal a returning source and clamp after removal", async t => {
  const body = installDom(t);
  let close;
  t.after(() => close?.());
  const content = new Element("main"), toolbar = new Element("header");
  body.append(toolbar, content);
  let sources = Array.from({length: 21}, (_, index) => ({id: index + 1, provider: "linkedin", mode: "active",
    name: `Example source ${index + 1}`, query: "Rust", interval: 60, pending: 1}));
  function mount({returnFocusKey, addedSourceKey} = {}) {
    close?.();
    close = renderScheduledSources({content, toolbar, returnFocusKey, addedSourceKey,
      lang: "en", isCurrent: () => true,
      settings: {}, openLinkedInInbox() {}, async invoke(command, args) {
        if (command === "scheduled_sources") return sources;
        assert.equal(args.id, 21);
        assert.equal(args.provider, "linkedin");
        if (command === "set_scheduled_source_mode") {
          const source = {...sources.at(-1), mode: args.mode};
          sources = [...sources.slice(0, -1), source];
          return source;
        }
        assert.equal(command, "remove_scheduled_source");
        sources = sources.slice(0, -1);
      }});
  }
  const find = predicate => tree(body).find(predicate);
  const button = label => find(element => element.tag === "button" && element.textContent === label);
  const keys = () => tree(content).filter(element => element.dataset.sourceKey).map(element => element.dataset.sourceKey);
  const pager = () => find(element => element.tag === "nav");
  async function click(label) {
    const control = button(label);
    assert.ok(control, `Expected ${label} button`);
    assert.ok(!control.disabled, `Expected ${label} button to be enabled`);
    control.focus();
    await control.onclick();
  }

  mount();
  await waitForRender();
  assert.equal(keys().length, 20);
  assert.equal(keys().at(-1), "linkedin-20");
  assert.equal(button("Previous").disabled, true);
  const pages = tree(pager()).find(element => element.tag === "select");
  pages.focus();
  pages.value = "2";
  pages.onchange();
  assert.equal(document.activeElement["aria-label"], "Sources");
  assert.equal(document.activeElement.scrollBlock, "start");
  assert.deepEqual(keys(), ["linkedin-21"]);
  assert.equal(button("Next").disabled, true);

  await click("Pause");
  assert.deepEqual(keys(), ["linkedin-21"]);
  assert.equal(button("Resume")["aria-label"], "Resume");
  await click("Settings");
  await click("Back to sources");
  await waitForRender();
  assert.deepEqual(keys(), ["linkedin-21"]);
  assert.equal(document.activeElement, button("Settings"));

  mount({returnFocusKey: "linkedin-21"});
  await waitForRender();
  assert.deepEqual(keys(), ["linkedin-21"]);
  assert.equal(document.activeElement, button("Review vacancies"));
  await click("Remove source");
  await click("Remove");
  await waitForRender();
  assert.equal(keys().length, 20);
  assert.equal(keys().at(-1), "linkedin-20");
  assert.equal(pager().hidden, true);

  sources.splice(17, 0, {id: 1, provider: "geekjob", query: "Rust", mode: "active", interval: 60});
  mount({addedSourceKey: "geekjob-1"});
  await waitForRender();
  assert.equal(keys()[17], "geekjob-1");
  assert.equal(keys().length, 20);
  assert.equal(document.activeElement.closest("[data-source-key]").dataset.sourceKey, "geekjob-1");
  assert.equal(document.activeElement.dataset.action, "settings");
  assert.equal(document.activeElement.preventScroll, false);
});

test("manual searches report results after navigation, report errors, and ignore cancelled checks", async t => {
  const body = installDom(t);
  let close;
  t.after(() => close?.());
  const content = new Element("main"), toolbar = new Element("header");
  body.append(toolbar, content);
  const source = {id: 7, provider: "linkedin", mode: "active", name: "Backend", query: "Rust", interval: 30};
  const completions = [];
  let check;
  function mount() {
    close?.();
    close = renderScheduledSources({content, toolbar, lang: "en", isCurrent: () => true,
      onScanComplete: result => completions.push(result),
      async invoke(command) {
        if (command === "scheduled_sources") return [source];
        if (command === "set_scheduled_source_mode") return {...source, mode: "stopped"};
        assert.equal(command, "scan_scheduled_source");
        return check();
      }});
    return waitForRender();
  }
  const click = label => {
    const action = tree(content).find(element => element.tag === "button" && element.textContent === label);
    assert.ok(action && !action.disabled, `Expected enabled ${label} button`);
    return action.onclick();
  };

  await mount();
  let finish;
  check = () => new Promise(resolve => { finish = resolve; });
  const pending = click("Run now");
  close();
  const partial = {source, found: 3, imported: 1, linkedinReady: 2, error: "Partial result"};
  finish({...partial, cancelled: false});
  await pending;
  assert.deepEqual(completions, [partial]);

  await mount();
  check = () => { throw new Error("Connection failed"); };
  await click("Run now");
  assert.deepEqual(completions.at(-1), {source, error: "Connection failed"});

  const empty = {source, found: 0, imported: 0, linkedinReady: 0, error: null};
  check = () => ({...empty, cancelled: false});
  await click("Run now");
  assert.deepEqual(completions.at(-1), empty);

  check = () => new Promise(resolve => { finish = resolve; });
  const cancelled = click("Run now");
  await click("Stop");
  // Cancellation is identified by the backend even if the source view was replaced meanwhile.
  finish({...empty, cancelled: true});
  await cancelled;
  assert.equal(completions.length, 3);
});

test("LinkedIn shows background download progress and a 429 deadline across scheduler polls", async t => {
  const body = installDom(t);
  const content = new Element("main"), toolbar = new Element("header");
  body.append(toolbar, content);
  let now = 1800000000, poll;
  t.mock.method(Date, "now", () => now * 1000);
  t.mock.method(globalThis, "setTimeout", callback => { poll = callback; });
  let source = {id: 7, provider: "linkedin", mode: "active", name: "Backend", query: "Rust",
    interval: 30, nextRun: now + 1800, lastFound: 20, pending: 20, linkedinMissing: 20};
  const close = renderScheduledSources({content, toolbar, lang: "en", isCurrent: () => true,
    openLinkedInInbox() {}, async invoke(command) {
      assert.equal(command, "scheduled_sources");
      return [source];
    }});
  t.after(close);
  await waitForRender();
  const find = predicate => tree(content).find(predicate);
  const count = label => find(el => el.tag === "dt" && el.textContent === label)?.parentElement.children[1].textContent;
  const cooldown = () => find(el => el.className === "scheduled-cooldown")?.textContent;
  assert.equal(count("Awaiting descriptions"), "20");
  assert.equal(cooldown(), undefined);

  source = {...source, linkedinMissing: 14, blockedUntil: now + 120};
  await poll();
  const until = new Intl.DateTimeFormat("en", {dateStyle: "short", timeStyle: "short"}).format(source.blockedUntil * 1000);
  assert.ok(cooldown().includes(until));
  assert.match(cooldown(), /HTTP 429.*background description downloads/);
  assert.equal(count("In queue"), "20");
  assert.equal(count("Awaiting descriptions"), "14");
  assert.equal(find(el => el.dataset.action === "run").disabled, false);
  assert.equal(find(el => el.dataset.action === "review").disabled, false);

  now = source.blockedUntil;
  await poll();
  assert.equal(cooldown(), undefined);
  assert.equal(find(el => el.className === "scheduled-mode").textContent, "Scheduled");
  source = {...source, linkedinMissing: 0, blockedUntil: null, lastError: "LinkedIn ответил HTTP 429. / LinkedIn returned HTTP 429."};
  await poll();
  assert.equal(count("Awaiting descriptions"), "0");
  assert.ok(find(el => el.textContent?.includes("waiting period has ended")));
  source = {...source, lastError: null, pending: 0};
  await poll();
  assert.equal(count("Awaiting descriptions"), undefined);
});

test("LinkedIn from platform settings opens an unsaved search and allows cancellation", async t => {
  const body = installDom(t);
  const content = new Element("main"), toolbar = new Element("header");
  body.append(toolbar, content);
  const calls = [];
  renderSourceDirectory({content, toolbar, lang: "en", initialProvider: "linkedin",
    isCurrent: () => true, async invoke(command) { calls.push(command); return []; }});
  const find = predicate => tree(body).find(predicate);
  assert.equal(find(el => el.dataset.provider === "linkedin")["aria-pressed"], "true");
  assert.equal(find(el => el.tag === "h2").textContent, "LinkedIn");
  assert.equal(find(el => el.tag === "h1").textContent, "Scheduled search");
  find(el => el.dataset.group === "sites").onclick();
  assert.equal(find(el => el.tag === "h2").textContent, "hh.ru");
  assert.deepEqual(calls, []);
});

test("LinkedIn schedules require an explicit account mode and keep recommendations separate from the query", async t => {
  const body = installDom(t);
  const content = new Element("main"), toolbar = new Element("header");
  body.append(toolbar, content);
  const sources = [];
  const add = sourceCreation(t, content, toolbar, sources, {initialProvider: "linkedin"});
  const find = predicate => tree(content).find(predicate);
  const field = label => find(el => el.tag === "label" && el.textContent === label).children[0];
  const mode = () => field("LinkedIn mode");
  const query = () => field("Query or search URL");
  const choose = value => { mode().value = value; mode().onchange(); };
  const submit = () => find(el => el.tag === "form").onsubmit({preventDefault() {}});
  add();
  assert.equal(mode().value, "public");
  assert.deepEqual(mode().children.map(el => el.value), ["public", "account", "recommendations"]);
  query().value = " Rust ";
  choose("recommendations");
  assert.ok(find(el => el.textContent?.includes("without opening a browser window")));
  assert.equal(query().required, false);
  assert.equal(query().disabled, true);
  assert.equal(query().parentElement.hidden, true);
  choose("account");
  assert.equal(query().value, " Rust ");
  assert.equal(query().required, true);
  assert.equal(query().disabled, false);
  assert.equal(query().parentElement.hidden, false);
  await submit();
  await waitForRender();
  assert.equal(sources[0].linkedinMode, "account");
  assert.equal(sources[0].query, "Rust");
  assert.ok(find(el => el.textContent === "Search with account · Rust"));
  add();
  query().value = "Unused draft";
  choose("recommendations");
  await submit();
  await waitForRender();
  assert.equal(sources[1].linkedinMode, "recommendations");
  assert.equal(sources[1].query, "");
  assert.ok(find(el => el.tag === "small" && el.textContent === "LinkedIn recommendations"));
  const row = find(el => el.dataset.sourceKey === "linkedin-2");
  tree(row).find(el => el.dataset.action === "settings").onclick();
  assert.equal(mode().value, "recommendations");
  assert.equal(mode().disabled, true);
  assert.equal(query().parentElement.hidden, true);
  assert.ok(find(el => el.textContent?.includes("Add a new source")));
});

test("old LinkedIn schedules can switch from public to account without editing the query or losing a failed draft", async t => {
  installDom(t);
  const content = new Element("main"), toolbar = new Element("header");
  let source = {provider: "linkedin", id: 3, query: "Rust", mode: "active", interval: 60, limit: 6};
  const saves = [];
  const close = renderScheduledSources({content, toolbar, lang: "en", isCurrent: () => true,
    async invoke(command, args) {
      if (command === "scheduled_sources") return [source];
      assert.equal(command, "save_scheduled_source");
      saves.push(args.source);
      if (saves.length === 1) throw Error("Войдите в LinkedIn. / Sign in to LinkedIn.");
      source = {...source, ...args.source};
      return source;
    }});
  t.after(close);
  const find = predicate => tree(content).find(predicate);
  await waitForRender();
  assert.ok(find(el => el.textContent === "Public search · Rust"));
  find(el => el.dataset.action === "settings").onclick();
  const mode = find(el => el.tag === "select");
  const query = find(el => el.value === "Rust");
  assert.equal(mode.value, "public");
  assert.deepEqual(mode.children.map(option => option.value), ["public", "account"]);
  assert.equal(query.readOnly, true);
  mode.value = "account";
  mode.onchange();
  const submit = () => find(el => el.tag === "form").onsubmit({preventDefault() {}});
  await submit();
  assert.ok(find(el => el.textContent === "Sign in to LinkedIn."));
  assert.equal(mode.value, "account");
  assert.equal(query.value, "Rust");
  await submit();
  assert.deepEqual(saves[1], {id: 3, provider: "linkedin", name: "", query: "Rust", filter: "",
    interval: 60, limit: 6, linkedinMode: "account"});
  await waitForRender();
  assert.ok(find(el => el.textContent === "Search with account · Rust"));
  find(el => el.dataset.action === "settings").onclick();
  const reopened = find(el => el.tag === "select");
  assert.equal(reopened.value, "account");
  reopened.value = "public";
  reopened.onchange();
  await submit();
  assert.equal(saves.at(-1).linkedinMode, "public");
});

test("a delayed list never steals focus from another control after adding a source", async t => {
  const body = installDom(t);
  const content = new Element("main"), toolbar = new Element("header"), other = new Element("button");
  body.append(toolbar, content, other);
  let finish;
  const close = renderScheduledSources({content, toolbar, lang: "en", addedSourceKey: "hh-1",
    isCurrent: () => true, invoke: () => new Promise(resolve => { finish = resolve; })});
  t.after(close);
  other.focus();
  finish([{id: 1, provider: "hh", query: "PHP", interval: 60, mode: "active"}]);
  await waitForRender();
  assert.equal(document.activeElement, other);
});

test("turning off Telegram analysis survives navigating away before the save finishes", async t => {
  const body = installDom(t);
  const content = new Element("main"), toolbar = new Element("header");
  body.append(toolbar, content);
  const changes = [];
  const source = {provider: "telegram", id: 12, interval: 60, limit: 20, query: "https://t.me/sample", mode: "active"};
  let finish;
  const close = renderScheduledSources({content, toolbar, lang: "en", isCurrent: () => true,
    settings: {telegramAnalysisEnabled: () => true, setTelegramAnalysis: (...args) => changes.push(args)},
    async invoke(command) {
      if (command === "scheduled_sources") return [source];
      assert.equal(command, "save_scheduled_source");
      return new Promise(resolve => { finish = resolve; });
    }});
  t.after(close);
  await waitForRender();
  tree(content).find(el => el.dataset.action === "settings").onclick();
  const toggle = tree(content).find(el => el.type === "checkbox");
  assert.equal(toggle.checked, true);
  toggle.checked = false;
  const pending = tree(content).find(el => el.tag === "form").onsubmit({preventDefault() {}});
  close();
  content.replaceChildren();
  finish(source);
  await pending;
  assert.deepEqual(changes, [[12, false]]);
  assert.deepEqual(content.children, []);
});
