import assert from "node:assert/strict";
import {readFileSync} from "node:fs";
import test from "node:test";
import {openSettings, renderSettings} from "../../desktop/components/settings.mjs";
import {catalogV3Exchange} from "../../desktop/components/catalog-v3-exchange.mjs";
import {catalogExchange} from "../../desktop/components/catalog-exchange.mjs";

class Element extends EventTarget {
  children = [];
  value = "";
  dataset = {};
  attributes = {};
  constructor(tagName) { super(); this.tagName = tagName; }
  add(option) { this.append(option); }
  append(...nodes) { this.children.push(...nodes); }
  replaceChildren(...nodes) { this.children = nodes; }
  setAttribute(key, value) { this.attributes[key] = value; }
  focus() { this.focused = true; }
  showModal() { this.open = true; }
  close() { this.open = false; }
  scrollIntoView(options) { this.scrolled = options; }
  querySelector(tagName) { return [...this.walk()].find(node => node.tagName === tagName); }
  *walk() {
    yield this;
    for (const child of this.children) yield* child.walk();
  }
}

function settingsScreen(t) {
  const {document, Option} = globalThis;
  globalThis.document = {createElement: tagName => new Element(tagName)};
  globalThis.Option = class extends Element {
    constructor(text, value) { super("option"); this.textContent = text; this.value = value; }
  };
  t.after(() => Object.assign(globalThis, {document, Option}));
  return (invoke, settings, {lang = "en", recording = false, focusRecording = false, transcription = false, focusTranscription = false, onWhisperInstallComplete,
    focusJobAssist = false, openJobAssist, v3 = false, focusAi = false, onBackup, onCheckUpdates,
    focusGmail = false, syncGmail, openGmail, focusHh = false, registerHhRefresh, openTracker, openLinkedInSearch, focusLinkedIn = false, openLinkedInIntake} = {}) => {
    const content = new Element("main");
    const settingsInvoke = (command, args) => {
      if (!v3 && command === "catalog_v3_status") return Promise.resolve({available:false});
      if (!transcription && command === "interview_whisper_get") return Promise.resolve({supported: false});
      if (!recording && command === "interview_recording_setup") return Promise.resolve({supported: false});
      if (!focusHh && command === "browser_state") return Promise.resolve({connected: false, automatic: false, readMessages: false});
      if (!focusLinkedIn && command === "linkedin_browser_state") return Promise.resolve({connected: false, needsLogin: false});
      if (!syncGmail && command === "gmail_state") return Promise.resolve({connected: false, signInAvailable: false});
      return invoke(command, args);
    };
    const ready = renderSettings({toolbar: new Element("header"), content, lang, invoke: settingsInvoke,
      focusJobAssist, openJobAssist, focusAi, focusRecording, onBackup, onCheckUpdates,
      isCurrent: () => true, settings, focusTranscription, onWhisperInstallComplete, focusGmail, syncGmail, openGmail,
      focusHh, registerHhRefresh, openTracker, openLinkedInSearch, focusLinkedIn, openLinkedInIntake});
    const label = [...content.walk()].find(node => node.textContent === (lang === "en" ? "Codex model" : "Модель Codex"));
    return {codex: label.querySelector("select"), label, content, ready, settingsInvoke};
  };
}

function whisperNodes(view) {
  const card = [...view.content.walk()].find(node => node.tagName === "section" &&
    node.querySelector("h2")?.id === "settings-whisper-title");
  return [...card.walk()];
}

function usageWeek() {
  return Array.from({length: 7}, (_, i) => ({
    date: `2026-01-0${i + 1}`, inputTokens: 0, outputTokens: 0, unreported: 0,
  }));
}

test("AI usage loads on demand, compares local days to the peak and refreshes after a test and on reopening", async t => {
  const screen = settingsScreen(t);
  const days = usageWeek();
  Object.assign(days[0], {inputTokens: 900, outputTokens: 100});
  Object.assign(days[6], {inputTokens: 220, outputTokens: 30});
  const calls = [];
  const invoke = async (command, args) => {
    if (command === "load_ai_preferences") return {provider: "ollama", models: {ollama: "demo"}};
    calls.push([command, args]);
    if (command === "ai_test_connection") { days[6].outputTokens += 5; return; }
    assert.equal(command, "ai_token_usage");
    return days;
  };
  const settings = await openSettings({getItem: () => null}, new Element("html"), invoke);
  const {content, ready} = screen(invoke, settings);
  await ready;
  const find = id => [...content.walk()].find(node => node.id === id);
  const card = [...content.walk()].find(node => node.className?.endsWith(" token-usage"));
  const values = tag => [...card.walk()].filter(node => node.tagName === tag).map(node => node.textContent);
  assert.deepEqual(calls, []);
  find("settings-tab-ai").onclick();
  await Promise.resolve();
  assert.deepEqual(calls, [["ai_token_usage", undefined]]);
  assert.deepEqual(values("strong"), ["250", "1,250"]);
  assert.deepEqual(values("small"), ["Input 220 · Output 30", "Input 1,120 · Output 130"]);
  assert.deepEqual(values("dt"), ["Today", "Last 7 days", "Jan 1", "Jan 2", "Jan 3", "Jan 4", "Jan 5", "Jan 6", "Jan 7"]);
  const bars = [...card.walk()].filter(node => node.tagName === "progress");
  assert.deepEqual(bars.map(bar => bar.value), [1000, 0, 0, 0, 0, 0, 250]);
  assert.ok(bars.every(bar => bar.max === 1000 && bar.attributes["aria-hidden"] === "true"));
  await [...content.walk()].find(node => node.textContent === "Test connection").onclick();
  assert.deepEqual(calls.map(([command]) => command), ["ai_token_usage", "ai_test_connection", "ai_token_usage"]);
  assert.deepEqual(values("strong"), ["255", "1,255"]);
  find("settings-tab-general").onclick();
  days[6].inputTokens += 10;
  find("settings-tab-ai").onclick();
  await Promise.resolve();
  assert.deepEqual(values("strong"), ["265", "1,265"]);
});

test("AI usage distinguishes missing counts, zero usage and read failures, and ignores stale reads", async t => {
  const screen = settingsScreen(t);
  let finish;
  let reads = 0;
  const invoke = async command => {
    if (command === "load_ai_preferences") return null;
    assert.equal(command, "ai_token_usage");
    if (++reads === 1) return new Promise(resolve => { finish = resolve; });
    if (reads === 2) throw Error("private details");
    const days = usageWeek();
    if (reads === 3) {
      days[0].inputTokens = 45;
      days[6].unreported = 2;
    }
    return days;
  };
  const settings = await openSettings({getItem: () => null}, new Element("html"), invoke);
  const {content, ready} = screen(invoke, settings, {lang: "ru", focusAi: true});
  await ready;
  const card = [...content.walk()].find(node => node.className?.endsWith(" token-usage"));
  const status = [...card.walk()].find(node => node.attributes.role === "status");
  const refresh = card.querySelector("button");
  assert.equal(refresh.disabled, true);
  for (const id of ["general", "ai"]) [...content.walk()].find(node => node.id === "settings-tab-" + id).onclick();
  await Promise.resolve();
  assert.match(status.textContent, /Не удалось загрузить расход токенов/);
  assert.equal(refresh.disabled, false);
  await refresh.onclick();
  assert.match(status.textContent, /без данных о токенах за 7 дней — 2/);
  assert.deepEqual([...card.walk()].filter(node => node.tagName === "strong").map(node => node.textContent),
    ["Нет данных", "Не менее 45"]);
  finish(usageWeek());
  await new Promise(setImmediate);
  assert.equal(card.querySelector("strong").textContent, "Нет данных");
  await refresh.onclick();
  assert.match(status.textContent, /расхода пока нет/);
  assert.equal(card.querySelector("strong").textContent, "0");
  assert.ok([...card.walk()].filter(node => node.tagName === "progress").every(bar => bar.max === 1 && bar.value === 0));
});

