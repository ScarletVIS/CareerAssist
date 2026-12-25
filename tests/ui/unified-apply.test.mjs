import assert from "node:assert/strict";
import test from "node:test";
import {setupAutoApply} from "./auto-apply-view.mjs";

function check(form, name, checked) {
  const choice = form.find(node => node.tag === "label" && node.children[1]?.textContent === name);
  assert.ok(choice, name);
  const input = choice.children[0];
  input.checked = checked;
  input.onchange();
}

const enable = "Enable automatic submissions";
const sender = "demo@example.org";
const mailbox = {connected: true, canSend: true, email: sender};
const connect = "Allow sending through Gmail";

test("only explicit Google consent enables sending, and a declined consent preserves the draft", async t => {
  const {open, actions, refresh} = await setupAutoApply(t, {
    mailbox: {...mailbox, canSend: false},
    handle(command) {
      if (command === "gmail_connect" && actions.length === 1) throw Error("Отменено / Cancelled");
      if (command === "gmail_connect") return mailbox;
    },
  });
  const flow = open("unified");
  check(flow, "Telegram", false);
  assert.ok(flow.button(enable).disabled);
  check(flow, "GeekJob", true);
  check(flow, "getmatch", true);
  check(flow, "Talanto", true);
  check(flow, "Employer website forms", false);
  assert.ok(flow.button(enable).disabled);
  check(flow, "Send via Gmail", true);
  assert.ok(flow.find(n => n.href === "https://homeassistjob.com/en/privacy/"));
  await refresh("unified");
  assert.deepEqual(actions, []);
  assert.ok(flow.button(enable).disabled);
  await flow.button(connect).onclick();
  assert.ok(flow.find(n => n.textContent === "Cancelled"));
  assert.ok(flow.button(enable).disabled);
  await flow.button(connect).onclick();
  assert.ok(flow.find(n => n.textContent?.includes(sender)));
  assert.equal(flow.button(enable).disabled, false);
  await flow.button(enable).onclick();
  assert.deepEqual(actions.slice(0, 2), [["gmail_connect", {send: true}], ["gmail_connect", {send: true}]]);
  assert.deepEqual(actions[2], ["unified_apply_save", {dryRun: false, reviewedContacts: {name: "Demo", email: "contact@example.org"},
    rule: {enabled: true, providers: ["geekjob", "getmatch", "talanto"], gmail: true, forms: false, sender,
      resumeId: 3, intervalMinutes: 0, dailyLimit: 5, requireConfirmation: true, letterProvider: "codex", origins: [],
      filters: {minMatch: 0, keySkills: [], exclude: [], includeCases: false}}}]);
});

test("form destinations are explicit and unsaved changes survive a channel refresh", async t => {
  const {open, actions, refresh, pause} = await setupAutoApply(t);
  const flow = open("unified");
  check(flow, "Wait for approval before sending", false);
  assert.ok(flow.find(n => n.textContent?.includes("All forms require your approval")));
  const sites = flow.find(n => n.tag === "textarea");
  sites.value = "https://jobs.example.org\n https://careers.example.com ";
  sites.oninput();
  assert.ok(flow.find(n => n.textContent?.includes("submitted automatically")));
  await refresh("unified");
  await flow.button(enable).onclick();
  assert.deepEqual(actions[0][1].rule.origins, ["https://jobs.example.org", "https://careers.example.com"]);
  assert.equal(actions[0][1].rule.gmail, false);
  assert.equal(actions[0][1].rule.sender, "");
  await pause("unified").onclick();
  assert.equal(actions[1][0], "unified_apply_pause");
});

test("test mode allows new sources without Gmail, résumé, AI or contacts, then pauses all rules", async t => {
  const {content, open, actions, rules} = await setupAutoApply(t, {
    profile: null, contacts: null, aiPreferences: {}, resumeId: 0, resumes: () => ({items: []}),
    enabled: true, reviews: {external: [{id: "old", title: "Old review"}]},
  });
  const flow = open("unified");
  assert.ok(flow.button(enable).disabled);
  assert.ok(content.button("Review"));
  await content.button("Start test mode").onclick();
  assert.equal(content.button("Review"), undefined);
  assert.ok(rules.external.enabled);
  assert.equal(flow.find(n => n.className === "auto-apply-advanced"), undefined);
  check(flow, "Send via Gmail", true);
  assert.equal(flow.button(connect), undefined);
  assert.equal(flow.button("Test this rule").disabled, false);
  await flow.button("Test this rule").onclick();
  assert.deepEqual(actions[0], ["set_apply_dry_run", {enabled: true}]);
  assert.deepEqual(actions[1], ["unified_apply_save", {dryRun: true, reviewedContacts: null,
    rule: {enabled: true, providers: ["telegram"], gmail: true, forms: true, sender: "",
      resumeId: 0, intervalMinutes: 0, dailyLimit: 5, requireConfirmation: true, letterProvider: null, origins: [],
      filters: {minMatch: 0, keySkills: [], exclude: [], includeCases: false}}}]);
  await content.button("End test mode").onclick();
  assert.deepEqual(actions[2], ["set_apply_dry_run", {enabled: false}]);
  assert.ok(Object.values(rules).every(rule => !rule.enabled));
  assert.ok(flow.button(enable).disabled);
});

test("test mode survives reload and can safely be left without starting real submissions", async t => {
  const {content, open, actions} = await setupAutoApply(t, {dryRun: true, unified: {gmail: true, sender}, mailbox});
  await open("external").button("Test this rule").onclick();
  assert.equal(actions[0][1].dryRun, true);
  const flow = open("unified");
  assert.equal(flow.button(connect), undefined);
  await content.button("End test mode").onclick();
  assert.equal(actions.length, 2);
  assert.equal(flow.button(enable).disabled, false);
  await flow.button(enable).onclick();
  assert.equal(actions[2][1].dryRun, false);
  assert.equal(actions[2][1].rule.sender, sender);
});

test("a failed mode change keeps the original mode and does not enable sending", async t => {
  const {content, open, actions} = await setupAutoApply(t, {dryRun: true, handle() { throw Error("Busy"); }});
  await content.button("End test mode").onclick();
  assert.ok(content.find(n => n.textContent === "Busy"));
  assert.ok(open("unified").button("Test this rule"));
  assert.deepEqual(actions, [["set_apply_dry_run", {enabled: false}]]);
});

test("unified approval opens the original post and authorizes only the latest reviewed message", async t => {
  const review = {id: "first", title: "QA", recipient: "jobs@example.org", contacts: sender, resume: "QA CV",
    message: "First text", minLength: 1, maxLength: 100, url: "https://talanto.work/jobs/demo"};
  const reviews = {unified: [review]};
  const {content, actions} = await setupAutoApply(t, {reviews, handle(command) {
    if (command === "apply_review_edit") return "second";
    if (command === "unified_apply_decide") { reviews.unified = []; return 1; }
  }});
  content.button("Review").onclick();
  const dialog = content.find(n => n.tag === "dialog");
  await dialog.button("Open job posting").onclick();
  const input = dialog.find(n => n.tag === "textarea");
  input.value = "Edited";
  input.oninput();
  await dialog.button("Send").onclick();
  assert.deepEqual(actions, [
    ["unified_apply_open", {url: review.url}],
    ["apply_review_edit", {telegram: false, unified: true, id: "first", message: "Edited"}],
    ["unified_apply_decide", {id: "second", approve: true}],
  ]);
});
