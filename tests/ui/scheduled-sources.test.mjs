import assert from "node:assert/strict";
import test from "node:test";
import {renderScheduledSources} from "../../desktop/components/scheduled-sources.mjs";

class Element {
  children = [];
  dataset = {};

  constructor(tag) { this.tag = tag; }
  setAttribute() {}
  focus() { document.activeElement = this; }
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
  replaceChildren(...children) {
    if (this.children.some(child => child.contains(document.activeElement))) document.body.focus();
    for (const child of this.children) child.parentElement = undefined;
    this.children = [];
    this.append(...children);
  }
  querySelectorAll(selector) {
    const buttons = tree(this).filter(element => element.tag === "button");
    if (selector === "button.primary") return buttons.filter(button => button.className === "primary");
    assert.equal(selector, "button:not(:disabled)");
    return buttons.filter(button => !button.disabled);
  }
  querySelector(selector) { return this.querySelectorAll(selector)[0]; }
}

const tree = element => [element, ...element.children.flatMap(tree)];
const waitForRender = () => new Promise(resolve => setImmediate(resolve));

test("company boards require a board URL and preserve the filter and schedule when reopened", async t => {
  const body = new Element("body");
  globalThis.document = {body, activeElement: body, createElement: tag => new Element(tag)};
  const content = new Element("main"), toolbar = new Element("header");
  body.append(toolbar, content);
  const sources = [];
  const close = renderScheduledSources({content, toolbar, lang: "en", isCurrent: () => true,
    async invoke(command, args) {
      if (command === "scheduled_sources") return [...sources];
      assert.equal(command, "save_scheduled_source");
      const saved = {...args.source, id: sources.length + 1, mode: "active"};
      sources.push(saved);
      return saved;
    }});
  t.after(() => { close(); delete globalThis.document; });
  await waitForRender();
  const find = predicate => tree(body).find(predicate);
  const click = label => find(el => el.tag === "button" && el.textContent === label).onclick();
  const inputWithLabel = label => find(el => el.tag === "label" && el.textContent === label).children[0];
  const filterInput = () => find(el => el.textContent === "Text in title, description or location (optional)")
    .parentElement.children.find(el => el.tag === "input");
  for (const [provider, brand, host] of [
    ["greenhouse", "Greenhouse", "job-boards.greenhouse.io"],
    ["lever", "Lever", "jobs.eu.lever.co"],
    ["ashby", "Ashby", "jobs.ashbyhq.com"],
  ]) {
    click("Add source");
    const select = inputWithLabel("Source");
    assert.ok(select.children.some(option => option.value === provider && option.textContent === brand));
    select.value = provider;
    select.onchange();
    const url = find(el => el.type === "url");
    assert.equal(url.required, true);
    assert.ok(url.parentElement.children.some(el => el.textContent === "Company job board URL"));
    const form = find(el => el.tag === "form");
    let invalid = false;
    url.reportValidity = () => { invalid = true; };
    await form.onsubmit({preventDefault() {}});
    assert.equal(invalid, true);
    url.value = `https://${host}/example`;
    filterInput().value = "  PHP  ";
    inputWithLabel("Interval in minutes").value = "90";
    inputWithLabel("Maximum jobs per check").value = "10";
    assert.ok(find(el => el.textContent?.includes("Matching jobs will appear in New vacancies")));
    await form.onsubmit({preventDefault() {}});
    await waitForRender();
    const {id, ...source} = sources.at(-1);
    assert.deepEqual(source, {provider, name: "", query: url.value, filter: "PHP", interval: 90, limit: 10, mode: "active"});
    const card = find(el => el.dataset.sourceKey === `${provider}-${id}`);
    tree(card).find(el => el.dataset.action === "settings").onclick();
    assert.equal(find(el => el.type === "url").value, url.value);
    assert.equal(filterInput().value, "PHP");
    assert.equal(inputWithLabel("Maximum jobs per check").value, 10);
    click("Back to sources");
    await waitForRender();
  }
});

