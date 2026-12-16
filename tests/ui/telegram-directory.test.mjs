import assert from "node:assert/strict";
import {readFileSync} from "node:fs";
import test from "node:test";
import {telegramDirectory, telegramCategories} from "../../desktop/components/telegram-directory-data.mjs";
import {createTelegramDirectory, searchProfile, telegramSearchOffer} from "../../desktop/components/telegram-directory.mjs";
import {displayTelegramFilter, saveTelegramFilter} from "../../desktop/components/telegram-filter.mjs";

test("directory contains unique public handles with categories and evidence", () => {
  const docs = readFileSync(new URL("../../docs/telegram-directory.md", import.meta.url), "utf8");
  const bundled = readFileSync(new URL("../../desktop/components/telegram-directory-data.mjs", import.meta.url), "utf8");
  assert.ok(telegramDirectory.length >= 50 && telegramDirectory.length <= 500);
  assert.equal(new Set(telegramDirectory.map(item => item.channel)).size, telegramDirectory.length);
  for (const {name, channel, category} of telegramDirectory) {
    assert.match(channel, /^[a-z][a-z0-9_]{4,31}$/);
    // The native preview command checks this exact entry prefix before opening the system browser.
    assert.ok(bundled.includes(`{channel: "${channel}",`));
    assert.ok(name.trim() && [...name].length <= 120);
    assert.ok(telegramCategories[category].ru && telegramCategories[category].en);
    assert.ok(docs.includes(`https://t.me/s/${channel})`));
    assert.match(docs.toLowerCase(), new RegExp(`https://t[.]me/${channel}/[0-9]+`));
  }
});

test("editing an old literal phrase does not reinterpret the saved filter as alternatives", () => {
  const text = "Go | Python";
  const alternatives = "Go\u001fPython";
  assert.equal(saveTelegramFilter(text, text), text);
  assert.equal(saveTelegramFilter(text), alternatives);
  assert.equal(displayTelegramFilter(alternatives), text);
  assert.equal(saveTelegramFilter(text, alternatives), alternatives);
});

class Element {
  children = [];
  value = "";
  constructor(tag) { this.tag = tag; }
  setAttribute(name, value) { this[name] = value; }
  append(...children) {
    for (const child of children) child.parentElement = this;
    this.children.push(...children);
  }
  replaceChildren(...children) { this.children = []; this.append(...children); }
  prepend(...children) { this.children.unshift(...children); }
  focus() { document.activeElement = this; }
}

const tree = el => [el, ...el.children.flatMap(tree)];
const profile = {name: "Test", role: " Developer ", summary: "secret", skills: ["Python"],
  details: {contacts: [{value: "private"}], positions: [{title: " Backend ", level: "senior"}]}};
const aiPreferences = {provider: "ollama", models: {ollama: "fixture"}};

function setup(t, overrides = {}) {
  globalThis.document = {createElement: tag => new Element(tag), createElementNS: (_, tag) => new Element(tag)};
  t.after(() => { delete globalThis.document; });
  const content = new Element("main"), calls = [], analysis = [], added = [];
  const ctx = {content, lang: "en", isCurrent: () => true,
    settings: {setTelegramAnalysis: (...args) => analysis.push(args)}, onAdded: n => added.push(n),
    aiPreferences, async invoke(command, args) {
      calls.push([command, args]);
      if (command === "get_profile") return profile;
      if (command === "scheduled_sources") return [{provider: "telegram", mode: "paused",
        query: "https://t.me/" + telegramDirectory[0].channel}];
      if (command === "ai_telegram_search_filter") return "Python | Django";
      if (command === "add_telegram_sources") return [{id: 55}];
      if (command === "open_telegram_directory_channel") return;
      assert.fail(command);
    }, ...overrides};
  const rows = new Element("div"), tools = new Element("div"), detail = new Element("div"), busy = [];
  content.append(tools, rows, detail);
  let directory, active;
  function selectProvider(id) {
    active = id;
    detail.replaceChildren(directory.panel(id === "own"));
  }
  function render(query = "", telegramTab = true) {
    tools.replaceChildren();
    rows.replaceChildren();
    if (!telegramTab) rows.append(new Element("button"));
    return directory.render({tools, rows, query, telegramTab, active});
  }
  function create() {
    directory = createTelegramDirectory({...ctx, selectProvider, setBusy: flag => busy.push(flag),
      showTelegram() { selectProvider("telegram"); render(); }});
  }
  function start() {
    create();
    selectProvider("telegram");
    return render();
  }
  const find = text => tree(content).find(el => el.textContent === text);
  const field = name => {
    const label = find(name);
    if (label?.htmlFor) return tree(detail).find(el => el.id === label.htmlFor);
    return label?.children[0] ?? tree(content).find(el => el["aria-label"] === name);
  };
  const submit = () => tree(detail).find(el => el.tag === "form").onsubmit({preventDefault() {}});
  return {ctx, calls, added, analysis, busy, find, field, submit, create, start, rows, render, selectProvider};
}

