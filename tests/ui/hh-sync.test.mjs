import test from "node:test";
import assert from "node:assert/strict";
import {renderHhSettings} from "../../desktop/components/hh-sync.mjs";

function settings(t) {
  class Element {
    children = [];
    constructor(tag) { this.tag = tag; }
    append(...nodes) { this.children.push(...nodes); }
    replaceChildren(...nodes) { this.children = nodes; }
    setAttribute(key, value) { this[key] = value; }
    focus() { document.activeElement = this; }
    showModal() { this.open = true; }
    close() { this.open = false; }
  }
  const previous = globalThis.document;
  globalThis.document = {createElement: tag => new Element(tag)};
  t.after(() => { globalThis.document = previous; });
  const content = new Element("main");
  const tree = node => [node, ...node.children.flatMap(tree)];
  function all() { return tree(content); }
  const find = predicate => all().find(predicate);
  const button = text => find(node => node.tag === "button" && node.textContent === text);
  const changed = [], opened = [];
  let current = true;
  return {
    render: overrides => renderHhSettings({lang: "en", content, isCurrent: () => current,
      openTracker: () => opened.push("tracker"), onHhChange: state => changed.push(state), ...overrides}),
    leave() { current = false; },
    changed, opened, button, find,
    text: text => find(node => node.textContent === text),
    options: () => all().filter(node => node.type === "checkbox"),
    error: () => find(node => node.role === "alert").textContent,
    status: () => find(node => node.className === "hh-status").textContent,
  };
}

const offline = {connected: false, needsLogin: false, automatic: false, readMessages: false,
  items: [], lastSync: null, changed: 0, partial: false};
const online = {...offline, connected: true, lastSync: 100};
const job = {externalId: "neg-41", hhVacancyId: "412", vacancyId: 98, title: "Engineer", company: "Example",
  status: "Interview", updatedAt: 101, history: [{status: "Viewed", observedAt: 100}],
  messages: [{id: "11", author: "Candidate", text: "<img src=x>\nHello", time: "12:30"}]};

test("sign-in sends only explicit options, even after cancellation", async t => {
  const ui = settings(t);
  const calls = [];
  let cancelled = true;
  await ui.render({lang: "ru", invoke: async (command, args) => {
    calls.push([command, args]);
    if (command === "browser_state") return offline;
    assert.equal(command, "browser_connect");
    if (cancelled) throw Error("Вход отменён. / Sign-in cancelled.");
    return {...online, ...args};
  }});
  const [messages, automatic] = ui.options();
  assert.equal(messages.checked, false);
  assert.equal(automatic.checked, false);
  assert.match(ui.find(node => node.id === "hh-risk").textContent, /ограничить доступ/);
  assert.match(ui.find(node => node.id === messages["aria-describedby"]).textContent, /прочитанные/);
  assert.equal(ui.button("Установить браузер"), undefined);
  assert.deepEqual(calls, [["browser_state", {summaryOnly: true}]]);
  const connect = ui.button("Подключить hh.ru");
  messages.checked = true;
  messages.onchange();
  await Promise.all([connect.onclick(), connect.onclick()]);
  assert.equal(ui.error(), "Вход отменён.");
  assert.equal(messages.checked, true);
  assert.equal(calls.length, 2);
  assert.deepEqual(calls[1], ["browser_connect", {readMessages: true, automatic: false}]);
  cancelled = false;
  await connect.onclick();
  assert.equal(ui.error(), "");
  assert.equal(ui.changed.length, 1);
  assert.equal(connect.hidden, true);
  assert.equal(ui.button("Проверить сейчас").hidden, false);
});

test("manual checks notify the tracker but never display its messages in settings", async t => {
  const ui = settings(t);
  const snapshot = {...online, items: [job], readMessages: true};
  const calls = [];
  const refresh = await ui.render({invoke: async (command, args) => {
    calls.push([command, args]);
    if (command === "browser_state") return online;
    assert.equal(command, "browser_sync");
    return {...snapshot, partial: true, changed: 1};
  }});
  const check = ui.button("Check now");
  await Promise.all([check.onclick(), check.onclick()]);
  assert.deepEqual(calls, [["browser_state", {summaryOnly: true}], ["browser_sync", undefined]]);
  assert.equal(ui.changed[0].items[0], job);
  assert.equal(ui.status(), "Applications updated — 1.");
  assert.equal(ui.find(n => n.textContent?.startsWith("Only part")).hidden, false);
  assert.equal(ui.text("<img src=x>\nHello"), undefined);
  ui.button("Open tracker").onclick();
  assert.deepEqual(ui.opened, ["tracker"]);
  await refresh(snapshot);
  assert.equal(ui.find(n => n.textContent?.startsWith("Only part")).hidden, true);
  ui.leave();
  await refresh(offline);
  assert.equal(ui.button("Connect hh.ru").hidden, true);
});