test("company directory requires opt-in per provider and keeps the board URL draft when toggled", async t => {
  const body = new Element("body");
  globalThis.document = {body, activeElement: body, createElement: tag => new Element(tag)};
  const content = new Element("main"), toolbar = new Element("header");
  body.append(toolbar, content);
  const sources = [];
  const close = renderScheduledSources({content, toolbar, lang: "en", isCurrent: () => true,
    async invoke(command, args) {
      if (command === "scheduled_sources") return [...sources];
      assert.equal(command, "save_scheduled_source");
      const saved = {...args.source, id: sources.length + 1, mode: "active"};
      sources.push(saved);
      return saved;
    }});
  t.after(() => { close(); delete globalThis.document; });
  await waitForRender();
  const find = predicate => tree(body).find(predicate);
  const click = label => find(el => el.tag === "button" && el.textContent === label).onclick();
  const directory = () => find(el => el.textContent === "Search the company directory").parentElement.children[0];
  const select = value => {
    const provider = find(el => el.tag === "select");
    provider.value = value;
    provider.onchange();
  };
  const toggle = checked => {
    directory().checked = checked;
    directory().onchange();
  };
  const submit = () => find(el => el.tag === "form").onsubmit({preventDefault() {}});
  for (const provider of ["greenhouse", "lever", "ashby"]) {
    click("Add source");
    assert.equal(directory().parentElement.hidden, true);
    select(provider);
    assert.equal(directory().parentElement.hidden, false);
    assert.equal(directory().checked, false);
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
    toggle(true);
    select(provider === "lever" ? "ashby" : "lever");
    assert.equal(directory().checked, false);
    toggle(true);
    select("geekjob");
    assert.equal(directory().parentElement.hidden, true);
    assert.equal(directory().checked, false);
    assert.equal(url.disabled, false);
    select(provider);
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
    tree(card).find(el => el.dataset.action === "settings").onclick();
    assert.equal(directory().checked, true);
    assert.equal(directory().disabled, true);
    assert.equal(find(el => el.type === "url").parentElement.hidden, true);
    assert.equal(find(el => el.maxLength === 200).value, "Rust");
    click("Back to sources");
    await waitForRender();
  }
});

test("directory checks show the number of companies processed and preserve generic fetching status", async t => {
  const body = new Element("body");
  globalThis.document = {body, activeElement: body, createElement: tag => new Element(tag)};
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
  t.after(() => { close(); delete globalThis.document; });
  await waitForRender();
  const elements = tree(body);
  assert.ok(elements.some(el => el.textContent === "Каталог компаний"));
  assert.ok(elements.some(el => el.textContent === "Проверка компаний · 3 из 10"));
  assert.ok(elements.some(el => el.tag === "progress" && el.max === 10 && el.value === 3));
  assert.ok(elements.some(el => el.textContent === "Загружаем объявления…"));
});

test("Talanto can schedule the latest jobs without a query and reopen the saved source", async t => {
  const body = new Element("body");
  globalThis.document = {body, activeElement: body, createElement: tag => new Element(tag)};
  const content = new Element("main"), toolbar = new Element("header");
  body.append(toolbar, content);
  const sources = [];
  const close = renderScheduledSources({content, toolbar, lang: "en", isCurrent: () => true,
    async invoke(command, args) {
      if (command === "scheduled_sources") return [...sources];
      assert.equal(command, "save_scheduled_source");
      sources.push({...args.source, id: 1, mode: "active"});
      return sources[0];
    }});
  t.after(() => { close(); delete globalThis.document; });
  await waitForRender();
  const find = predicate => tree(body).find(predicate);
  find(el => el.tag === "button" && el.textContent === "Add source").onclick();
  const select = find(el => el.tag === "select");
  assert.ok(select.children.some(option => option.value === "talanto" && option.textContent === "Talanto"));
  select.value = "talanto";
  select.onchange();
  assert.ok(find(el => el.textContent?.includes("Matching jobs will appear in New vacancies")));
  const query = () => find(el => el.textContent === "Query or search URL").parentElement.children[1];
  assert.equal(query().required, false);
  await find(el => el.tag === "form").onsubmit({preventDefault() {}});
  await waitForRender();
  assert.deepEqual(sources[0], {provider: "talanto", name: "", query: "", filter: "", interval: 60, limit: 20,
    id: 1, mode: "active"});
  find(el => el.dataset.action === "settings").onclick();
  assert.equal(find(el => el.tag === "select").value, "talanto");
  assert.equal(query().value, "");
});