test("Settings tabs keep edits and switch with arrow keys, Home and End", async t => {
  const screen = settingsScreen(t);
  const calls = [];
  const invoke = async command => {
    if (command === "interview_whisper_get") return {supported: true};
    if (command === "ai_token_usage") return usageWeek();
    if (command === "search_limits") return {fetch:3, analysis:1, telegramDelayMs:1000};
    if (command === "diagnostic_logs") return [];
    assert.equal(command, "load_ai_preferences");
  };
  const settings = await openSettings({getItem: () => null}, new Element("html"), invoke);
  const view = screen(invoke, settings, {transcription: true,
    onBackup: () => calls.push("backup"), onCheckUpdates: () => calls.push("updates")});
  await view.ready;
  const all = [...view.content.walk()];
  const tabs = all.filter(node => node.attributes.role === "tab");
  assert.deepEqual(tabs.map(node => node.textContent), ["General", "Connections", "AI and transcription", "Performance", "Logs"]);
  const checkActive = selected => tabs.forEach((tab, index) => {
    assert.equal(tab.attributes["aria-selected"], String(index === selected));
    assert.equal(tab.tabIndex, index === selected ? 0 : -1);
    const panel = all.find(node => node.id === tab.attributes["aria-controls"]);
    assert.equal(panel.attributes["aria-labelledby"], tab.id);
    assert.equal(panel.hidden, index !== selected);
  });
  checkActive(0);
  all.find(node => node.textContent === "Manage backups").onclick();
  all.find(node => node.textContent === "Check for updates").onclick();
  assert.deepEqual(calls, ["backup", "updates"]);
  const key = (i, key) => tabs[i].onkeydown({key, preventDefault() {}});
  key(0, "ArrowLeft");
  checkActive(4);
  assert.ok(tabs[4].focused);
  key(4, "ArrowLeft");
  checkActive(3);
  assert.ok(tabs[3].focused);
  key(3, "ArrowLeft");
  checkActive(2);
  assert.ok(tabs[2].focused);
  const input = all.find(node => node.id === "settings-whisper-model");
  input.value = "/tmp/unsaved-model";
  input.oninput();
  key(2, "ArrowRight");
  checkActive(3);
  key(3, "ArrowRight");
  checkActive(4);
  key(4, "ArrowRight");
  checkActive(0);
  tabs[1].onclick();
  checkActive(1);
  key(1, "End");
  checkActive(4);
  assert.equal([...view.content.walk()].find(node => node.id === input.id).value, "/tmp/unsaved-model");
  key(4, "Home");
  checkActive(0);
  const direct = screen(invoke, settings, {focusAi: true});
  await direct.ready;
  assert.equal([...direct.content.walk()].find(node => node.id === "settings-panel-ai").hidden, false);
});

test("Performance loads on demand, keeps unsaved edits and reopens with saved limits", async t => {
  const screen = settingsScreen(t);
  const calls = [];
  let saved = {fetch: 3, analysis: 1, telegramDelayMs: 1000};
  let fail = true;
  const invoke = async (command, args) => {
    if (command === "load_ai_preferences") return null;
    calls.push([command, args]);
    if (command === "search_limits") return saved;
    assert.equal(command, "set_search_limits");
    if (fail) throw Error("Нет доступа / Access denied");
    return saved = args.limits;
  };
  const settings = await openSettings({getItem: () => null}, new Element("html"), invoke);
  async function open() {
    const view = screen(invoke, settings);
    await view.ready;
    const find = id => [...view.content.walk()].find(node => node.id === id);
    const activate = () => find("settings-tab-performance").onclick();
    assert.equal(find("settings-panel-performance").children.length, 0);
    activate();
    await Promise.resolve();
    const panel = find("settings-panel-performance");
    const form = panel.querySelector("form");
    const inputs = [...form.walk()].filter(node => node.tagName === "input");
    return {form, inputs, activate, find, save: form.querySelector("button"),
      submit: () => form.onsubmit({preventDefault() {}}),
      alert: [...panel.walk()].find(node => node.attributes.role === "alert"),
      status: [...panel.walk()].find(node => node.attributes.role === "status")};
  }
  const view = await open();
  const {inputs, save, form} = view;
  assert.deepEqual(inputs.map(input => [input.name, input.value, input.min, input.max, input.step, input.required]),
    [["fetch", "3", 1, 8, 1, true], ["analysis", "1", 1, 4, 1, true], ["telegramDelayMs", "1000", 100, 60000, 1, true]]);
  assert.equal(save.disabled, true);
  inputs[0].value = "8";
  inputs[1].value = "2";
  inputs[2].value = "1500";
  form.oninput();
  view.find("settings-tab-general").onclick();
  view.activate();
  assert.equal(save.disabled, false);
  assert.deepEqual(calls, [["search_limits", undefined]]);
  const saving = view.submit();
  assert.ok(inputs.every(input => input.disabled));
  await view.submit();
  await saving;
  assert.equal(calls.length, 2);
  assert.equal(view.alert.textContent, "Access denied");
  assert.equal(save.disabled, false);
  assert.deepEqual(inputs.map(input => input.value), ["8", "2", "1500"]);
  fail = false;
  await view.submit();
  assert.deepEqual(calls.at(-1), ["set_search_limits", {limits: {fetch: 8, analysis: 2, telegramDelayMs: 1500}}]);
  assert.equal(save.disabled, true);
  assert.equal(view.alert.textContent, "");
  assert.equal(view.status.textContent, "Limits saved.");
  assert.deepEqual((await open()).inputs.map(input => input.value), ["8", "2", "1500"]);
});

test("Performance allows retry after a failed read without overwriting stored limits", async t => {
  const screen = settingsScreen(t);
  let attempts = 0;
  const invoke = async command => {
    if (command === "load_ai_preferences") return null;
    assert.equal(command, "search_limits");
    if (!attempts++) throw Error("Ошибка чтения / Read failed");
    return {fetch: 1, analysis: 2, telegramDelayMs: 500};
  };
  const settings = await openSettings({getItem: () => null}, new Element("html"), invoke);
  const {content, ready} = screen(invoke, settings, {lang: "ru"});
  await ready;
  assert.equal(attempts, 0);
  const find = caption => [...content.walk()].find(node => node.textContent === caption);
  find("Производительность").onclick();
  await Promise.resolve();
  assert.ok(find("Ошибка чтения"));
  assert.equal(find("Сохранить лимиты").disabled, true);
  const retry = find("Загрузить повторно");
  assert.equal(retry.hidden, false);
  await retry.onclick();
  assert.equal(retry.hidden, true);
  assert.equal(find("Ошибка чтения"), undefined);
  assert.equal(attempts, 2);
  assert.equal([...content.walk()].find(node => node.id === "settings-limit-fetch").value, "1");
});

async function exchangeCard(t, respond, lang = "en") {
  const screen = settingsScreen(t);
  const calls = [];
  const invoke = async (command, args) => {
    if (command === "load_ai_preferences") return null;
    calls.push([command, args]);
    return respond(command, args);
  };
  const settings = await openSettings({getItem: () => null}, new Element("html"), invoke);
  const view = screen(invoke, settings, {lang, v3:true, focusJobAssist:true});
  await view.ready;
  const card = [...view.content.walk()].find(el => el.className?.includes("settings-jobassist"));
  const legacy = [...view.content.walk()].find(el => el.className?.includes("settings-legacy-jobassist"));
  const buttons = [...card.walk()].filter(node => node.tagName === "button");
  assert.ok(!card.hidden);
  assert.equal(card.querySelector("h2").textContent, "CareerAssist");
  assert.ok(card.querySelector("h2").focused);
  assert.equal(buttons.length, 2);
  assert.ok(!card.querySelector("input"));
  const state = catalogV3Exchange(view.settingsInvoke);
  t.after(state.prepareRestore);
  return {calls, state, legacy, v2:catalogExchange(view.settingsInvoke),
    labels: () => buttons.map(button => button.textContent),
    has: label => [...card.walk()].some(node => node.textContent === label),
    access:buttons[0], toggle:buttons[1]};
}

test("CareerAssist signs in and toggles automatic exchange on the two-button Settings card", async t => {
  let connected = false;
  const ui = await exchangeCard(t, command => {
    if (command === "catalog_v3_status") return {available:true,connected,remembered:connected,enabled:false};
    if (command === "catalog_v3_login") connected = true;
    if (command === "catalog_v3_logout") connected = false;
    if (command === "catalog_v3_sync") return {imported:2,published:1,skipped:0};
  }, "ru");
  assert.ok(ui.legacy.hidden);
  const initial = ["Авторизоваться в CareerAssist", "Включить обмен вакансиями"];
  assert.deepEqual(ui.labels(), initial);
  assert.ok(ui.toggle.disabled);
  const login = ui.access.onclick();
  assert.equal(ui.access.textContent, "Отменить вход");
  assert.ok(ui.toggle.disabled);
  await login;
  assert.deepEqual(ui.labels(), ["Выйти", initial[1]]);
  assert.equal(ui.toggle.disabled, false);
  assert.equal(ui.toggle.attributes["aria-describedby"], "careerassist-exchange-help");
  assert.deepEqual(ui.calls, [["catalog_v3_status",undefined], ["catalog_v3_login",{lang:"ru"}], ["catalog_v3_status",undefined]]);
  const start = ui.toggle.onclick();
  assert.ok(ui.toggle.disabled && ui.access.disabled);
  await start;
  assert.deepEqual(ui.calls.slice(3), [["catalog_v3_enable",{consent:true}],
    ["catalog_v3_automatic",{enabled:true,consent:true}], ["catalog_v3_sync",undefined]]);
  assert.deepEqual(ui.labels(), ["Выйти", "Отключить обмен вакансиями"]);
  assert.ok(ui.has("Добавлено вакансий — 2, опубликовано — 1."));
  await ui.toggle.onclick();
  assert.equal(ui.calls.at(-1)[0], "catalog_v3_disable");
  assert.deepEqual(ui.labels(), ["Выйти", initial[1]]);
  await ui.access.onclick();
  assert.equal(ui.calls.at(-1)[0], "catalog_v3_logout");
  assert.deepEqual(ui.labels(), initial);
  assert.ok(ui.toggle.disabled);
});

