import test from "node:test";
import assert from "node:assert/strict";
import {bindProvider, createAiDraft, createRewriteState} from "../../desktop/components/ai-draft.mjs";

class Control extends EventTarget {
  value = "";
  children = [];
  attributes = {};
  isConnected = true;
  constructor(tagName) { super(); this.tagName = tagName; }
  append(...children) { this.children.push(...children); }
  setAttribute(name, value) { this.attributes[name] = value; }
  descendants() { return this.children.flatMap(node => [node, ...node.descendants()]); }
  focus() { this.focused = true; }
}

function controls() {
  return Object.fromEntries(
    "draft provider key model request apply proposal result status help modelField keyField account accountStatus login logout".split(" ")
      .map(name => [name, new Control()])
  );
}

function editor(respond, lang = "en", aiPreferences = {provider: "codex"}, state = createRewriteState(), initial) {
  const draft = new Control("textarea");
  draft.value = initial ?? "  Example project\nCompleted in 3 days.";
  const calls = [];
  const originalDocument = globalThis.document;
  const view = new AbortController();
  let parts;
  try {
    globalThis.document = {createElement: tag => new Control(tag)};
    parts = createAiDraft(draft, {lang, aiPreferences, signal: view.signal, isCurrent: () => !view.signal.aborted, invoke(name, args) {
      calls.push([name, args]);
      return respond(name, args);
    }}, state);
  } finally {
    if (originalDocument) globalThis.document = originalDocument;
    else delete globalThis.document;
  }
  const {actions, result} = parts;
  const [request, status] = actions.children;
  const [, proposal, resultActions] = result.children;
  const [apply, dismiss, read] = resultActions.children;
  return {view, actions, nodes: {draft, request, status, result, proposal, apply, dismiss, read}, calls};
}

test("the editor offers one AI action that uses the configured provider and waits for acceptance", async () => {
  const aiPreferences = {provider: "claude", models: {claude: " test-model "}, apiKey: " synthetic-api-key "};
  const {actions, nodes, calls} = editor(() => "Example project took three days.", "en", aiPreferences);
  const original = nodes.draft.value;
  assert.deepEqual(actions.descendants().filter(node => node.tagName === "button"), [nodes.request]);
  assert.equal(nodes.request.textContent, "Suggest an edit with AI");
  assert.equal(nodes.request.type, "button");
  assert.equal(nodes.result.hidden, true);
  assert.ok(!actions.descendants().some(node => ["details", "summary", "select", "input"].includes(node.tagName)));
  assert.deepEqual(calls, []);
  await nodes.request.onclick();
  assert.deepEqual(calls, [["ai_rewrite", {
    provider: "claude", language: "en", model: "test-model", apiKey: "synthetic-api-key", text: original,
  }]]);
  assert.equal(nodes.draft.value, original);
  assert.equal(nodes.result.hidden, false);
  assert.equal(nodes.read.type, "button");
  assert.equal(nodes.read.attributes["aria-label"], "Read · Suggested edit");
  nodes.apply.onclick();
  assert.equal(nodes.draft.value, "Example project took three days.");
  assert.equal(nodes.result.hidden, true);
});

test("local rewrite uses the saved Ollama model and omits the other provider's key", async () => {
  const aiPreferences = {provider: "ollama", models: {ollama: "local-model"}, apiKey: "synthetic-key"};
  const {nodes, calls} = editor(() => "Example result", "en", aiPreferences);
  await nodes.request.onclick();
  assert.deepEqual(calls, [["ai_rewrite", {
    provider: "ollama", model: "local-model", apiKey: null, language: "en", text: nodes.draft.value,
  }]]);
});

test("rewrite sends the Codex model selected in Settings without looking up the list", async () => {
  const {nodes, calls} = editor(() => "Example result", "en", {provider: "codex", models: {codex: "test-codex-model"}});
  await nodes.request.onclick();
  assert.deepEqual(calls, [["ai_rewrite", {
    provider: "codex", model: "test-codex-model", apiKey: null, language: "en", text: nodes.draft.value,
  }]]);
});