test("scheduled sources preserve the current page, reveal a returning source and clamp after removal", async t => {
  const body = new Element("body");
  globalThis.document = {body, activeElement: body, createElement: tag => new Element(tag)};
  let close;
  t.after(() => { close?.(); delete globalThis.document; });
  const content = new Element("main"), toolbar = new Element("header");
  body.append(toolbar, content);
  let sources = Array.from({length: 21}, (_, index) => ({id: index + 1, provider: "linkedin", mode: "active",
    name: `Example source ${index + 1}`, query: "Rust", interval: 60, pending: 1}));
  let listResponse;
  function mount(returnFocusKey) {
    close?.();
    close = renderScheduledSources({content, toolbar, returnFocusKey, lang: "en", isCurrent: () => true,
      settings: {}, openLinkedInInbox() {}, async invoke(command, args) {
        if (command === "scheduled_sources") return listResponse ?? sources;
        if (command === "save_scheduled_source") {
          const source = {...args.source, id: 1, mode: "paused"};
          sources = [source, ...sources];
          return source;
        }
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
  assert.equal(document.activeElement.textContent, "Sources");
  assert.deepEqual(keys(), ["linkedin-21"]);
  assert.equal(button("Next").disabled, true);

  await click("Pause");
  assert.deepEqual(keys(), ["linkedin-21"]);
  assert.ok(button("Resume"));
  await click("Settings");
  await click("Back to sources");
  await waitForRender();
  assert.deepEqual(keys(), ["linkedin-21"]);
  assert.equal(document.activeElement, button("Settings"));

  mount("linkedin-21");
  await waitForRender();
  assert.deepEqual(keys(), ["linkedin-21"]);
  assert.equal(document.activeElement, button("Review vacancies"));
  await click("Remove source");
  await click("Remove");
  await waitForRender();
  assert.equal(keys().length, 20);
  assert.equal(keys().at(-1), "linkedin-20");
  assert.equal(pager().hidden, true);

  await click("Add source");
  find(element => element.tag === "select").value = "geekjob";
  find(element => element.tag === "select").onchange();
  let finishReload;
  listResponse = new Promise(resolve => { finishReload = resolve; });
  await find(element => element.tag === "form").onsubmit({preventDefault() {}});
  assert.equal(keys()[0], "geekjob-1");
  assert.equal(keys().at(-1), "linkedin-19");
  assert.equal(document.activeElement, button("Settings"));
  finishReload(sources);
  await waitForRender();
  assert.equal(keys()[0], "geekjob-1");
});

test("manual searches report results after navigation, report errors, and ignore cancelled checks", async t => {
  const body = new Element("body");
  globalThis.document = {body, activeElement: body, createElement: tag => new Element(tag)};
  let close;
  t.after(() => { close?.(); delete globalThis.document; });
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
  const body = new Element("body");
  globalThis.document = {body, activeElement: body, createElement: tag => new Element(tag)};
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
  t.after(() => { close(); delete globalThis.document; });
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
  const body = new Element("body");
  globalThis.document = {body, activeElement: body, createElement: tag => new Element(tag)};
  const content = new Element("main"), toolbar = new Element("header");
  body.append(toolbar, content);
  const calls = [];
  const close = renderScheduledSources({content, toolbar, lang: "en", addLinkedIn: true,
    isCurrent: () => true, async invoke(command) { calls.push(command); return []; }});
  t.after(() => { close(); delete globalThis.document; });
  const find = predicate => tree(body).find(predicate);
  assert.equal(find(el => el.tag === "select").value, "linkedin");
  assert.equal(find(el => el.tag === "h1").textContent, "Add source");
  assert.deepEqual(calls, []);
  find(el => el.tag === "button" && el.textContent === "Cancel").onclick();
  await waitForRender();
  assert.deepEqual(calls, ["scheduled_sources"]);
  assert.equal(find(el => el.tag === "h1").textContent, "Scheduled search");
});