test("saved sign-in can be retried in place and session expiry disables exchange", async t => {
  let online = false;
  const ui = await exchangeCard(t, command => {
    if (command === "catalog_v3_status") return {available:true,connected:online,remembered:true,enabled:false};
    if (command === "catalog_v3_sync") throw "unauthorized";
  });
  assert.deepEqual(ui.labels(), ["Sign out", "Retry connection"]);
  online = true;
  await ui.toggle.onclick();
  assert.deepEqual(ui.labels(), ["Sign out", "Enable vacancy exchange"]);
  assert.deepEqual(ui.calls.map(([name]) => name), ["catalog_v3_status","catalog_v3_status"]);
  await ui.toggle.onclick();
  assert.ok(ui.has("Session expired. Sign in again."));
  assert.deepEqual(ui.labels(), ["Sign in to CareerAssist", "Enable vacancy exchange"]);
  assert.ok(ui.toggle.disabled);
});

test("a failed status check offers a retry and clears the warning on recovery", async t => {
  let checks = 0;
  const ui = await exchangeCard(t, command => {
    if (command === "catalog_v3_status") {
      if (++checks === 1) throw "connection";
      return {available:true,connected:true,remembered:true,enabled:false};
    }
  });
  assert.ok(ui.has("Could not check the connection."));
  assert.equal(ui.access.textContent, "Retry connection");
  assert.ok(ui.toggle.disabled);
  await ui.access.onclick();
  assert.ok(!ui.has("Could not check the connection."));
  assert.deepEqual(ui.labels(), ["Sign out", "Enable vacancy exchange"]);
  assert.deepEqual(ui.calls.map(([name]) => name), ["catalog_v3_status","catalog_v3_status"]);
});

test("restore forgets offline sign-in and warns if the saved connection could not be removed", async t => {
  const ui = await exchangeCard(t, command => {
    if (command === "catalog_v3_status") return {available:true,connected:false,remembered:true};
    if (command === "catalog_v3_logout") throw "storage";
  });
  await ui.state.prepareRestore();
  assert.ok(!ui.state.remembered);
  assert.ok(ui.has("Could not remove the saved sign-in. Disconnect this app from your account on the website."));
  assert.deepEqual(ui.calls.map(([name]) => name), ["catalog_v3_status","catalog_v3_logout"]);
});

test("a prior jobAssist connection remains accessible until sign-out", async t => {
  const ui = await exchangeCard(t, command => {
    if (command === "catalog_v3_status") return {available:true,connected:false};
    if (command === "catalog_state") return {sessionId:"old",email:"old@example.test"};
    if (command === "catalog_logout") return true;
  });
  await ui.v2.restore();
  assert.equal(ui.legacy.hidden, false);
  await ui.v2.signOut();
  assert.equal(ui.legacy.hidden, true);
  assert.deepEqual(ui.labels(), ["Sign in to CareerAssist", "Enable vacancy exchange"]);
});

test("only Connect jobAssist is available before sign-in and returning to Settings focuses its card", async t => {
  const screen = settingsScreen(t);
  const calls = [];
  const invoke = async command => {
    if (command !== "load_ai_preferences") calls.push(command);
    return null;
  };
  const settings = await openSettings({getItem: () => null}, new Element("html"), invoke);
  const openJobAssist = () => calls.push("open");
  const view = screen(invoke, settings, {openJobAssist});
  await view.ready;
  const card = [...view.content.walk()].find(el => el.className?.includes("settings-legacy-jobassist"));
  assert.equal(card.querySelector("h2").textContent, "jobAssist");
  assert.equal(card.querySelector("button").textContent, "Connect jobAssist");
  assert.deepEqual(calls, []);
  const visible = [...card.walk()].filter(node => node.tagName === "button" && !node.hidden);
  assert.deepEqual(visible.map(node => node.textContent), ["Connect jobAssist"]);
  assert.ok(![...card.walk()].some(node => node.tagName === "input" || node.textContent === "Sign in by email"));
  const reopened = screen(invoke, settings, {focusJobAssist: true, openJobAssist});
  await reopened.ready;
  const heading = [...reopened.content.walk()].find(el => el.textContent === "jobAssist");
  assert.equal([...reopened.content.walk()].find(el => el.id === "settings-panel-connections").hidden, false);
  assert.equal(heading.focused, true);
  assert.deepEqual(heading.scrolled, {block: "start"});
  assert.deepEqual(calls, []);
});

test("jobAssist website connection, consent, sync time and logout stay on the Settings card", async t => {
  const screen = settingsScreen(t);
  const calls = [];
  let finish, fail = false;
  const invoke = async (command, args) => {
    if (command === "load_ai_preferences") return null;
    calls.push([command, args]);
    if (command === "catalog_open_login") return new Promise(resolve => { finish = resolve; });
    if (command === "catalog_outbox") return {cursor: 0, items: []};
    if (command === "catalog_list") {
      if (fail) throw Error("Ошибка обмена / Sync failed");
      return {lastPage: 1, items: []};
    }
    if (command === "catalog_synced") return 1730000000000;
    if (command === "catalog_logout") return true;
    throw Error(command);
  };
  const settings = await openSettings({getItem: () => null}, new Element("html"), invoke);
  const view = screen(invoke, settings, {focusJobAssist: true, openJobAssist: () => calls.push(["open"])});
  await view.ready;
  const state = catalogExchange(view.settingsInvoke);
  t.after(state.stop);
  const card = [...view.content.walk()].find(node => node.className?.includes("settings-legacy-jobassist"));
  const find = label => [...card.walk()].find(node => node.textContent === label && !node.hidden);
  const signIn = find("Connect jobAssist").onclick();
  assert.ok(find("Cancel sign-in"));
  assert.equal(find("Sign in by email"), undefined);
  finish({email: "user@example.test", sessionId: "desktop", lastSync: null});
  await signIn;
  assert.ok(find("user@example.test"));
  assert.ok(find("No syncs yet."));
  assert.deepEqual(calls.map(([name]) => name), ["catalog_open_login"]);
  assert.equal(calls[0][1].lang, "en");
  assert.ok(card.querySelector("p").textContent.includes("All site users"));
  await find("Enable exchange").onclick();
  const lastSync = state.lastSync;
  assert.equal(lastSync, 1730000000000);
  assert.deepEqual(calls.at(-1), ["catalog_synced", {sessionId: "desktop"}]);
  const label = "Last synced " + new Date(lastSync).toLocaleString("en") + ".";
  assert.ok(find(label));
  fail = true;
  await find("Sync now").onclick();
  assert.ok(find("Sync failed"));
  assert.equal(state.lastSync, lastSync);
  await find("Disable exchange").onclick();
  assert.ok(find(label));
  find("Open catalog").onclick();
  assert.deepEqual(calls.at(-1), ["open"]);
  await find("Disconnect jobAssist").onclick();
  assert.deepEqual(calls.at(-1), ["catalog_logout", {sessionId: "desktop"}]);
  assert.equal(state.lastSync, null);
  assert.equal(find(label), undefined);
  assert.ok(find("Connect jobAssist"));
});

test("jobAssist retries local session reads and failed local logout without opening the browser", async t => {
  const screen = settingsScreen(t);
  const calls = [];
  let read = 0, logout = 0;
  const invoke = async command => {
    if (command === "load_ai_preferences") return null;
    calls.push(command);
    if (command === "catalog_state" && read++) return {sessionId:"saved", email:"user@example.test", lastSync:1730000000123};
    if (command === "catalog_logout" && logout++) return true;
    throw Error("Local storage unavailable");
  };
  const settings = await openSettings({getItem: () => null}, new Element("html"), invoke);
  const view = screen(invoke, settings, {focusJobAssist: true});
  await view.ready;
  const card = [...view.content.walk()].find(node => node.className?.includes("settings-legacy-jobassist"));
  const find = label => [...card.walk()].find(node => node.textContent === label && !node.hidden);
  const state = catalogExchange(view.settingsInvoke);
  await state.restore();
  assert.ok(find("Local storage unavailable"));
  await find("Retry loading connection").onclick();
  assert.ok(find("user@example.test"));
  assert.ok(find("Last synced " + new Date(1730000000123).toLocaleString("en") + "."));
  assert.ok(find("Enable exchange"));
  assert.equal(find("Local storage unavailable"), undefined);
  const leaving = find("Disconnect jobAssist").onclick();
  assert.ok(find("Disconnect jobAssist").disabled);
  assert.ok(find("Enable exchange").disabled);
  await leaving;
  assert.ok(find("Local storage unavailable"));
  assert.ok(find("user@example.test"));
  assert.equal(find("Disconnect jobAssist").disabled, false);
  await find("Disconnect jobAssist").onclick();
  assert.ok(find("Connect jobAssist"));
  assert.deepEqual(calls, ["catalog_state", "catalog_state", "catalog_logout", "catalog_logout"]);
});

