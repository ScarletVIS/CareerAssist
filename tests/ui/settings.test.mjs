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
  return (invoke, settings) => {
    const content = new Element("main");
    renderSettings({toolbar: new Element("header"), content, lang: "en", invoke, isCurrent: () => true, settings});
    const label = [...content.walk()].find(node => node.textContent === "Codex model");
    return {codex: label.querySelector("select"), label, content};
  };
}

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
  const models = {claude: "demo-claude", ollama: "demo:3b", codex: ""};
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
  const migrated = {...legacy, models: {...legacy.models, codex: ""}};
  assert.deepEqual(calls[0], ["load_ai_preferences", {legacy: migrated}]);
  assert.deepEqual(first.aiPreferences, {...migrated, apiKey: ""});
  assert.deepEqual(restarted.aiPreferences, first.aiPreferences);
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
