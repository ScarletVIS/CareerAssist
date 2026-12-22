import assert from "node:assert/strict";
import test from "node:test";
import {setupAutoApply} from "./auto-apply-view.mjs";

test("Telegram and employer websites enable and pause independently, retaining unsaved Telegram edits", async t => {
  const {open, actions, pause, refresh} = await setupAutoApply(t);
  const flow = open("telegram");
  assert.equal(flow.find(n => n.tag === "textarea"), undefined);
  assert.ok(flow.find(n => n.textContent?.includes("Before each résumé is sent on Telegram")));
  flow.find(n => n.max === "200").value = "7";
  assert.deepEqual(actions, []);
  assert.ok(flow.find(n => n.tag === "small" && n.textContent.includes("OpenAI")));
  assert.equal(flow.find(n => n.textContent?.includes("contact@example.org")), undefined);
  await flow.button("Enable automatic submissions").onclick();
  assert.deepEqual(actions, [["telegram_apply_save", {rule: {
    enabled: true, requireConfirmation: false, intervalMinutes: 0, channelIds: [17], resumeId: 3, dailyLimit: 7, letterProvider: "codex",
    filters: {minMatch: 0, keySkills: [], exclude: [], includeCases: false},
  }}]]);
  assert.equal(pause("external"), undefined);
  const websites = open("external");
  await websites.button("Enable automatic submissions").onclick();
  assert.ok(pause("external"));

  open("telegram");
  assert.ok(pause("telegram"));
  flow.find(n => n.max === "200").value = "8";
  await refresh("telegram");
  assert.equal(flow.find(n => n.max === "200").value, "8");
  await pause("telegram").onclick();
  assert.deepEqual(actions.at(-1), ["telegram_apply_pause", undefined]);
  assert.equal(pause("telegram"), undefined);
  open("external");
  assert.ok(pause("external"));
  open("telegram");
  assert.equal(flow.find(n => n.max === "200").value, "8");
});

test("setup export and account check are explicit, and authorization errors preserve settings", async t => {
  const {open, actions} = await setupAutoApply(t, {handle(command) {
    if (command === "telegram_apply_export_login") return true;
    if (command === "telegram_apply_account") return "123";
    throw Error("Войдите в Telegram. / Sign in to Telegram.");
  }});
  const flow = open("telegram");
  assert.deepEqual(actions, []);
  await flow.button("Save setup script").onclick();
  assert.ok(flow.find(n => n.textContent?.startsWith("Script saved.")));
  await flow.button("Check connection").onclick();
  assert.ok(flow.find(n => n.textContent === "Connected Telegram account #123"));
  flow.find(n => n.max === "200").value = "12";
  assert.deepEqual(actions.map(([command]) => command), ["telegram_apply_export_login", "telegram_apply_account"]);
  await flow.button("Enable automatic submissions").onclick();
  assert.ok(flow.find(n => n.attributes.role === "alert" && n.textContent === "Sign in to Telegram."));
  assert.ok(flow.button("Enable automatic submissions"));
  assert.equal(flow.find(n => n.className === "auto-apply-advanced").open, true);
  assert.equal(flow.find(n => n.max === "200").value, "12");
});

test("one rule includes every active Telegram channel without an individual picker", async t => {
  const {open, actions, content} = await setupAutoApply(t, {sources: [
    {provider: "telegram", id: 17, name: "Channel A", mode: "active"},
    {provider: "telegram", id: 18, name: "Channel B", mode: "active"},
    {provider: "telegram", id: 19, name: "Paused", mode: "paused"},
    {provider: "hh", id: 20, mode: "active"},
  ]});
  const flow = open("telegram");
  assert.equal(content.find(n => n.textContent === "Channel A"), undefined);
  assert.ok(flow.find(n => n.textContent?.startsWith("All active channels · 2")));
  flow.find(n => n.max === "10080").value = "120";
  await flow.button("Enable automatic submissions").onclick();
  assert.deepEqual(actions[0][1].rule.channelIds, [17, 18]);
  assert.equal(actions[0][1].rule.intervalMinutes, 120);
});

test("missing schedules link to search settings without enabling anything", async t => {
  const {open, actions} = await setupAutoApply(t, {sources: []});
  for (const key of ["telegram", "external"]) {
    const flow = open(key);
    assert.equal(flow.button("Manage scheduled search").onclick(), "sources");
    assert.ok(flow.button("Enable automatic submissions"));
  }
  assert.deepEqual(actions, []);
});

test("pending account verification locks only its own form and cannot submit twice", async t => {
  let finish;
  const {open, actions} = await setupAutoApply(t, {handle: () => new Promise(resolve => { finish = resolve; })});
  const flow = open("telegram");
  const form = flow.find(n => n.tag === "form");
  const enable = flow.button("Enable automatic submissions");
  const saving = enable.onclick();
  assert.equal(form.inert, true);
  await enable.onclick();
  assert.equal(actions.length, 1);
  assert.equal(open("external").find(n => n.tag === "form").inert, false);
  finish();
  await saving;
  assert.equal(form.inert, false);
  assert.ok(open("telegram").button("Save changes"));
});
