import test from "node:test";
import assert from "node:assert/strict";
import {bindRewrite} from "../../desktop/components/ai-draft.mjs";

class Control extends EventTarget {
  value = "";
  focus() { this.focused = true; }
}

function editor(respond, lang = "en") {
  const nodes = Object.fromEntries(
    "draft provider key model request apply proposal result status help modelField keyField login logout".split(" ")
      .map(name => [name, new Control()])
  );
  nodes.provider.value = "ollama";
  nodes.draft.value = "  Example project\nCompleted in 3 days.";
  const calls = [];
  const view = {open: true};
  bindRewrite(nodes, {lang, isCurrent: () => view.open, invoke(name, args) {
    calls.push([name, args]);
    return respond(name, args);
  }});
  return {nodes, calls, view, select(provider) {
    nodes.provider.value = provider;
    nodes.provider.onchange();
  }};
}

test("cloud rewrite sends only visible draft and chosen settings, then waits for acceptance", async () => {
  const {nodes, calls, select} = editor(() => "Example project took three days.");
  const original = nodes.draft.value;
  select("claude");
  assert.deepEqual(calls, []);
  nodes.model.value = "test-model";
  nodes.key.value = "synthetic-api-key";
  await nodes.request.onclick();
  assert.deepEqual(calls, [["ai_rewrite", {
    provider: "claude", language: "en", model: "test-model", apiKey: "synthetic-api-key", text: original,
  }]]);
  assert.equal(nodes.draft.value, original);
  assert.equal(nodes.result.hidden, false);
  nodes.apply.onclick();
  assert.equal(nodes.draft.value, "Example project took three days.");
  assert.equal(nodes.result.hidden, true);
  select("ollama");
  assert.equal(nodes.key.value, "");
  nodes.model.value = "local-test";
  await nodes.request.onclick();
  assert.equal(calls[1][1].apiKey, null);
  assert.equal(calls[1][1].provider, "ollama");
});

test("changed or closed editors ignore late responses and preserve user input", async () => {
  for (const close of [false, true]) {
    let resolve;
    const {nodes, calls, view, select} = editor(() => new Promise(done => { resolve = done; }));
    select("codex");
    const pending = nodes.request.onclick();
    await nodes.request.onclick();
    assert.equal(calls.length, 1);
    if (close) view.open = false;
    nodes.draft.value = "New text typed during request";
    nodes.draft.dispatchEvent(new Event("input"));
    resolve("Stale result");
    await pending;
    nodes.apply.onclick();
    assert.equal(nodes.result.hidden, true);
    assert.equal(nodes.draft.value, "New text typed during request");
  }
});

test("sign-in is explicit, separate from rewrite, and sends no draft", async () => {
  const {nodes, calls, select} = editor(() => "suggestion");
  select("codex");
  await nodes.login.onclick();
  await nodes.logout.onclick();
  assert.deepEqual(calls, [["ai_login_codex", undefined], ["ai_logout_codex", undefined]]);
  await nodes.request.onclick();
  assert.equal(calls[2][1].apiKey, null);
  assert.equal(calls[2][1].model, null);
  nodes.draft.value += " added after receiving suggestion";
  nodes.draft.dispatchEvent(new Event("input"));
  assert.equal(nodes.result.hidden, true);
  nodes.apply.onclick();
  assert.match(nodes.draft.value, /added after/);
});

test("errors and input limits leave draft usable for a manual save or retry", async () => {
  const {nodes, calls, select} = editor(() => { throw Error("Provider offline"); });
  select("claude");
  await nodes.request.onclick();
  nodes.model.value = "example-model";
  await nodes.request.onclick();
  assert.equal(calls.length, 0);
  nodes.key.value = "fixture-key";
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

test("Russian validation and provider errors keep the draft intact", async () => {
  const {nodes, calls} = editor(() => {
    throw "Не удалось подключиться к Ollama. Проверьте, что локальный сервер запущен. / Could not reach Ollama. Check that the local server is running.";
  }, "ru");
  const draft = nodes.draft.value;
  await nodes.request.onclick();
  assert.equal(calls.length, 0);
  assert.equal(nodes.status.textContent, "Введите имя модели.");
  nodes.model.value = "installed-model";
  await nodes.request.onclick();
  assert.equal(nodes.status.textContent, "Не удалось подключиться к Ollama. Проверьте, что локальный сервер запущен.");
  assert.equal(nodes.draft.value, draft);
  assert.equal(nodes.result.hidden, true);
  assert.equal(calls.length, 1);
});
