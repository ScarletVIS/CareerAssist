import assert from "node:assert/strict";
import test from "node:test";
import {renderTelegramApply} from "../../desktop/components/telegram-apply.mjs";

function view(t, handle) {
  class Element {
    children = [];
    attributes = {};
    constructor(tag) { this.tag = tag; }
    append(...children) { this.children.push(...children); }
    replaceChildren(...children) { this.children = children; }
    setAttribute(key, value) { this.attributes[key] = value; }
  }
  const previous = globalThis.document;
  globalThis.document = {createElement: tag => new Element(tag)};
  t.after(() => { globalThis.document = previous; });
  const content = new Element("main");
  const commands = [];
  const snapshot = {rule: {enabled: false, channelId: 17, resumeId: 3, dailyLimit: 5, message: ""}, history: []};
  const ctx = {lang: "en", content, toolbar: new Element("div"), isCurrent: () => true,
    async invoke(command, args) {
      commands.push([command, args]);
      if (command === "telegram_apply_state") return structuredClone(snapshot);
      if (command === "scheduled_sources") return [
        {id: 17, name: "Hiring", provider: "telegram", mode: "active"},
        {id: 17, name: "Other provider", provider: "hh", mode: "active"},
        {id: 18, name: "Paused channel", provider: "telegram", mode: "paused"},
      ];
      if (command === "resume_options") return {items:[{id:3,title:"My résumé"}], more:false, selected:null};
      return handle?.(command, args);
    },
  };
  const tree = item => [item, ...item.children.flatMap(tree)];
  const find = predicate => tree(content).find(predicate);
  return {ctx, commands, snapshot, find};
}

test("Telegram applies only with the chosen channel and general résumé; reload and pause keep draft edits", async t => {
  const ui = view(t);
  const refresh = await renderTelegramApply(ui.ctx);
  for (const text of ["Other provider", "Paused channel", "Specific resume"]) {
    assert.equal(ui.find(n => n.textContent?.includes(text)), undefined);
  }
  const message = ui.find(n => n.tag === "textarea");
  assert.equal(message.maxLength, 800);
  message.value = " My application ";
  ui.find(n => n.type === "number").value = "7";
  await ui.find(n => n.tag === "form").onsubmit({preventDefault() {}});
  assert.deepEqual(ui.commands.at(-1), ["telegram_apply_save", {rule: {
    enabled: true, channelId: 17, resumeId: 3, dailyLimit: 7, message: "My application",
  }}]);
  message.value = "Unsaved draft";
  ui.snapshot.rule.enabled = true;
  await refresh();
  assert.equal(message.value, "Unsaved draft");
  await ui.find(n => n.textContent === "Pause submissions").onclick();
  assert.deepEqual(ui.commands.at(-1), ["telegram_apply_pause", undefined]);
});

test("setup export and account check are explicit, and authorization errors preserve settings", async t => {
  const ui = view(t, async command => {
    if (command === "telegram_apply_export_login") return true;
    if (command === "telegram_apply_account") return "123";
    throw Error("Войдите в Telegram. / Sign in to Telegram.");
  });
  await renderTelegramApply(ui.ctx);
  assert.equal(ui.commands.length, 3);
  await ui.find(n => n.textContent === "Save setup script").onclick();
  assert(ui.find(n => n.textContent?.startsWith("Script saved.")));
  await ui.find(n => n.textContent === "Check connection").onclick();
  assert(ui.find(n => n.textContent === "Connected Telegram account #123"));
  const message = ui.find(n => n.tag === "textarea");
  message.value = "Keep my letter";
  await ui.find(n => n.tag === "form").onsubmit({preventDefault() {}});
  assert.equal(ui.find(n => n.attributes.role === "alert").textContent, "Sign in to Telegram.");
  assert.equal(message.value, "Keep my letter");
  assert.equal(ui.find(n => n.type === "submit").textContent, "Enable automatic submissions");
});

test("history shows delivery state and recipient and opens only a public post", async t => {
  const ui = view(t);
  const entry = {title: "Engineer", status: "uncertain", recipient: "@hiringexample", attemptedAt: 1700000000,
    message: "Доставка не подтверждена. / Verify delivery.", postUrl: "https://t.me/demo_jobs/14"};
  ui.snapshot.history = [entry, {...entry, postUrl: "https://t.me.evil.example/demo_jobs/1", title: "Invalid link"}];
  await renderTelegramApply(ui.ctx);
  assert(ui.find(n => n.textContent?.includes("Submission unconfirmed · @hiringexample")));
  assert(ui.find(n => n.textContent === "Verify delivery."));
  assert.equal(ui.find(n => n.tag === "a" && n.textContent === "Invalid link"), undefined);
  await ui.find(n => n.tag === "a" && n.textContent === "Engineer").onclick({preventDefault() {}});
  assert.deepEqual(ui.commands.at(-1), ["telegram_apply_open_post", {url: entry.postUrl}]);
});