test("jobAssist shows a connected account even when the website omits its email", async t => {
  const screen = settingsScreen(t);
  const invoke = async command => command === "catalog_open_login" ? {email:"", sessionId:"example", lastSync:null} : null;
  const settings = await openSettings({getItem: () => null}, new Element("html"), invoke);
  const view = screen(invoke, settings, {focusJobAssist: true});
  await view.ready;
  const card = [...view.content.walk()].find(node => node.className?.includes("settings-legacy-jobassist"));
  await card.querySelector("button").onclick();
  assert.equal(card.querySelector("strong").textContent, "Connected");
  assert.ok([...card.walk()].some(node => node.textContent === "Open catalog" && !node.hidden));
});

test("jobAssist sign-in can be cancelled and retried after an error in Settings", async t => {
  const screen = settingsScreen(t);
  let finish, attempt;
  const invoke = async (command, args) => {
    if (command === "catalog_open_login" && !finish) return new Promise(resolve => { finish = resolve; });
    if (command === "catalog_open_login") throw "Время истекло. / Sign-in timed out.";
    if (command === "catalog_cancel_login") attempt = args.attempt;
  };
  const settings = await openSettings({getItem: () => null}, new Element("html"), invoke);
  const view = screen(invoke, settings, {focusJobAssist: true});
  await view.ready;
  const card = [...view.content.walk()].find(node => node.className?.includes("settings-legacy-jobassist"));
  const find = label => [...card.walk()].find(node => node.textContent === label && !node.hidden);
  const login = find("Connect jobAssist").onclick();
  await find("Cancel sign-in").onclick();
  assert.ok(attempt);
  finish({email: "late@example.test", sessionId: "late", lastSync: null});
  await login;
  assert.equal(find("late@example.test"), undefined);
  await find("Connect jobAssist").onclick();
  assert.ok(find("Sign-in timed out."));
  assert.ok(find("Connect jobAssist"));
});

test("An expired jobAssist session clears the account in Settings without reloading the page", async t => {
  const screen = settingsScreen(t);
  const invoke = async command => command === "catalog_open_login" ? {email:"test@example.org",sessionId:"fictional",lastSync:null} : null;
  const settings = await openSettings({getItem: () => null}, new Element("html"), invoke);
  const view = screen(invoke, settings, {focusJobAssist: true});
  await view.ready;
  const card = [...view.content.walk()].find(node => node.className?.includes("settings-legacy-jobassist"));
  const state = catalogExchange(view.settingsInvoke);
  await state.signInViaWebsite("en");
  assert.equal(card.querySelector("strong").textContent, "test@example.org");
  await state.disconnect();
  assert.equal(card.querySelector("strong").textContent, "Signed out");
  assert.deepEqual([...card.walk()].filter(n => n.tagName === "button" && !n.hidden).map(n => n.textContent), ["Connect jobAssist"]);
});

test("Slow Gmail metadata does not steal focus after switching to General", async t => {
  const screen = settingsScreen(t);
  let finish;
  const invoke = async command => {
    if (command === "gmail_state") return new Promise(resolve => { finish = resolve; });
    return null;
  };
  const settings = await openSettings({getItem: () => null}, new Element("html"), invoke);
  const view = screen(invoke, settings, {focusGmail: true, syncGmail() {}});
  const all = [...view.content.walk()];
  all.find(node => node.id === "settings-tab-general").onclick();
  finish({connected: false, signInAvailable: false});
  await view.ready;
  assert.equal(all.find(node => node.id === "settings-panel-general").hidden, false);
  assert.equal(all.find(node => node.id === "settings-gmail-title").focused, undefined);
});

test("Job sites focuses hh.ru and routes public LinkedIn search independently of sign-in", async t => {
  const screen = settingsScreen(t);
  const calls = [];
  let refresh;
  const invoke = async (command, args) => {
    if (command === "load_ai_preferences") return null;
    calls.push([command, args]);
    return {connected: true, automatic: false, readMessages: false};
  };
  const settings = await openSettings({getItem: () => null}, new Element("html"), invoke);
  const view = screen(invoke, settings, {focusHh: true, registerHhRefresh: fn => { refresh = fn; },
    openTracker: () => calls.push("tracker"), openLinkedInSearch: () => calls.push("search")});
  assert.equal(typeof refresh, "function");
  const find = label => [...view.content.walk()].find(el => el.textContent === label);
  assert.equal(find("hh.ru").focused, true);
  assert.deepEqual(find("hh.ru").scrolled, {block: "start"});
  assert.ok(find("Job sites"));
  assert.ok(find("LinkedIn"));
  assert.ok(find("Search public jobs without signing in"));
  await view.ready;
  find("Set up search").onclick();
  find("Open tracker").onclick();
  assert.deepEqual(calls, [["browser_state", {summaryOnly: true}], "search", "tracker"]);
});

test("LinkedIn has a dedicated sign-in and shares one Chromium installer with hh.ru", async t => {
  const screen = settingsScreen(t);
  const calls = [];
  const invoke = async command => {
    if (command === "load_ai_preferences") return null;
    calls.push(command);
    return {connected: true, needsLogin: false};
  };
  const settings = await openSettings({getItem: () => null}, new Element("html"), invoke);
  const view = screen(invoke, settings, {focusLinkedIn: true, openLinkedInIntake: () => calls.push("intake")});
  await view.ready;
  const find = label => [...view.content.walk()].find(el => el.textContent === label);
  assert.equal(find("LinkedIn").focused, true);
  assert.deepEqual(find("LinkedIn").scrolled, {block: "start"});
  assert.equal(find("Browse jobs").hidden, false);
  assert.equal(find("Connect hh.ru").hidden, false);
  assert.equal([...view.content.walk()].filter(el => el.textContent === "Install browser").length, 1);
  find("Search jobs").onclick();
  assert.deepEqual(calls, ["linkedin_browser_state", "intake"]);
});

test("Settings focuses Gmail, manages the session, and links back to replies", async t => {
  const screen = settingsScreen(t);
  const calls = [];
  const connected = {connected: true, signInAvailable: true, email: "test@example.org"};
  const invoke = async command => {
    if (command === "load_ai_preferences") return null;
    calls.push(command);
    return command === "gmail_connect" ? connected : {connected: false, signInAvailable: true};
  };
  const settings = await openSettings({getItem: () => null}, new Element("html"), invoke);
  const view = screen(invoke, settings, {focusGmail: true, syncGmail: async () => {
    calls.push("gmail_sync");
    return connected;
  }, openGmail: () => calls.push("replies")});
  const refresh = await view.ready;
  const gmail = [...view.content.walk()].find(el => el.className?.includes("settings-gmail"));
  const find = label => [...gmail.walk()].find(el => el.textContent === label);
  assert.equal(find("Gmail").focused, true);
  assert.deepEqual(find("Gmail").scrolled, {block: "start"});
  assert.equal(find("Check now"), undefined);
  assert.deepEqual(calls, ["gmail_state"]);
  await find("Sign in with Google").onclick();
  assert.ok(find(connected.email));
  assert.equal(find("Reconnect").disabled, false);
  find("Open replies").onclick();
  await find("Disconnect Gmail").onclick();
  assert.deepEqual(calls, ["gmail_state", "gmail_connect", "gmail_sync", "replies", "gmail_disconnect"]);
  assert.ok(find("Mailbox disconnected"));
  refresh(connected);
  assert.ok(find(connected.email));
});