test("the directory loads lazily and appends matching channels after other search results", async t => {
  const {create, calls, render, rows, find} = setup(t, {lang: "ru"});
  create();
  await render("no-such-channel", false);
  assert.equal(calls.length, 0);
  const query = "@" + telegramDirectory[1].channel;
  await render(query, false);
  assert.equal(rows.children[0].tag, "button");
  assert.deepEqual(calls.map(([name]) => name), ["scheduled_sources", "get_profile"]);
  assert.ok(!find("Выбрать все"));
  const check = tree(rows).find(el => el.type === "checkbox");
  check.checked = true;
  check.onchange();
  assert.equal(document.activeElement, check);
  assert.ok(find("Выбрано каналов · 1"));
  find("Показать выбранные").onclick();
  assert.equal(tree(rows).filter(el => el.tag === "a").length, 1);
  find("Все каналы").onclick();
  assert.equal(tree(rows).filter(el => el.tag === "a").length, telegramDirectory.length);
  assert.equal(calls.length, 2);
});

test("failed loading can be retried, with the same form restored after a switch", async t => {
  const {ctx, start, find, field, selectProvider} = setup(t);
  const invoke = ctx.invoke;
  let fail = true;
  ctx.invoke = async (cmd, args) => {
    if (fail && cmd === "get_profile") throw new Error("Profile unavailable");
    return invoke(cmd, args);
  };
  await start();
  assert.ok(find("Profile unavailable"));
  fail = false;
  await find("Retry").onclick();
  field("Phrases in post text").value = "Rust";
  find("Custom channel").parentElement.onclick();
  assert.equal(field("Phrases in post text").value, "");
  field("Public channel URL").value = "https://t.me/example";
  selectProvider("telegram");
  assert.equal(field("Phrases in post text").value, "Rust");
  find("Custom channel").parentElement.onclick();
  assert.equal(field("Public channel URL").value, "https://t.me/example");
});

test("a custom channel supports AI suggestions and saves through the duplicate-safe batch command", async t => {
  const {start, find, calls, added, analysis, busy, field, submit} = setup(t);
  await start();
  find("Custom channel").parentElement.onclick();
  const link = field("Public channel URL");
  link.value = "https://t.me/not_a_channel/123";
  await submit();
  assert.ok(find("Enter a public Telegram channel URL."));
  assert.equal(calls.length, 2);
  link.value = "https://t.me/s/Example_Jobs/";
  field("Search name · optional").value = " Example ";
  field("Posts per batch").value = "15";
  await find("Suggest with AI").onclick();
  assert.equal(field("Phrases in post text").value, "Python | Django");
  assert.equal(calls[2][0], "ai_telegram_search_filter");
  await submit();
  assert.deepEqual(calls[3], ["add_telegram_sources", {channels: [{channel: "example_jobs", name: "Example"}],
    interval: 60, filter: "Python | Django", limit: 15}]);
  assert.deepEqual(added, [1]);
  assert.deepEqual(busy, [true, false]);
  assert.deepEqual(analysis, [[55, true]]);
});

test("a duplicate custom channel keeps the former analysis choice and draft", async t => {
  const {ctx, start, find, field, submit, added, analysis, busy} = setup(t);
  const invoke = ctx.invoke;
  ctx.invoke = async (command, args) => command === "add_telegram_sources" ? [] : invoke(command, args);
  await start();
  find("Custom channel").parentElement.onclick();
  const link = "https://t.me/" + telegramDirectory[0].channel;
  field("Public channel URL").value = link;
  await submit();
  assert.equal(field("Public channel URL").value, link);
  assert.ok(find("Channels already connected. Existing settings were kept."));
  assert.deepEqual([added, analysis], [[], []]);
  assert.deepEqual(busy, [true, false]);
});

test("channel links show only the source icon and handle, keeping the platform accessible", async t => {
  const {start, ctx} = setup(t);
  await start();
  const links = tree(ctx.content).filter(el => el.tag === "a");
  assert.equal(links.length, telegramDirectory.length);
  links.forEach((link, index) => {
    const [badge, handle] = link.children;
    assert.equal(badge.className, "vacancy-source-badge");
    assert.equal(badge.children[0]["data-source-icon"], "telegram");
    assert.equal(badge.children[0]["aria-hidden"], "true");
    assert.equal(badge.children.length, 1);
    assert.equal(link["aria-label"], "Telegram @" + telegramDirectory[index].channel);
    assert.equal(handle.textContent, "@" + telegramDirectory[index].channel);
    assert.equal(link.href, "https://t.me/s/" + telegramDirectory[index].channel);
  });
});