test("Claude Code rewrites use the CLI model and never send a Claude API key", async () => {
  for (const model of ["", "sonnet"]) {
    const aiPreferences = {provider: "claudeCode", models: {claudeCode: model, claude: "api-model"}, apiKey: "test-key"};
    const {nodes, calls} = editor(() => "Example result", "en", aiPreferences);
    await nodes.request.onclick();
    assert.deepEqual(calls, [["ai_rewrite", {
      provider: "claudeCode", model: model || null, apiKey: null, language: "en", text: nodes.draft.value,
    }]]);
  }
});

test("a failed Claude Code login can be retried without changing provider or model", async () => {
  const nodes = controls();
  let attempts = 0;
  const settings = bindProvider(nodes, {lang: "ru", aiPreferences: {provider: "claudeCode", models: {claudeCode: "sonnet"}},
    isCurrent: () => true, invoke(command) {
      assert.equal(command, "ai_login_claude_code");
      if (++attempts === 1) throw Error("Вход отменён. / Login cancelled.");
    }});
  assert.equal(nodes.request.textContent, "Отправить в Anthropic");
  assert.equal(nodes.login.textContent, "Войти через Claude Code");
  await nodes.login.onclick();
  assert.equal(nodes.status.textContent, "Вход отменён.");
  assert.equal(nodes.login.disabled, false);
  await nodes.login.onclick();
  assert.equal(nodes.status.textContent, "Вход в Claude Code выполнен.");
  assert.deepEqual(settings.options(), {provider: "claudeCode", model: "sonnet", apiKey: null});
});

test("managing providers retains both model names and the session key when switching", () => {
  const nodes = controls();
  nodes.request.textContent = "Check connection";
  const updates = [];
  const aiPreferences = {provider: "ollama", models: {claude: "cloud-model", claudeCode: "sonnet", ollama: "local-model", codex: "codex-model"}, apiKey: ""};
  const settings = bindProvider(nodes, {lang: "en", aiPreferences, managePreferences: true},
    () => updates.push(settings.preferences()));
  assert.deepEqual(updates, []);
  nodes.provider.value = "claude";
  nodes.provider.onchange();
  nodes.key.value = " synthetic-key ";
  nodes.key.oninput();
  assert.equal(updates.at(-1).apiKey, "synthetic-key");
  nodes.provider.value = "ollama";
  nodes.provider.onchange();
  assert.deepEqual(settings.options(), {provider: "ollama", model: "local-model", apiKey: null});
  assert.deepEqual(updates.at(-1), {...aiPreferences, apiKey: "synthetic-key"});
  assert.equal(nodes.request.textContent, "Check connection");
  nodes.provider.value = "claude";
  nodes.provider.onchange();
  assert.equal(nodes.key.value.trim(), "synthetic-key");
});

test("changed or closed editors ignore late responses and preserve user input", async () => {
  for (const close of [false, true]) {
    let resolve;
    const {view, nodes, calls} = editor(() => new Promise(done => { resolve = done; }));
    const pending = nodes.request.onclick();
    assert.equal(nodes.request.disabled, true);
    await nodes.request.onclick();
    assert.equal(calls.length, 1);
    if (close) view.abort();
    else {
      nodes.draft.value = "New text typed during request";
      nodes.draft.dispatchEvent(new Event("input"));
    }
    resolve("Stale result");
    await pending;
    nodes.apply.onclick();
    assert.equal(nodes.result.hidden, true);
    if (!close) assert.equal(nodes.draft.value, "New text typed during request");
  }
});

test("returning to a draft reconnects to its pending suggestion and can remove it", async () => {
  const state = createRewriteState();
  let resolve;
  const original = editor(() => new Promise(done => { resolve = done; }), "en", undefined, state);
  const pending = original.nodes.request.onclick();
  original.view.abort();
  const reopened = editor(() => assert.fail("Duplicate request"), "en", undefined, state, original.nodes.draft.value);
  assert.equal(reopened.nodes.request.disabled, true);
  resolve("Same facts, clearer wording.");
  await pending;
  assert.equal(reopened.nodes.request.disabled, false);
  assert.equal(reopened.nodes.proposal.textContent, "Same facts, clearer wording.");
  reopened.nodes.dismiss.onclick();
  assert.equal(reopened.nodes.result.hidden, true);
  assert.equal(state.proposal, "");
  assert.equal(reopened.nodes.draft.value, original.nodes.draft.value);
});

