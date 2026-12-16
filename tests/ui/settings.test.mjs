import assert from "node:assert/strict";
import test from "node:test";
import {openSettings, renderSettings} from "../../desktop/components/settings.mjs";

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
  return (invoke, settings, {transcription = false, focusTranscription = false, onWhisperInstallComplete,
    focusGmail = false, syncGmail, openGmail, focusHh = false, registerHhRefresh, openTracker, openLinkedInSearch, focusLinkedIn = false, openLinkedInIntake} = {}) => {
    const content = new Element("main");
    const settingsInvoke = (command, args) => {
      if (!transcription && command === "interview_whisper_get") return Promise.resolve({supported: false});
      if (!focusHh && command === "browser_state") return Promise.resolve({connected: false, automatic: false, readMessages: false});
      if (!focusLinkedIn && command === "linkedin_browser_state") return Promise.resolve({connected: false, needsLogin: false});
      if (!syncGmail && command === "gmail_state") return Promise.resolve({connected: false, signInAvailable: false});
      return invoke(command, args);
    };
    const ready = renderSettings({toolbar: new Element("header"), content, lang: "en", invoke: settingsInvoke,
      isCurrent: () => true, settings, focusTranscription, onWhisperInstallComplete, focusGmail, syncGmail, openGmail,
      focusHh, registerHhRefresh, openTracker, openLinkedInSearch, focusLinkedIn, openLinkedInIntake});
    const label = [...content.walk()].find(node => node.textContent === "Codex model");
    return {codex: label.querySelector("select"), label, content, ready};
  };
}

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
  assert.equal(find(view, node => node.attributes.role === "alert" && !node.hidden).textContent, "Choose a Whisper executable.");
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
  const manual = nodes.find(node => node.tagName === "details");
  assert.equal(installs, 0);
  assert.equal(installActions.hidden, false);
  assert.equal(manual.open, false);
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
  assert.equal(nodes.find(node => node.attributes.role === "alert" && !node.hidden).textContent, "Model download failed.");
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
  assert.equal(nodes.find(node => node.attributes.role === "alert" && !node.hidden).textContent, "Invalid preferences");
  assert.equal(model.disabled, false);
  model.value = "/models/fixed.bin";
  model.oninput();
  await save.onclick();
  assert.equal(model.value, "/models/fixed.bin");
  assert.equal(save.disabled, true);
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
  assert.equal(root.dataset.theme, "system");
  assert.equal(settings.aiPreferences.provider, "ollama");
  settings.setTheme("dark");
  assert.equal(root.dataset.theme, "dark");
  const models = {claude: "demo-claude", claudeCode: "", ollama: "demo:3b", codex: ""};
  await settings.setAiPreferences({provider: "claude", models, apiKey: ""});
  await settings.setAiPreferences({provider: "claude", models, apiKey: "synthetic-test-key"});
  assert.equal(settings.aiPreferences.apiKey, "synthetic-test-key");

  const restartedRoot = {dataset: {}};
  const restarted = await openSettings(storage, restartedRoot, invoke);
  assert.equal(restartedRoot.dataset.theme, "dark");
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
    if (command === "ai_codex_models") return [{id: "demo-model", displayName: "Demo model"}];
    if (command === "save_ai_preferences") saved = args.preferences;
  };
  const view = screen(invoke, await openSettings(storage, new Element("html"), invoke));
  await new Promise(setImmediate);
  assert.equal(view.label.hidden, false);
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
  finish([{id: "stale-model", displayName: "Stale model"}]);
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