test("Recording checks on opening the AI tab and only installs on request, with retry after denial", async t => {
  const screen = settingsScreen(t);
  const calls = [];
  let finish;
  const invoke = async (command, args) => {
    if (command === "load_ai_preferences") return null;
    if (command === "ai_token_usage") return usageWeek();
    calls.push([command, args]);
    if (command === "interview_recording_setup") {
      return {supported: true, missingPackages: ["pulseaudio-utils", "ffmpeg"], canInstall: true};
    }
    if (calls.length === 2) throw Error("Установка отменена. / Installation cancelled.");
    return new Promise(resolve => { finish = resolve; });
  };
  const settings = await openSettings({getItem: () => null}, new Element("html"), invoke);
  const {content, ready} = screen(invoke, settings, {recording: true, lang: "ru"});
  await ready;
  assert.deepEqual(calls, []);
  const nodes = [...content.walk()];
  nodes.find(node => node.id === "settings-tab-ai").onclick();
  await new Promise(setImmediate);
  const install = nodes.find(node => node.textContent === "Установить компоненты записи");
  const status = nodes.find(node => node.id === install.attributes["aria-describedby"]);
  assert.match(status.textContent, /pulseaudio-utils \(pactl\), ffmpeg/);
  assert.equal(install.hidden, false);
  assert.deepEqual(calls, [["interview_recording_setup", undefined]]);
  await install.onclick();
  const error = nodes.find(node => node.textContent === "Установка отменена.");
  assert.equal(error.hidden, false);
  const pending = install.onclick();
  assert.equal(install.disabled, true);
  assert.equal(error.hidden, true);
  await install.onclick();
  assert.deepEqual(calls.slice(1), Array(2).fill(["interview_recording_install", undefined]));
  finish({supported: true, missingPackages: [], canInstall: false, issue: "server"});
  await pending;
  assert.match(status.textContent, /Запустите PulseAudio/);
  assert.equal(install.hidden, true);
});

test("Direct recording settings focus, manual install, device issues and recheck without Whisper", async t => {
  const screen = settingsScreen(t);
  let setup = {supported: true, missingPackages: ["pulseaudio-utils"], canInstall: false};
  const invoke = async command => {
    if (command === "load_ai_preferences") return null;
    if (command === "ai_token_usage") return usageWeek();
    assert.equal(command, "interview_recording_setup");
    return setup;
  };
  const settings = await openSettings({getItem: () => null}, new Element("html"), invoke);
  const {content, ready} = screen(invoke, settings, {recording: true, focusRecording: true});
  await ready;
  const nodes = [...content.walk()];
  assert.equal(nodes.find(node => node.id === "settings-panel-ai").hidden, false);
  const card = nodes.find(node => node.className?.endsWith(" settings-recording"));
  assert.equal(card.querySelector("h2").focused, true);
  const status = card.querySelector("p");
  const check = nodes.find(node => node.textContent === "Check again");
  assert.equal(check.attributes["aria-describedby"], status.id);
  assert.match(status.textContent, /Install pactl with your system package manager/);
  assert.equal(card.querySelector("button").hidden, true);
  setup = {...setup, missingPackages: [], issue: "devices"};
  await check.onclick();
  assert.match(status.textContent, /default microphone/);
  setup.issue = null;
  await check.onclick();
  assert.equal(status.textContent, "Ready to record calls.");
  setup = {supported: false};
  await check.onclick();
  assert.equal(card.hidden, true);
});

test("Reopening the AI tab during installation keeps a single recording status poll", async t => {
  const screen = settingsScreen(t);
  const timers = new Set();
  const original = {setTimeout, clearTimeout};
  t.after(() => Object.assign(globalThis, original));
  globalThis.setTimeout = callback => { timers.add(callback); return callback; };
  globalThis.clearTimeout = callback => timers.delete(callback);
  let issue = "installing";
  const invoke = async command => {
    if (command === "load_ai_preferences") return null;
    if (command === "ai_token_usage") return usageWeek();
    assert.equal(command, "interview_recording_setup");
    return {supported: true, issue, missingPackages: [], canInstall: false};
  };
  const settings = await openSettings({getItem: () => null}, new Element("html"), invoke);
  const {content, ready} = screen(invoke, settings, {recording: true, focusAi: true});
  await ready;
  const nodes = [...content.walk()];
  assert.equal(timers.size, 1);
  for (const tab of ["general", "ai"]) nodes.find(node => node.id === "settings-tab-" + tab).onclick();
  await new Promise(setImmediate);
  assert.equal(timers.size, 1);
  issue = null;
  await [...timers][0]();
  assert.equal(timers.size, 0);
  assert.equal(nodes.find(node => node.id === "settings-recording-status").textContent, "Ready to record calls.");
});

test("Whisper paths are chosen or entered, retained on failure, and loaded on reopening Settings", async t => {
  const screen = settingsScreen(t);
  let saved = {supported: true, executablePath: null, modelPath: null};
  const selections = [];
  const invoke = async (command, args) => {
    if (command === "load_ai_preferences") return null;
    if (command === "interview_whisper_get") return saved;
    if (command === "interview_whisper_choose") {
      selections.push(args.kind);
      return "/models/multilingual.bin";
    }
    assert.equal(command, "interview_whisper_save");
    if (args.executablePath === "/broken") throw Error("Выберите программу Whisper. / Choose a Whisper executable.");
    saved = {...saved, ...args};
    return saved;
  };
  const settings = await openSettings({getItem: () => null}, new Element("html"), invoke);
  const view = screen(invoke, settings, {transcription: true});
  const find = (root, predicate) => [...root.content.walk()].find(predicate);
  const control = title => find(view, node => node.tagName === "button" && node.textContent === title);
  await new Promise(setImmediate);
  const executable = find(view, node => node.id === "settings-whisper-executable");
  const model = find(view, node => node.id === "settings-whisper-model");
  const save = control("Save Whisper settings");
  assert.equal(save.disabled, true);
  await control("Choose Whisper model").onclick();
  assert.deepEqual(selections, ["model"]);
  assert.equal(model.value, "/models/multilingual.bin");
  assert.equal(saved.modelPath, null);
  executable.value = "/broken";
  executable.oninput();
  await save.onclick();
  assert.equal(whisperNodes(view).find(node => node.attributes.role === "alert" && !node.hidden).textContent, "Choose a Whisper executable.");
  assert.equal(model.value, "/models/multilingual.bin");
  executable.value = "/opt/whisper/whisper-cli";
  executable.oninput();
  await save.onclick();
  assert.deepEqual(saved, {supported: true, executablePath: "/opt/whisper/whisper-cli", modelPath: "/models/multilingual.bin"});
  const reopened = screen(invoke, settings, {transcription: true});
  await new Promise(setImmediate);
  assert.equal(find(reopened, node => node.id === executable.id).value, saved.executablePath);
  assert.equal(find(reopened, node => node.id === model.id).value, saved.modelPath);
});

test("Whisper is downloaded only after a click and becomes available without manual paths", async t => {
  const screen = settingsScreen(t);
  let pendingInstall;
  let installs = 0;
  const outcomes = [];
  const invoke = async command => {
    if (command === "load_ai_preferences") return null;
    if (command === "ai_token_usage") return usageWeek();
    if (command === "interview_whisper_get") return {supported: true, installSupported: true, configured: false};
    assert.equal(command, "interview_whisper_install");
    installs++;
    return new Promise(resolve => { pendingInstall = resolve; });
  };
  const settings = await openSettings({getItem: () => null}, new Element("html"), invoke);
  const view = screen(invoke, settings, {transcription: true, focusTranscription: true,
    onWhisperInstallComplete: succeeded => outcomes.push(succeeded)});
  await new Promise(setImmediate);
  const nodes = [...view.content.walk()];
  const title = nodes.find(node => node.textContent === "Interview transcription");
  const installActions = nodes.find(node => node.className?.includes("settings-whisper-install"));
  const install = nodes.find(node => node.textContent === "Install Whisper");
  const progress = nodes.find(node => node.tagName === "progress");
  const manual = whisperNodes(view).find(node => node.className?.includes("settings-whisper-manual"));
  assert.equal(installs, 0);
  assert.equal(installActions.hidden, false);
  assert.equal(manual.hidden, false);
  assert.equal(whisperNodes(view).some(node => node.tagName === "details"), false);
  assert.equal(title.focused, true);
  assert.deepEqual(title.scrolled, {block: "start"});
  const operation = install.onclick();
  assert.equal(install.disabled, true);
  assert.equal(progress.hidden, false);
  await install.onclick();
  assert.equal(installs, 1);
  assert.deepEqual(outcomes, []);
  pendingInstall({supported: true, installSupported: true, configured: true, managedInstalled: true,
    executablePath: "/managed/whisper-cli", modelPath: "/managed/ggml-base.bin"});
  await operation;
  assert.deepEqual(outcomes, [true]);
  assert.equal(progress.hidden, true);
  assert.equal(installActions.hidden, true);
  assert.equal(manual.hidden, false);
  assert.equal(nodes.find(node => node.id === "settings-whisper-model").value, "/managed/ggml-base.bin");
  assert.equal(nodes.find(node => node.textContent === "Whisper is ready to transcribe").hidden, false);
});

