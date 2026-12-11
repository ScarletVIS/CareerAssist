import assert from "node:assert/strict";
import test from "node:test";
import {openSettings} from "../../desktop/components/settings.mjs";

test("appearance and AI defaults reopen without the Claude session key", () => {
  const values = new Map();
  let writes = 0;
  const storage = {
    getItem: key => values.get(key) ?? null,
    setItem(key, value) { writes++; values.set(key, value); },
  };
  const root = {dataset: {}};
  const settings = openSettings(storage, root);
  assert.equal(root.dataset.theme, "system");
  assert.equal(settings.aiPreferences.provider, "ollama");
  settings.setTheme("dark");
  assert.equal(root.dataset.theme, "dark");
  const models = {claude: "demo-claude", ollama: "demo:3b"};
  settings.setAiPreferences({provider: "claude", models, apiKey: ""});
  const writesBeforeKeyEntry = writes;
  settings.setAiPreferences({provider: "claude", models, apiKey: "synthetic-test-key"});
  assert.equal(writes, writesBeforeKeyEntry);
  assert.equal(settings.aiPreferences.apiKey, "synthetic-test-key");

  const restartedRoot = {dataset: {}};
  const restarted = openSettings(storage, restartedRoot);
  assert.equal(restartedRoot.dataset.theme, "dark");
  assert.deepEqual(restarted.aiPreferences, {provider: "claude", models, apiKey: ""});
  assert.deepEqual(JSON.parse(values.get("careerassist.aiPreferences")), {provider: "claude", models});
});
