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
  assert.equal(flow.find(n => n.tag === "textarea"), undefined);
  assert.ok(flow.find(n => n.textContent?.includes("Before each résumé is sent on Telegram")));
  flow.find(n => n.type === "number").value = "7";
  await flow.next();
  assert.deepEqual(actions, []);
  assert.ok(flow.find(n => n.tag === "dd" && n.textContent.includes("OpenAI")));
  assert.equal(flow.find(n => n.textContent?.includes("contact@example.org")), undefined);
  await flow.button("Enable automatic submissions").onclick();
  assert.deepEqual(actions, [["telegram_apply_save", {rule: {
    enabled: true, channelIds: [17], resumeId: 3, dailyLimit: 7, letterProvider: "codex",
    filters: {minMatch: 0, keySkills: [], exclude: [], includeCases: false},
  }}]]);
  assert.equal(pause("external"), undefined);
  const websites = open("external");
  await websites.next();
  await websites.next();
  await websites.button("Enable automatic submissions").onclick();
  assert.ok(pause("telegram"));
  assert.ok(pause("external"));

  await open("telegram").next();
  flow.find(n => n.type === "number").value = "8";
  await refresh("telegram");
  assert.equal(flow.find(n => n.type === "number").value, "8");
  flow.button("Back").onclick();
  await pause("telegram").onclick();
  assert.deepEqual(actions.at(-1), ["telegram_apply_pause", undefined]);
  assert.equal(pause("telegram"), undefined);
  assert.ok(pause("external"));
  await flow.next();
  assert.equal(flow.find(n => n.type === "number").value, "8");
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
  flow.find(n => n.type === "number").value = "12";
  await flow.next();
  assert.deepEqual(actions.map(([command]) => command), ["telegram_apply_export_login", "telegram_apply_account"]);
  await flow.button("Enable automatic submissions").onclick();
  assert.ok(flow.find(n => n.attributes.role === "alert" && n.textContent === "Sign in to Telegram."));
  assert.ok(flow.button("Enable automatic submissions"));
  flow.button("Back").onclick();
  assert.equal(flow.find(n => n.type === "number").value, "12");
});

test("connecting a directory channel unlocks review but never enables submissions by itself", async t => {
  const {open, actions} = await setupAutoApply(t, {
    sources: [],
    handle(command, args) {
      if (command === "add_telegram_sources") return [{
        ...args.channels[0], provider: "telegram", id: 105, mode: "active",
        query: "https://t.me/" + args.channels[0].channel, interval: args.interval, filter: args.filter,
      }];
    },
  });
  const flow = open("telegram");
  assert.ok(flow.button("Next").disabled);
  const channel = flow.find(n => n.type === "checkbox");
  channel.checked = true;
  channel.onchange();
  assert.ok(flow.button("Next").disabled);
  const skills = flow.find(n => n.attributes.role === "combobox" && n.parent.textContent === "Required skills");
  skills.value = "SQL";
  skills.oninput();
  skills.onkeydown({key: "Enter", preventDefault() {}});
  await flow.button("Connect channels · 1").onclick();
  assert.equal(flow.button("Next").disabled, false);
  await flow.next();
  await flow.next();
  assert.ok(flow.find(n => n.tag === "dd" && n.textContent.includes("@" + channel.value)));
  assert.ok(flow.find(n => n.tag === "dd" && n.textContent === "SQL"));
  assert.deepEqual(actions.map(([command]) => command), ["add_telegram_sources"]);
  await flow.button("Enable automatic submissions").onclick();
  assert.equal(actions[1][0], "telegram_apply_save");
  assert.deepEqual(actions[1][1].rule.channelIds, [105]);
  assert.equal(actions[1][1].rule.letterProvider, "codex");
  assert.deepEqual(actions[1][1].rule.filters.keySkills, ["SQL"]);
});

test("a single reviewed rule includes every selected schedule and one shared limit", async t => {
  const sources = [17, 18, 19].map(id => ({id, provider: "telegram", name: "Jobs " + id,
    mode: id === 19 ? "paused" : "active", query: "https://t.me/jobs_" + id}));
  const {open, actions} = await setupAutoApply(t, {sources});
  const flow = open("telegram");
  flow.button("Connected").onclick();
  flow.button("Select results").onclick();
  assert.ok(flow.find(n => n.textContent === "Channels selected · 2"));
  flow.button("Skip to selected channels").onclick();
  assert.equal(document.activeElement.textContent, "Channels selected · 2");
  await flow.next();
  assert.ok(flow.find(n => n.textContent === "Shared daily limit"));
  await flow.next();
  const review = flow.find(n => n.className === "auto-apply-review-channels");
  assert.match(review.textContent, /@jobs_17\nJobs 18 · @jobs_18/);
  assert.equal(review.tabIndex, 0);
  assert.deepEqual(actions, []);
  await flow.button("Enable automatic submissions").onclick();
  assert.deepEqual(actions[0][1].rule.channelIds, [17, 18]);
  const reopened = open("telegram");
  assert.ok(reopened.find(n => n.value === "jobs_18").checked);
  reopened.button("Clear selection").onclick();
  assert.ok(reopened.button("Next").disabled);
});