test("failed installation can be retried and preserves an existing manual setup", async t => {
  const screen = settingsScreen(t);
  let installs = 0;
  const saved = {supported: true, installSupported: true, configured: true,
    executablePath: "/local/whisper-cli", modelPath: "/local/model.bin"};
  const invoke = async command => {
    if (command === "load_ai_preferences") return null;
    if (command === "interview_whisper_get") return saved;
    assert.equal(command, "interview_whisper_install");
    installs++;
    throw Error("Не удалось скачать модель. / Model download failed.");
  };
  const settings = await openSettings({getItem: () => null}, new Element("html"), invoke);
  const view = screen(invoke, settings, {transcription: true});
  await new Promise(setImmediate);
  const nodes = [...view.content.walk()];
  const installActions = nodes.find(node => node.className?.includes("settings-whisper-install"));
  const install = nodes.find(node => node.textContent === "Install Whisper");
  const model = nodes.find(node => node.id === "settings-whisper-model");
  assert.equal(installActions.hidden, false);
  await install.onclick();
  assert.equal(installs, 1);
  assert.equal(install.textContent, "Retry installation");
  assert.equal(install.disabled, false);
  assert.equal(model.value, saved.modelPath);
  assert.equal(nodes.find(node => node.textContent === "Whisper is ready to transcribe").hidden, false);
  assert.equal(whisperNodes(view).find(node => node.attributes.role === "alert" && !node.hidden).textContent, "Model download failed.");
  await install.onclick();
  assert.equal(installs, 2);
});

test("an unreadable Whisper preferences file can be repaired in Settings", async t => {
  const screen = settingsScreen(t);
  const invoke = async (command, args) => {
    if (command === "load_ai_preferences") return null;
    if (command === "interview_whisper_get") throw Error("Invalid preferences");
    assert.equal(command, "interview_whisper_save");
    assert.deepEqual(args, {executablePath: null, modelPath: "/models/fixed.bin"});
    return {supported: true, ...args};
  };
  const settings = await openSettings({getItem: () => null}, new Element("html"), invoke);
  const view = screen(invoke, settings, {transcription: true});
  await new Promise(setImmediate);
  const nodes = [...view.content.walk()];
  const model = nodes.find(node => node.id === "settings-whisper-model");
  const save = nodes.find(node => node.textContent === "Save Whisper settings");
  assert.equal(whisperNodes(view).find(node => node.attributes.role === "alert" && !node.hidden).textContent, "Invalid preferences");
  assert.equal(model.disabled, false);
  model.value = "/models/fixed.bin";
  model.oninput();
  await save.onclick();
  assert.equal(model.value, "/models/fixed.bin");
  assert.equal(save.disabled, true);
});

test("both language choices remain enabled and the appearance controls restore their values", async t => {
  const screen = settingsScreen(t);
  const invoke = async () => null;
  const root = new Element("html");
  const settings = await openSettings({getItem: () => null, setItem() {}}, root, invoke);
  const {content, ready} = screen(invoke, settings, {lang: "en"});
  await ready;
  const find = id => [...content.walk()].find(node => node.id === id);
  const language = find("settings-language");
  assert.equal(language.value, "en");
  assert.deepEqual(language.children.map(option => [option.value, option.textContent, option.disabled, option.lang]),
    [["ru", "Русский", false, "ru"], ["en", "English", false, "en"]]);
  const theme = find("settings-theme");
  assert.equal(theme.value, "dark");
  theme.value = "light";
  theme.onchange();
  assert.equal(root.dataset.theme, "light");
});

test("the desktop starts dark and restores valid themes before native settings load", async () => {
  const html = readFileSync(new URL("../../desktop/index.html", import.meta.url), "utf8");
  assert.match(html, /<html\b[^>]*\bdata-theme="dark"/);
  for (const [stored, expected] of [[null, "dark"], ["unknown", "dark"], ["dark", "dark"],
    ["light", "light"], ["system", "system"]]) {
    const storage = {getItem: key => key === "careerassist.theme" ? stored : null};
    const root = {dataset: {}};
    const loading = openSettings(storage, root, async () => null);
    assert.equal(root.dataset.theme, expected);
    assert.equal((await loading).theme, expected);
  }
});

test("appearance and AI defaults reopen without the Claude session key", async () => {
  const values = new Map();
  const writes = [];
  const storage = {
    getItem: key => values.get(key) ?? null,
    setItem: (key, value) => values.set(key, value),
  };
  const invoke = async (command, payload) => {
    if (command === "load_ai_preferences") return writes.at(-1) ?? null;
    assert.equal(command, "save_ai_preferences");
    writes.push(payload.preferences);
  };
  const root = {dataset: {}};
  const settings = await openSettings(storage, root, invoke);
  assert.equal(root.dataset.theme, "dark");
  assert.equal(settings.aiPreferences.provider, "ollama");
  settings.setTheme("light");
  assert.equal(root.dataset.theme, "light");
  const models = {claude: "demo-claude", claudeCode: "", ollama: "demo:3b", codex: ""};
  await settings.setAiPreferences({provider: "claude", models, apiKey: ""});
  await settings.setAiPreferences({provider: "claude", models, apiKey: "synthetic-test-key"});
  assert.equal(settings.aiPreferences.apiKey, "synthetic-test-key");

  const restartedRoot = {dataset: {}};
  const restarted = await openSettings(storage, restartedRoot, invoke);
  assert.equal(restartedRoot.dataset.theme, "light");
  assert.deepEqual(restarted.aiPreferences, {provider: "claude", models, apiKey: ""});
  assert.deepEqual(writes, [{provider: "claude", models}]);
  assert.equal(values.has("careerassist.aiPreferences"), false);
});

test("existing settings migrate from localStorage and native defaults win in another origin", async () => {
  const legacy = {provider: "codex", models: {ollama: "demo:3b", claude: "demo-claude"}};
  const legacyStorage = preferences => ({getItem: key => key === "careerassist.aiPreferences"
    ? JSON.stringify({...preferences, apiKey: "synthetic-legacy-key"}) : null});
  let saved = null;
  const calls = [];
  const invoke = async (command, args) => {
    calls.push([command, args]);
    saved ??= args.legacy;
    return saved;
  };
  const first = await openSettings(legacyStorage(legacy), {dataset: {}}, invoke);
  const restarted = await openSettings(legacyStorage({provider: "ollama"}), {dataset: {}}, invoke);
  const migrated = {...legacy, models: {...legacy.models, codex: "", claudeCode: ""}};
  assert.deepEqual(calls[0], ["load_ai_preferences", {legacy: migrated}]);
  assert.deepEqual(first.aiPreferences, {...migrated, apiKey: ""});
  assert.deepEqual(restarted.aiPreferences, first.aiPreferences);
});

test("Claude Code signs in separately, remembers its model, and leaves the API connection intact", async t => {
  const screen = settingsScreen(t);
  const storage = {getItem: () => null};
  let saved = {provider: "claude", models: {claude: "api-model"}};
  const calls = [];
  let signedIn = false;
  const invoke = async (command, args) => {
    if (command === "load_ai_preferences") return saved;
    if (command === "save_ai_preferences") { saved = args.preferences; return; }
    calls.push([command, args]);
    if (command === "ai_login_claude_code") signedIn = true;
    if (command === "ai_logout_claude_code") signedIn = false;
    if (command === "ai_claude_code_account") return {signedIn, email: signedIn ? "fixture@example.org" : null};
  };
  const view = screen(invoke, await openSettings(storage, new Element("html"), invoke));
  const find = (text, root = view) => [...root.content.walk()].find(node => node.textContent === text);
  const key = find("Anthropic API key").querySelector("input");
  key.value = "test-key";
  key.oninput();
  const provider = find("Provider").querySelector("select");
  assert.ok(provider.children.some(option => option.value === "claudeCode"));
  provider.value = "claudeCode";
  provider.onchange();
  await new Promise(setImmediate);
  assert.ok(find("Not signed in to Claude Code."));
  assert.equal(find("Anthropic API key").hidden, true);
  assert.equal(key.value, "");
  assert.equal(view.label.hidden, true);
  const model = find("Model name").querySelector("input");
  assert.equal(model.placeholder, "Automatic");
  await find("Sign in with Claude Code").onclick();
  assert.ok(find("Claude Code account · fixture@example.org"));
  await find("Test connection").onclick();
  model.value = " sonnet ";
  model.oninput();
  await find("Test connection").onclick();
  await find("Sign out of Claude Code").onclick();
  assert.ok(find("Not signed in to Claude Code."));
  assert.deepEqual(calls, [
    ["ai_claude_code_account", undefined], ["ai_login_claude_code", undefined], ["ai_claude_code_account", undefined],
    ["ai_test_connection", {provider: "claudeCode", model: null, apiKey: null}],
    ["ai_test_connection", {provider: "claudeCode", model: "sonnet", apiKey: null}],
    ["ai_logout_claude_code", undefined], ["ai_claude_code_account", undefined],
  ]);
  assert.equal(saved.models.claude, "api-model");
  assert.equal(saved.models.claudeCode, "sonnet");
  assert.equal(Object.hasOwn(saved, "apiKey"), false);
  const reopened = screen(invoke, await openSettings(storage, new Element("html"), invoke));
  assert.equal(find("Provider", reopened).querySelector("select").value, "claudeCode");
  assert.equal(find("Model name", reopened).querySelector("input").value, "sonnet");
  provider.value = "claude";
  provider.onchange();
  assert.equal(model.value, "api-model");
  assert.equal(key.value, "test-key");
  assert.equal(find("Anthropic API key").hidden, false);
});