test("leaving Settings during sign-in still notifies the active tracker", async t => {
  const ui = settings(t);
  let finish;
  await ui.render({invoke: async command => {
    if (command === "browser_state") return offline;
    assert.equal(command, "browser_connect");
    return new Promise(resolve => { finish = resolve; });
  }});
  const login = ui.button("Connect hh.ru").onclick();
  ui.leave();
  finish(online);
  await login;
  assert.deepEqual(ui.changed, [online]);
  assert.equal(ui.button("Connect hh.ru").hidden, false);
});

test("unsaved preferences survive auto-refresh and errors, disconnect clears cached content only on confirmation", async t => {
  const ui = settings(t);
  const cached = {...online, items: [job]};
  let fail = true;
  const calls = [];
  const refresh = await ui.render({invoke: async (command, args) => {
    calls.push([command, args]);
    if (command === "browser_state") return cached;
    if (command === "browser_disconnect") return offline;
    assert.equal(command, "browser_preferences");
    if (fail) throw Error("Не удалось сохранить. / Could not save.");
    return {...cached, ...args};
  }});
  const [, auto] = ui.options();
  auto.checked = true;
  auto.onchange();
  await refresh(cached);
  assert.equal(auto.checked, true);
  assert.equal(ui.button("Check now").disabled, true);
  const save = ui.button("Save settings");
  await save.onclick();
  assert.equal(ui.error(), "Could not save.");
  assert.equal(auto.checked, true);
  fail = false;
  await save.onclick();
  assert.deepEqual(calls.at(-1), ["browser_preferences", {automatic: true, readMessages: false}]);
  assert.equal(save.disabled, true);
  assert.equal(ui.button("Check now").disabled, false);
  ui.button("Disconnect hh.ru").onclick();
  ui.button("Cancel").onclick();
  assert.equal(ui.button("Open tracker").hidden, false);
  assert.equal(calls.length, 3);
  ui.button("Disconnect hh.ru").onclick();
  await ui.button("Disconnect").onclick();
  assert.equal(ui.text("<img src=x>\nHello"), undefined);
  assert.equal(ui.button("Connect hh.ru").hidden, false);
  assert.deepEqual(calls.at(-1), ["browser_disconnect", undefined]);
  assert.deepEqual(ui.changed, [{...cached, automatic: true}, offline]);
});

test("a failed initial load can retry and an expired session keeps cached messages without opening a browser", async t => {
  const ui = settings(t);
  let attempt = 0;
  await ui.render({invoke: async command => {
    if (command === "browser_sync") throw Error("Sign in again");
    assert.equal(command, "browser_state");
    if (!attempt++) throw Error("Disk unavailable");
    return {...online, needsLogin: attempt > 2, items: [job]};
  }});
  assert.equal(ui.error(), "Disk unavailable");
  await ui.button("Retry").onclick();
  assert.equal(ui.error(), "");
  await ui.button("Check now").onclick();
  assert.equal(ui.error(), "Sign in again");
  assert.equal(ui.button("Check now").hidden, true);
  assert.equal(ui.button("Sign in again").hidden, false);
  assert.equal(ui.button("Open tracker").hidden, false);
  assert.equal(attempt, 3);
});

test("a background login error reloads the latest connection state and offers a safe reconnect", async t => {
  const ui = settings(t);
  let attempt = 0;
  const refresh = await ui.render({invoke: async command => {
    if (command === "browser_connect") throw Error("Sign-in cancelled");
    assert.equal(command, "browser_state");
    return {...online, items: [job], needsLogin: attempt++ > 0};
  }});
  await refresh(null, Error("Session expired"));
  assert.equal(ui.error(), "Session expired");
  assert.equal(ui.button("Check now").hidden, true);
  await ui.button("Sign in again").onclick();
  assert.equal(ui.error(), "Sign-in cancelled");
  assert.equal(ui.button("Open tracker").hidden, false);
});

test("a sync arriving during the initial settings read takes precedence over the stale summary", async t => {
  const ui = settings(t);
  let refresh, resolveSummary;
  const render = ui.render({registerHhRefresh: fn => { refresh = fn; },
    invoke: async (command, args) => {
      assert.equal(command, "browser_state");
      assert.deepEqual(args, {summaryOnly: true});
      return new Promise(resolve => { resolveSummary = resolve; });
    }});
  await refresh({...online, items: [job]});
  resolveSummary(offline);
  await render;
  assert.equal(ui.button("Check now").hidden, false);
  assert.equal(ui.button("Connect hh.ru").hidden, true);
  assert.equal(ui.text("<img src=x>\nHello"), undefined);
  assert.deepEqual(ui.changed, []);
});

test("a failed check after leaving settings notifies the active screen of the expired login", async t => {
  const ui = settings(t);
  let reject;
  const reports = [];
  await ui.render({invoke: async command => {
    if (command === "browser_state") return online;
    assert.equal(command, "browser_sync");
    return new Promise((_, fail) => { reject = fail; });
  }, onHhChange: (...args) => reports.push(args)});
  const pending = ui.button("Check now").onclick();
  ui.leave();
  const error = Error("Sign in again");
  reject(error);
  await pending;
  assert.deepEqual(reports, [[null, error]]);
});