test("automatic Codex model needs one request and edited drafts cannot accept an old suggestion", async () => {
  const {nodes, calls} = editor(() => "suggestion");
  await nodes.request.onclick();
  assert.deepEqual(calls, [["ai_rewrite", {
    provider: "codex", model: null, apiKey: null, language: "en", text: nodes.draft.value,
  }]]);
  nodes.draft.value += " added after receiving suggestion";
  nodes.draft.dispatchEvent(new Event("input"));
  assert.equal(nodes.result.hidden, true);
  nodes.apply.onclick();
  assert.match(nodes.draft.value, /added after/);
});

test("settings read the active Codex account and refresh it after sign-out", async () => {
  const nodes = controls();
  let finishInitial;
  const calls = [];
  bindProvider(nodes, {lang: "en", aiPreferences: {provider: "codex"}, showAccount: true,
    isCurrent: () => true, invoke(command) {
      calls.push(command);
      if (calls.length === 1) return new Promise(resolve => { finishInitial = resolve; });
      return command === "ai_codex_account" ? {signedIn: false} : undefined;
    }});
  assert.equal(nodes.accountStatus.textContent, "Checking Codex account…");
  finishInitial({signedIn: true, email: "example@example.test"});
  await Promise.resolve();
  assert.equal(nodes.accountStatus.textContent, "ChatGPT account · example@example.test");
  await nodes.logout.onclick();
  assert.equal(nodes.accountStatus.textContent, "Not signed in to ChatGPT.");
  assert.deepEqual(calls, ["ai_codex_account", "ai_logout_codex", "ai_codex_account"]);
});

test("an account lookup that finishes after a provider switch stays hidden", async () => {
  const nodes = controls();
  let finish;
  bindProvider(nodes, {lang: "en", aiPreferences: {provider: "codex"}, showAccount: true,
    isCurrent: () => true, invoke: () => new Promise(resolve => { finish = resolve; })});
  nodes.provider.value = "ollama";
  nodes.provider.onchange();
  finish({signedIn: true, email: "stale@example.test"});
  await Promise.resolve();
  assert.equal(nodes.accountStatus.hidden, true);
  assert.equal(nodes.accountStatus.textContent, "");
});

test("errors and input limits leave draft usable for a manual save or retry", async () => {
  const {nodes, calls} = editor(() => { throw Error("Provider offline"); });
  nodes.draft.value = " ";
  await nodes.request.onclick();
  assert.equal(calls.length, 0);
  assert.equal(nodes.draft.focused, true);
  nodes.draft.value = "😀".repeat(32_001);
  await nodes.request.onclick();
  assert.equal(calls.length, 0);
  nodes.draft.value = "😀".repeat(32_000);
  await nodes.request.onclick();
  assert.equal(calls.length, 1);
  assert.equal(nodes.draft.value, "😀".repeat(32_000));
  assert.equal(nodes.request.disabled, false);
  assert.match(nodes.status.textContent, /offline/);
});

test("incomplete configuration points to Settings and leaves the draft available", async () => {
  for (const aiPreferences of [{provider: "ollama"}, {provider: "claude", models: {claude: "test"}}]) {
    const {nodes, calls} = editor(() => assert.fail("Unexpected connection"), "ru", aiPreferences);
    const draft = nodes.draft.value;
    await nodes.request.onclick();
    assert.equal(calls.length, 0);
    assert.match(nodes.status.textContent, /«Настройки» → «ИИ и расшифровка»/);
    assert.equal(nodes.draft.value, draft);
  }
});

test("Russian provider errors remain in the editor alongside the original draft", async () => {
  const {nodes, calls} = editor(() => {
    throw "Не удалось подключиться к Ollama. Проверьте, что локальный сервер запущен. / Could not reach Ollama. Check that the local server is running.";
  }, "ru", {provider: "ollama", models: {ollama: "installed-model"}});
  const draft = nodes.draft.value;
  await nodes.request.onclick();
  assert.equal(nodes.status.textContent, "Не удалось подключиться к Ollama. Проверьте, что локальный сервер запущен.");
  assert.equal(nodes.draft.value, draft);
  assert.equal(nodes.result.hidden, true);
  assert.equal(calls.length, 1);
});