test("Settings lists signed-in Codex models and persists the one used to check the connection", async t => {
  const screen = settingsScreen(t);
  const storage = {getItem: () => null};
  let saved = {provider: "codex", models: {codex: ""}};
  const calls = [];
  const invoke = async (command, args) => {
    calls.push([command, args]);
    if (command === "load_ai_preferences") return saved;
    if (command === "ai_codex_account") return {signedIn: true};
    if (command === "ai_codex_models") return {items:[{id:"demo-model", displayName:"Demo model"}], before:null};
    if (command === "save_ai_preferences") saved = args.preferences;
  };
  const view = screen(invoke, await openSettings(storage, new Element("html"), invoke));
  await new Promise(setImmediate);
  assert.equal(view.label.hidden, false);
  assert.deepEqual(calls.filter(([name]) => name === "ai_codex_models"), [["ai_codex_models", {before:null}]]);
  assert.deepEqual(view.codex.children.map(({textContent, value}) => [textContent, value]),
    [["Automatic", ""], ["Demo model", "demo-model"]]);
  assert.equal(view.codex.value, "");
  assert.ok(!calls.some(([name]) => name === "ai_test_connection"));
  view.codex.value = "demo-model";
  view.codex.onchange();
  await new Promise(setImmediate);
  assert.equal(saved.models.codex, "demo-model");
  const check = [...view.content.walk()].find(node => node.textContent === "Test connection");
  await check.onclick();
  assert.deepEqual(calls.at(-1), ["ai_test_connection", {provider: "codex", model: "demo-model", apiKey: null}]);
  const reopened = screen(invoke, await openSettings(storage, new Element("html"), invoke));
  await new Promise(setImmediate);
  assert.equal(reopened.codex.value, "demo-model");
  reopened.codex.value = "";
  reopened.codex.onchange();
  await new Promise(setImmediate);
  assert.equal(saved.models.codex, "");
});

test("settings keep a saved model outside the current Codex page without prefetching or warning", async t => {
  const screen = settingsScreen(t);
  const requests = [];
  const invoke = async (command, args) => {
    if (command === "load_ai_preferences") return {provider:"codex", models:{codex:"saved-model"}};
    if (command === "ai_codex_account") return {signedIn:true};
    if (command === "ai_codex_models") {
      requests.push(args);
      return {items:[{id:"other"}], before:"next"};
    }
  };
  const view = screen(invoke, await openSettings({getItem:() => null}, new Element("html"), invoke));
  await new Promise(setImmediate);
  const status = [...view.content.walk()].find(node => node.id === view.codex.attributes["aria-describedby"]);
  assert.deepEqual(requests, [{before:null}]);
  assert.equal(view.codex.value, "saved-model");
  assert.equal(status.textContent, "");
  assert.equal(status.hidden, true);
});

test("a stale or failed Codex model lookup keeps the stored choice", async t => {
  const screen = settingsScreen(t);
  let finish;
  let modelCalls = 0;
  let saved = {provider: "codex", models: {codex: "saved-model"}};
  const invoke = async (command, args) => {
    if (command === "load_ai_preferences") return saved;
    if (command === "ai_codex_account") return {signedIn: true};
    if (command === "save_ai_preferences") { saved = args.preferences; return; }
    assert.equal(command, "ai_codex_models");
    if (++modelCalls === 1) return new Promise(resolve => { finish = resolve; });
    throw new Error("Model list unavailable");
  };
  const view = screen(invoke, await openSettings({getItem: () => null}, new Element("html"), invoke));
  const provider = [...view.content.walk()].find(node => node.textContent === "Provider").querySelector("select");
  await new Promise(setImmediate);
  provider.value = "ollama";
  provider.onchange();
  finish({items:[{id:"stale-model", displayName:"Stale model"}], before:null});
  await new Promise(setImmediate);
  assert.equal(view.label.hidden, true);
  assert.deepEqual(view.codex.children.map(option => option.value), ["", "saved-model"]);
  provider.value = "codex";
  provider.onchange();
  await new Promise(setImmediate);
  const status = [...view.content.walk()].find(node => node.id === view.codex.attributes["aria-describedby"]);
  assert.equal(status.textContent, "Model list unavailable");
  assert.equal(view.codex.value, "saved-model");
  assert.equal(saved.models.codex, "saved-model");
});

test("provider saves stay ordered and recover after a failed write", async () => {
  const attempts = [];
  let failFirstWrite;
  const invoke = async (command, {preferences}) => {
    if (command === "load_ai_preferences") return null;
    attempts.push(preferences.provider);
    if (attempts.length === 1) await new Promise((_, reject) => { failFirstWrite = reject; });
  };
  const settings = await openSettings({getItem: () => null}, {dataset: {}}, invoke);
  const first = settings.setAiPreferences({provider: "codex"});
  const second = settings.setAiPreferences({provider: "claude"});
  assert.equal(settings.aiPreferences.provider, "claude");
  await Promise.resolve();
  assert.deepEqual(attempts, ["codex"]);
  failFirstWrite(new Error("test write failed"));
  await assert.rejects(first, /test write failed/);
  await second;
  assert.deepEqual(attempts, ["codex", "claude"]);
});

test("vacancy layout defaults to the list and reopens in the last selected view", async () => {
  const values = new Map();
  const storage = {getItem: key => values.get(key), setItem: (key, value) => values.set(key, value)};
  const invoke = async () => null;
  const settings = await openSettings(storage, {dataset:{}}, invoke);
  assert.equal(settings.vacancyLayout, "list");
  settings.setVacancyLayout("cards");
  const reopened = await openSettings(storage, {dataset:{}}, invoke);
  assert.equal(reopened.vacancyLayout, "cards");
  reopened.setVacancyLayout("unsupported");
  assert.equal(reopened.vacancyLayout, "cards");
  reopened.setVacancyLayout("list");
  assert.equal((await openSettings(storage, {dataset:{}}, invoke)).vacancyLayout, "list");
});

