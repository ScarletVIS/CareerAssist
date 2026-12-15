import assert from "node:assert/strict";
import test from "node:test";
import {setupAutoApply} from "./auto-apply-view.mjs";

test("Telegram and employer websites enable and pause independently, retaining unsaved Telegram edits", async t => {
  const {open, actions, pause, refresh} = await setupAutoApply(t);
  const flow = open("telegram");
  for (const text of ["Engineering", "Paused channel", "Other site"]) {
    assert.equal(flow.find(n => n.textContent?.includes(text)), undefined);
  }
  await flow.next();
  const message = flow.find(n => n.tag === "textarea");
  assert.equal(message.maxLength, 800);
  message.value = " My application ";
  flow.find(n => n.type === "number").value = "7";
  await flow.next();
  assert.deepEqual(actions, []);
  assert.ok(flow.find(n => n.textContent === "My application"));
  assert.equal(flow.find(n => n.textContent?.includes("demo@example.org")), undefined);
  await flow.button("Enable automatic submissions").onclick();
  assert.deepEqual(actions, [["telegram_apply_save", {rule: {
    enabled: true, channelId: 17, resumeId: 3, dailyLimit: 7, message: "My application",
  }}]]);
  assert.equal(pause("external"), undefined);
  const websites = open("external");
  await websites.next();
  await websites.next();
  await websites.button("Enable automatic submissions").onclick();
  assert.ok(pause("telegram"));
  assert.ok(pause("external"));

  await open("telegram").next();
  flow.find(n => n.tag === "textarea").value = "Unsaved draft";
  await refresh("telegram");
  assert.equal(flow.find(n => n.tag === "textarea").value, "Unsaved draft");
  flow.button("Back").onclick();
  await pause("telegram").onclick();
  assert.deepEqual(actions.at(-1), ["telegram_apply_pause", undefined]);
  assert.equal(pause("telegram"), undefined);
  assert.ok(pause("external"));
  await flow.next();
  assert.equal(flow.find(n => n.tag === "textarea").value, "Unsaved draft");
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
  await flow.next();
  const message = flow.find(n => n.tag === "textarea");
  message.value = "Keep my letter";
  await flow.next();
  assert.deepEqual(actions.map(([command]) => command), ["telegram_apply_export_login", "telegram_apply_account"]);
  await flow.button("Enable automatic submissions").onclick();
  assert.ok(flow.find(n => n.attributes.role === "alert" && n.textContent === "Sign in to Telegram."));
  assert.ok(flow.button("Enable automatic submissions"));
  flow.button("Back").onclick();
  assert.equal(flow.find(n => n.tag === "textarea").value, "Keep my letter");
});
