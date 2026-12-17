import test from "node:test";
import assert from "node:assert/strict";
import {loadLinkedInJobs, openLinkedInJobs, renderLinkedInSettings} from "../../desktop/components/linkedin-account.mjs";
import {renderBrowserSetup} from "../../desktop/components/browser-settings.mjs";

function screen(t) {
  class Element {
    children = [];
    constructor(tag) { this.tag = tag; }
    append(...nodes) { this.children.push(...nodes); }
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
  const find = predicate => tree(content).find(predicate);
  let current = true;
  const ctx = {lang: "en", content, isCurrent: () => current};
  return {
    render: overrides => renderLinkedInSettings({...ctx, ...overrides}),
    setup: overrides => renderBrowserSetup({...ctx, ...overrides}),
    leave() { current = false; },
    button: label => find(node => node.tag === "button" && node.textContent === label),
    find,
    error: () => find(node => node.role === "alert").textContent,
    status: () => find(node => node.role === "status").textContent,
  };
}

const offline = {connected: false, needsLogin: false};
const online = {connected: true, needsLogin: false};

test("only confirmed setup installs Chromium and a failed installation can be retried", async t => {
  const ui = screen(t);
  const calls = [];
  ui.setup({lang: "ru", invoke: async command => {
    calls.push(command);
    if (calls.length === 1) throw Error("Сбой сети. / Network unavailable.");
  }});
  const install = ui.button("Установить браузер");
  install.onclick();
  assert.equal(document.activeElement, ui.button("Отмена"));
  const description = ui.find(node => node.id === "browser-install-description").textContent;
  assert.match(description, /скачает.*uv.*Python/);
  assert.match(description, /Системный Python останется без изменений/);
  ui.button("Отмена").onclick();
  assert.deepEqual(calls, []);
  install.onclick();
  await ui.button("Установить").onclick();
  assert.equal(ui.error(), "Сбой сети.");
  assert.equal(install.disabled, false);
  install.onclick();
  await ui.button("Установить").onclick();
  assert.equal(ui.status(), "Браузер установлен.");
  assert.equal(ui.error(), "");
  assert.deepEqual(calls, ["browser_install", "browser_install"]);
});

test("English setup explains optional downloads and keeps manual commands available", async t => {
  const ui = screen(t);
  ui.setup({invoke: async () => {}});
  assert.match(ui.find(node => node.tag === "code").textContent, /pip install playwright==.*\npython -m playwright install chromium/);
  const install = ui.button("Install browser");
  install.onclick();
  const description = ui.find(node => node.id === "browser-install-description").textContent;
  assert.match(description, /download.*uv.*Python/);
  assert.match(description, /system Python.*unchanged/);
  const pending = ui.button("Install").onclick();
  assert.equal(install.disabled, true);
  assert.match(ui.status(), /Python.*Playwright.*Chromium/);
  await pending;
  assert.equal(ui.status(), "Browser installed.");
  assert.equal(install.disabled, false);
});

test("one LinkedIn profile, explicit actions, independent public search and confirmed removal", async t => {
  const ui = screen(t);
  const calls = [];
  let finish;
  await ui.render({lang: "ru", invoke: async (command, args) => {
    calls.push([command, args]);
    if (command === "linkedin_browser_open") return new Promise(resolve => { finish = resolve; });
    if (command === "linkedin_browser_connect") return online;
    return offline;
  }, openLinkedInSearch: () => calls.push("schedule"), openLinkedInIntake: () => calls.push("search")});
  const connect = ui.button("Подключить LinkedIn");
  const jobs = ui.button("Смотреть вакансии");
  const remove = ui.button("Отключить LinkedIn");
  assert.equal(connect.hidden, false);
  assert.equal(jobs.hidden, true);
  assert.equal(remove.hidden, true);
  assert.match(ui.find(el => el.id === connect["aria-describedby"]).textContent, /ограничить доступ/);
  ui.button("Поиск вакансий").onclick();
  ui.button("Настроить поиск").onclick();
  await Promise.all([connect.onclick(), connect.onclick()]);
  assert.equal(jobs.hidden, false);
  assert.equal(connect.hidden, true);
  assert.equal(remove.hidden, false);
  const pending = jobs.onclick();
  assert.equal(jobs.disabled, true);
  assert.equal(remove.disabled, true);
  assert.match(ui.status(), /Закройте окно/);
  await jobs.onclick();
  finish(online);
  await pending;
  assert.equal(remove.disabled, false);
  remove.onclick();
  assert.equal(document.activeElement, ui.button("Отмена"));
  ui.button("Отмена").onclick();
  assert.equal(calls.length, 5);
  remove.onclick();
  await ui.button("Отключить").onclick();
  assert.equal(connect.hidden, false);
  assert.equal(jobs.hidden, true);
  assert.deepEqual(calls, [
    ["linkedin_browser_state", undefined], "search", "schedule",
    ["linkedin_browser_connect", undefined], ["linkedin_browser_open", {input: ""}],
    ["linkedin_browser_disconnect", undefined],
  ]);
});

test("Jobs forwards an explicit input and a pending browser remains visible when Settings opens", async t => {
  const ui = screen(t);
  const calls = [], messages = [], errors = [], states = [];
  let finish;
  const invoke = async (command, args) => {
    calls.push([command, args]);
    return new Promise(resolve => { finish = resolve; });
  };
  const input = "https://www.linkedin.com/jobs/view/123";
  const options = {invoke, lang: "en", input, onStatus: text => messages.push(text),
    onState: state => states.push(state), onError: error => errors.push(error)};
  const pending = openLinkedInJobs(options);
  const ready = ui.render({invoke});
  assert.match(ui.status(), /Close the window/);
  await openLinkedInJobs(options);
  assert.match(errors[0], /Finish the current LinkedIn/);
  assert.deepEqual(calls, [["linkedin_browser_open", {input}]]);
  finish(online);
  await Promise.all([pending, ready]);
  assert.equal(messages.at(-1), "");
  assert.deepEqual(states, [online]);
  assert.equal(ui.button("Browse jobs").hidden, false);
  assert.equal(ui.button("Disconnect LinkedIn").disabled, false);
});

test("a rejected session reloads account state and offers a new login, never an automatic retry", async t => {
  const ui = screen(t);
  const calls = [];
  await ui.render({invoke: async command => {
    calls.push(command);
    if (command === "linkedin_browser_open") throw Error("Требуется вход. / Please sign in.");
    if (command === "linkedin_browser_connect") throw Error("Отменено. / Cancelled.");
    return calls.length === 1 ? online : {...online, needsLogin: true};
  }});
  await ui.button("Browse jobs").onclick();
  assert.equal(ui.error(), "Please sign in.");
  assert.equal(ui.button("Browse jobs").hidden, true);
  const retry = ui.button("Sign in to LinkedIn again");
  assert.equal(retry.hidden, false);
  await retry.onclick();
  assert.equal(ui.error(), "Cancelled.");
  assert.equal(ui.button("Disconnect LinkedIn").hidden, false);
  assert.deepEqual(calls, ["linkedin_browser_state", "linkedin_browser_open", "linkedin_browser_state",
    "linkedin_browser_connect", "linkedin_browser_state"]);
});

test("Settings observes an ongoing import and refreshes the connection even after partial results", async t => {
  const ui = screen(t);
  const calls = [], errors = [];
  let finish;
  const invoke = async command => {
    calls.push(command);
    if (command === "linkedin_browser_state") return {...online, needsLogin: true};
    return new Promise(resolve => { finish = resolve; });
  };
  const args = {input: "", limit: 2, recommendations: true};
  const pending = loadLinkedInJobs(invoke, "en", args);
  const ready = ui.render({invoke});
  assert.match(ui.status(), /Loading LinkedIn jobs/);
  await openLinkedInJobs({invoke, lang: "en", onError: message => errors.push(message)});
  assert.match(errors[0], /Finish the current LinkedIn/);
  await assert.rejects(loadLinkedInJobs(invoke, "en", args), /Finish the current LinkedIn/);
  const data = {rows: [{title: "Engineer"}], message: "Sign in again"};
  finish(data);
  assert.deepEqual(await pending, data);
  await ready;
  assert.equal(ui.status(), "");
  assert.equal(ui.button("Sign in to LinkedIn again").hidden, false);
  assert.deepEqual(calls, ["linkedin_browser_vacancies", "linkedin_browser_state"]);
});

test("lost initial state can be retried, and navigating away ignores late replies", async t => {
  const ui = screen(t);
  let attempt = 0;
  let finish;
  await ui.render({invoke: async command => {
    assert.equal(command, "linkedin_browser_state");
    if (!attempt++) throw Error("Read failed");
    return new Promise(resolve => { finish = resolve; });
  }});
  assert.equal(ui.error(), "Read failed");
  assert.equal(ui.button("Retry").hidden, false);
  const retry = ui.button("Retry").onclick();
  ui.leave();
  finish(online);
  await retry;
  assert.equal(ui.button("Browse jobs").hidden, true);
});