test("browser installation links to the matching local log, including when Chrome takes over", async t => {
  const screen = settingsScreen(t);
  const calls = [];
  let browser;
  const probe = {timestamp: 1736400000000, stage: "probe", level: "error", message: "Ошибка проверки. / Launch check failed.",
    details: "sandbox: Operation not permitted\n<chrome>"};
  const fallback = {...probe, timestamp: probe.timestamp - 500, level: "warning",
    message: "CareerAssist перешёл на Google Chrome. / CareerAssist switched to Google Chrome."};
  const worker = {...probe, timestamp: probe.timestamp + 500, stage: "worker",
    message: "Браузер завершил работу. / Browser exited.", details: "SIGTERM"};
  const invoke = async command => {
    if (command === "load_ai_preferences") return null;
    calls.push(command);
    if (command === "browser_install") {
      if (!browser) throw Error(probe.message);
      if (browser === "busy") throw Error("Занято. / Busy.");
      return browser;
    }
    assert.equal(command, "diagnostic_logs");
    return [{...probe, stage: "ai", details: "ai_test_connection"}, worker, probe, fallback];
  };
  const settings = await openSettings({getItem: () => null}, new Element("html"), invoke);
  const {content, ready} = screen(invoke, settings, {lang: "ru"});
  await ready;
  const id = value => [...content.walk()].find(node => node.id === value);
  const find = (root, label) => [...root.walk()].find(node => node.textContent === label);
  const setup = [...content.walk()].find(node => node.className === "browser-setup");
  const link = find(setup, "Посмотреть в логах");
  const logs = id("settings-panel-logs");
  const install = async () => {
    id("settings-tab-connections").onclick();
    find(setup, "Установить браузер").onclick();
    await find(setup, "Установить").onclick();
  };
  assert.ok(link.hidden);
  assert.match(id("browser-install-description").textContent, /Google Chrome.*отдельным профилем/);
  await install();
  assert.deepEqual(calls, ["browser_install"]);
  assert.ok(find(setup, "Ошибка проверки."));
  assert.equal(link.hidden, false);
  link.onclick();
  await Promise.resolve();
  assert.equal(logs.hidden, false);
  assert.ok(id("settings-tab-logs").focused);
  const rows = () => [...logs.walk()].filter(node => node.tagName === "details");
  assert.deepEqual(rows().map(row => !!row.open), [false, false, true, false]);
  assert.ok(find(logs, "Логи приложения"));
  assert.ok(find(rows()[2], "Ошибка"));
  assert.ok(find(rows()[2], "Проверка запуска браузера"));
  assert.equal(rows()[2].querySelector("pre").textContent, probe.details);
  assert.equal(rows()[2].querySelector("time").dateTime, new Date(probe.timestamp).toISOString());

  const previous = Object.getOwnPropertyDescriptor(globalThis, "navigator");
  let clipboard;
  Object.defineProperty(globalThis, "navigator", {configurable: true,
    value: {clipboard: {writeText: async value => { clipboard = value; }}}});
  t.after(() => previous ? Object.defineProperty(globalThis, "navigator", previous) : delete globalThis.navigator);
  await find(rows()[2], "Скопировать подробности").onclick();
  assert.equal(clipboard, [new Date(probe.timestamp).toISOString(), "Ошибка", "Проверка запуска браузера",
    "Ошибка проверки.", probe.details].join("\n"));
  assert.ok(find(rows()[2], "Скопировано"));

  browser = "busy";
  await install();
  link.onclick();
  await Promise.resolve();
  assert.deepEqual(rows().map(row => !!row.open), [false, false, false, false]);
  const section = logs.querySelector("select");
  const search = logs.querySelector("input");
  section.value = "ai";
  section.onchange();
  search.value = "AI_test";
  search.oninput();
  assert.ok(find(logs, "Показано 1 из 4"));
  assert.ok(find(rows()[0], "ИИ"));
  browser = "chrome";
  await install();
  assert.equal(link.hidden, false);
  assert.ok([...setup.walk()].some(node => node.attributes.role === "status" && /Google Chrome/.test(node.textContent)));
  link.onclick();
  await Promise.resolve();
  assert.equal(section.value, "");
  assert.equal(search.value, "");
  assert.deepEqual(rows().map(row => !!row.open), [false, false, false, true]);
  search.value = "предупреждение";
  search.oninput();
  assert.equal(rows().length, 1);
  assert.ok(find(rows()[0], "Предупреждение"));
  assert.ok(find(rows()[0], "CareerAssist перешёл на Google Chrome."));
  await find(rows()[0], "Скопировать подробности").onclick();
  assert.equal(clipboard, [new Date(fallback.timestamp).toISOString(), "Предупреждение", "Проверка запуска браузера",
    "CareerAssist перешёл на Google Chrome.", fallback.details].join("\n"));
  browser = "chrome_ready";
  await install();
  assert.ok(link.hidden);
  assert.ok(find(setup, "Google Chrome готов к работе в отдельном профиле."));
  browser = "chromium";
  await install();
  assert.ok(link.hidden);
  assert.ok(find(setup, "Браузер установлен."));
});

test("logs refresh on entry, ignore stale reads and keep entries on cancelled or failed deletion", async t => {
  const screen = settingsScreen(t);
  let finish, reads = 0, clears = 0;
  const invoke = async command => {
    if (command === "load_ai_preferences") return null;
    if (command === "clear_diagnostic_logs") {
      if (++clears === 1) throw Error("Нет доступа. / Access denied.");
      return;
    }
    assert.equal(command, "diagnostic_logs");
    if (++reads === 1) return new Promise(resolve => { finish = resolve; });
    if (reads === 3) throw Error("Сбой чтения. / Read failed.");
    return [{timestamp: 1736400000000, stage: "chromium", message: "Сбой установки. / Install failed.", details: "EIO"}];
  };
  const settings = await openSettings({getItem: () => null}, new Element("html"), invoke);
  const {content, ready} = screen(invoke, settings);
  await ready;
  const id = value => [...content.walk()].find(node => node.id === value);
  const logs = id("settings-panel-logs");
  const find = label => [...logs.walk()].find(node => node.textContent === label);
  assert.equal(reads, 0);
  id("settings-tab-logs").onclick();
  assert.equal(find("Refresh").disabled, true);
  id("settings-tab-general").onclick();
  id("settings-tab-logs").onclick();
  await Promise.resolve();
  finish([]);
  await new Promise(setImmediate);
  assert.ok(find("Install failed."));
  assert.ok(find("Error"));
  assert.ok(find("Chromium installation"));
  await find("Refresh").onclick();
  assert.ok(find("Read failed."));
  assert.ok(find("EIO"));
  find("Clear logs").onclick();
  find("Cancel").onclick();
  assert.equal(clears, 0);
  find("Clear logs").onclick();
  await find("Delete entries").onclick();
  assert.ok(find("Access denied."));
  assert.ok(find("EIO"));
  find("Clear logs").onclick();
  await find("Delete entries").onclick();
  assert.equal(clears, 2);
  assert.ok(find("No log entries yet."));
  assert.equal(find("EIO"), undefined);
  assert.equal(find("Clear logs").disabled, true);
});

test("an unreadable log can be cleared after confirmation", async t => {
  const screen = settingsScreen(t);
  let cleared = false;
  const invoke = async command => {
    if (command === "load_ai_preferences") return null;
    if (command === "clear_diagnostic_logs") { cleared = true; return; }
    assert.equal(command, "diagnostic_logs");
    throw Error("Не удалось открыть журнал. / Could not open the log.");
  };
  const settings = await openSettings({getItem: () => null}, new Element("html"), invoke);
  const {content, ready} = screen(invoke, settings);
  await ready;
  const find = label => [...content.walk()].find(node => node.textContent === label);
  find("Logs").onclick();
  await Promise.resolve();
  assert.ok(find("Could not open the log."));
  assert.equal(find("Clear logs").disabled, false);
  find("Clear logs").onclick();
  assert.equal(cleared, false);
  await find("Delete entries").onclick();
  assert.equal(cleared, true);
  assert.ok(find("No log entries yet."));
});

test("application logs filter by section and search localized messages and technical details offline", async t => {
  const screen = settingsScreen(t);
  const stages = ["python", "playwright", "chromium", "probe", "worker", "ai", "search", "telegram",
    "linkedin", "hh", "gmail", "catalog", "applications", "vacancies", "profile", "documents", "interview",
    "import", "backup", "updates", "settings", "storage", "interface", "app"];
  let reads = 0;
  const invoke = async command => {
    if (command === "load_ai_preferences") return null;
    assert.equal(command, "diagnostic_logs");
    reads++;
    return stages.map((stage, i) => ({stage, timestamp: 1736400000000 - i,
      level: stage === "probe" ? "warning" : "error",
      message: stage === "vacancies" ? "Введите название вакансии." : stage === "probe"
        ? "Выбран Google Chrome. / Google Chrome selected." : "Ошибка подключения. / Connection failed.",
      details: "command=" + stage}));
  };
  const settings = await openSettings({getItem: () => null}, new Element("html"), invoke);
  const {content, ready} = screen(invoke, settings);
  await ready;
  const id = value => [...content.walk()].find(node => node.id === value);
  const panel = id("settings-panel-logs");
  const find = label => [...panel.walk()].find(node => node.textContent === label);
  const rows = () => [...panel.walk()].filter(node => node.tagName === "details");
  id("settings-tab-logs").onclick();
  await Promise.resolve();
  assert.ok(find("Application logs"));
  assert.ok(find("Enter a vacancy title."));
  assert.equal(find("Введите название вакансии."), undefined);
  assert.equal(rows().length, stages.length);
  const section = panel.querySelector("select");
  const search = panel.querySelector("input");
  // With more than 20 choices only the committed option lives on the hidden select.
  assert.deepEqual(section.children.map(option => option.value), [""]);
  assert.equal(section.disabled, false);
  section.value = "browser";
  section.onchange();
  assert.equal(rows().length, 5);
  assert.ok(find("Python setup"));
  assert.ok(find("Browser operation"));
  search.value = "  command=PROBE ";
  search.oninput();
  assert.equal(rows().length, 1);
  assert.ok(find("Browser launch check"));
  assert.ok(find("Warning"));
  assert.ok(find("Google Chrome selected."));
  section.value = "backup";
  section.onchange();
  assert.equal(rows().length, 0);
  assert.ok(find("No matches. Try another section or search term."));
  assert.equal(reads, 1);
  search.value = "CONNECTION FAILED";
  search.oninput();
  await find("Refresh").onclick();
  assert.equal(section.value, "backup");
  assert.deepEqual(section.children.map(option => option.value), ["backup"]);
  assert.equal(section.disabled, false);
  assert.equal(rows().length, 1);
  assert.equal(rows()[0].querySelector("strong").textContent, "Backups");
  assert.ok(find("command=backup"));
  assert.ok(find("Showing 1 of 24"));
  assert.equal(reads, 2);
});