test("preview opens the selected handle through the native browser and keeps the draft on failure", async t => {
  const {start, ctx, calls, find, field} = setup(t);
  const invoke = ctx.invoke;
  let fail = true;
  ctx.invoke = async (cmd, args) => {
    const result = await invoke(cmd, args);
    if (fail && cmd === "open_telegram_directory_channel") throw new Error("browser unavailable");
    return result;
  };
  await start();
  const link = tree(ctx.content).find(el => el.tag === "a");
  field("Phrases in post text").value = "Rust";
  let prevented = false;
  await link.onclick({preventDefault() { prevented = true; }});
  assert.ok(prevented);
  assert.deepEqual(calls.at(-1), ["open_telegram_directory_channel", {channel: telegramDirectory[0].channel}]);
  assert.ok(find("browser unavailable"));
  assert.equal(field("Phrases in post text").value, "Rust");
  fail = false;
  await link.onclick({preventDefault() {}});
  assert.ok(!find("browser unavailable"));
});

for (const value of ["", "101"]) {
  test(`disabling AI ignores a hidden batch limit of ${JSON.stringify(value)}`, async t => {
    const {start, calls, find, field, submit, analysis} = setup(t);
    await start();
    find("Select all").onclick();
    const limit = field("Posts per batch");
    limit.value = value;
    const toggle = find("Analyze posts with AI").parentElement.children[0];
    toggle.checked = false;
    toggle.onchange();
    assert.ok(limit.disabled);
    await submit();
    assert.equal(calls.at(-1)[0], "add_telegram_sources");
    assert.equal(calls.at(-1)[1].limit, 20);
    assert.deepEqual(analysis, [[55, false]]);
  });
}

test("onboarding offers AI only after profile entry and previews the whole unsaved directory before confirmation", async t => {
  const {start, ctx, calls, added, analysis, find, field, submit, selectProvider} = setup(t);
  const empty = {role: " ", skills: []};
  assert.equal(searchProfile(empty), null);
  assert.equal(searchProfile({...empty, details: {positions: [{title: "QA"}]}}).positions[0], "QA");
  const offer = telegramSearchOffer({...ctx, openDirectory: mode => { ctx.mode = mode; }}, profile);
  assert.equal(calls.length, 0);
  tree(offer).find(item => item.tag === "button").onclick();
  assert.equal(ctx.mode, "suggest");
  await start();
  assert.deepEqual(calls.map(([name]) => name), ["scheduled_sources", "get_profile", "ai_telegram_search_filter"]);
  assert.deepEqual(calls[2][1], {profile: {role: "Developer", skills: ["Python"], positions: ["Backend"]},
    provider: "ollama", language: "en", model: "fixture"});
  assert.equal(field("Phrases in post text").value, "Python | Django");
  assert.ok(find("Channels selected · " + (telegramDirectory.length - 1)));
  field("Phrases in post text").value = "FastAPI | Flask";
  field("Interval, min").value = "90";
  selectProvider("own");
  selectProvider("telegram");
  assert.equal(field("Phrases in post text").value, "FastAPI | Flask");
  assert.equal(calls.length, 3);
  await submit();
  const [, args] = calls[3];
  assert.equal(args.channels.length, telegramDirectory.length - 1);
  assert.ok(args.channels.every(item => item.channel !== telegramDirectory[0].channel));
  assert.deepEqual([args.filter, args.interval, args.limit], ["FastAPI | Flask", 90, 20]);
  assert.deepEqual(analysis, [[55, true]]);
  assert.deepEqual(added, [1]);
});

test("manual selection survives category changes, skips connected sources and retries a failed batch", async t => {
  const {start, render, ctx, calls, field, find, submit, analysis} = setup(t, {aiPreferences: null});
  const invoke = ctx.invoke;
  let fail = true;
  ctx.invoke = (command, args) => {
    if (fail && command === "add_telegram_sources") throw new Error("fixture failure");
    return invoke(command, args);
  };
  await start();
  assert.equal(find("Enable scheduled search").parentElement.disabled, true);
  const category = field("Category");
  category.value = "backend";
  category.onchange();
  find("Select results").onclick();
  category.value = "";
  category.onchange();
  await render("@" + telegramDirectory[0].channel);
  assert.equal(find("Select results").disabled, true);
  field("Phrases in post text").value = "PHP";
  await submit();
  assert.ok(find("fixture failure"));
  fail = false;
  await submit();
  assert.deepEqual(calls.at(-1)[1].channels, telegramDirectory.filter(row => row.category === "backend")
    .map(({channel, name}) => ({channel, name})));
  assert.equal(calls.at(-1)[1].filter, "PHP");
  assert.deepEqual(analysis, [[55, false]]);
});

test("failed AI request keeps the draft and never activates an empty profile search", async t => {
  const {start, ctx, calls, field, find, submit} = setup(t, {mode: "suggest"});
  const invoke = ctx.invoke;
  ctx.invoke = async (cmd, args) => {
    if (cmd === "ai_telegram_search_filter") throw new Error("try again");
    return invoke(cmd, args);
  };
  await start();
  assert.ok(find("try again"));
  await submit();
  assert.equal(calls.length, 2);
  const filter = field("Phrases in post text");
  filter.value = "PHP";
  await find("Suggest with AI").onclick();
  assert.equal(filter.value, "PHP");
  assert.equal(filter.readOnly, false);
  await submit();
  assert.equal(calls.at(-1)[1].filter, "PHP");
});
