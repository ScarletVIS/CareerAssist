import assert from "node:assert/strict";
import test from "node:test";
import {createApplyReviews} from "../../desktop/components/auto-apply-review.mjs";
import {setupAutoApply} from "./auto-apply-view.mjs";

const preview = {
  id: "opaque-id", title: "Developer", recipient: "@recruiter_demo", contacts: "Telegram #123",
  message: "Generated message", minLength: 1, maxLength: 1024, resume: "Reviewed résumé", description: "Job details", url: "https://t.me/fixture_jobs/17",
};

for (const channel of ["external", "telegram"]) {
  test(channel + " can start with no schedules and opt in to review independently of AI cases", async t => {
    const {open, actions} = await setupAutoApply(t, {sources: []});
    const form = open(channel);
    const checkbox = form.find(n => n.parent?.className === "intake-choice apply-confirmation" && n.type === "checkbox");
    assert.equal(checkbox.checked, false);
    checkbox.checked = true;
    checkbox.onchange();
    assert.deepEqual(actions, []);
    await form.button("Enable automatic submissions").onclick();
    const [command, {rule}] = actions[0];
    assert.equal(command, channel + "_apply_save");
    assert.equal(rule.requireConfirmation, true);
    assert.equal(rule.filters.includeCases, false);
    assert.deepEqual(channel === "telegram" ? rule.channelIds : rule.searchIds, []);
    checkbox.checked = false;
    checkbox.onchange();
    assert.ok(form.find(n => n.textContent?.includes("Saving clears the queue")));
  });

  for (const approve of [true, false]) {
    test(channel + " previews the payload, closes without sending and records only one explicit decision " + approve, async t => {
      const item = channel === "telegram" ? preview : {...preview, recipient: "https://jobs.example.org/123",
        contacts: "Example · test@example.org", message: "", minLength: 0, maxLength: 0, url: "https://hh.ru/vacancy/123"};
      const reviews = {[channel]: [item]};
      let finish;
      const {content, actions, refresh} = await setupAutoApply(t, {reviews, requireConfirmation: true,
        handle: () => new Promise(resolve => { finish = resolve; })});
      content.button("Review").onclick();
      const dialog = content.find(n => n.tag === "dialog");
      for (const label of [item.title, item.recipient, item.contacts, item.resume, item.description]) {
        assert.ok(dialog.find(n => n.textContent === label));
      }
      const input = dialog.find(n => n.tag === "textarea");
      if (channel === "external") {
        assert.equal(input, undefined);
        assert.ok(dialog.find(n => n.textContent?.includes("There is no cover letter field")));
      } else assert.equal(input.value, item.message);
      dialog.button("Close").onclick();
      assert.deepEqual(actions, []);
      content.button("Review").onclick();
      const decide = dialog.button(approve ? "Send" : "Skip");
      const saving = decide.onclick();
      assert.ok(decide.disabled);
      await decide.onclick();
      reviews[channel] = [];
      await refresh(channel);
      assert.equal(dialog.open, true);
      finish(approve ? 1 : 0);
      await saving;
      assert.equal(dialog.open, false);
      assert.deepEqual(actions, [[channel + "_apply_decide", {id: item.id, approve}]]);
      assert.equal(content.button("Review"), undefined);
      assert.ok(content.find(n => n.textContent === (approve ? "Application sent" : "Application skipped")));
    });
  }
}

test("a removed preview cannot be confirmed after the scheduler refreshes", async t => {
  const reviews = {telegram: [preview]};
  const {content, refresh, actions} = await setupAutoApply(t, {reviews});
  content.button("Review").onclick();
  const send = content.button("Send");
  reviews.telegram = [];
  await refresh("telegram");
  await send.onclick();
  assert.equal(content.button("Review"), undefined);
  assert.deepEqual(actions, []);
});

test("keep the delivery warning if a reserved job disappears during the request", async t => {
  const reviews = {telegram: [preview]};
  let fail;
  const {content, refresh} = await setupAutoApply(t, {reviews, handle: () => new Promise((_, reject) => { fail = reject; })});
  content.button("Review").onclick();
  const decision = content.button("Send").onclick();
  reviews.telegram = [];
  await refresh("telegram");
  fail(Error("Delivery uncertain"));
  await decision;
  assert.ok(content.find(n => n.attributes.role === "alert" && n.textContent === "Delivery uncertain"));
  assert.equal(content.button("Send"), undefined);
});

test("a temporary failure retains the preview and permits a later decision", async t => {
  const {content} = await setupAutoApply(t, {reviews: {telegram: [preview]}, handle() { throw Error("Daily limit"); }});
  content.button("Review").onclick();
  await content.button("Send").onclick();
  assert.ok(content.find(n => n.attributes.role === "alert" && n.textContent === "Daily limit"));
  assert.equal(content.button("Send").disabled, false);
});

function edit(content, text) {
  const input = content.find(n => n.id === "apply-review-message");
  input.value = text;
  input.oninput();
  return input;
}

for (const channel of ["external", "telegram"]) {
  test(channel + " sends the saved edit by its new ID and never passes recipient data to the command", async t => {
    const reviews = {[channel]: [preview]};
    const {content, actions} = await setupAutoApply(t, {reviews, handle(command) {
      if (command === "apply_review_edit") return "edited";
      reviews[channel] = [];
      return 1;
    }});
    content.button("Review").onclick();
    const message = "Hello!\n\nI’m interested in this position.";
    edit(content, message);
    await content.button("Send").onclick();
    assert.deepEqual(actions, [
      ["apply_review_edit", {id: preview.id, telegram: channel === "telegram", message}],
      [channel + "_apply_decide", {id: "edited", approve: true}],
    ]);
    assert.ok(content.find(n => n.textContent === "Application sent"));
  });

  test(channel + " persists edits on close without approval and uses them on reopen", async t => {
    const reviews = {[channel]: [preview]};
    const {content, actions, refresh} = await setupAutoApply(t, {reviews, handle(command, args) {
      assert.equal(command, "apply_review_edit");
      reviews[channel] = [{...preview, message: args.message, id: "saved"}];
      return "saved";
    }});
    content.button("Review").onclick();
    const message = "Updated text";
    const input = edit(content, message);
    await refresh(channel);
    assert.equal(input.value, message);
    await content.button("Save and close").onclick();
    assert.equal(content.button("Send"), undefined);
    content.button("Review").onclick();
    assert.equal(content.find(n => n.id === input.id).value, message);
    edit(content, "Draft");
    content.button("Undo edits").onclick();
    assert.equal(content.find(n => n.id === input.id).value, message);
    await content.button("Close").onclick();
    assert.equal(actions.length, 1);
  });
}

test("field validation counts UTF-16, supports undo and never saves when skipping", async t => {
  const reviews = {external: [{...preview, minLength: 2, maxLength: 4, message: "Test"}]};
  const {content, actions} = await setupAutoApply(t, {reviews, handle() { reviews.external = []; }});
  content.button("Review").onclick();
  const send = content.button("Send");
  for (const text of [" ", "a", "abc😀", "a\0b"]) {
    const input = edit(content, text);
    assert.equal(input.attributes["aria-invalid"], "true");
    assert.equal(send.disabled, true);
    await send.onclick();
    assert.deepEqual(actions, []);
  }
  edit(content, "ab😀");
  assert.equal(send.disabled, false);
  assert.ok(content.find(n => n.textContent === "4 / 4"));
  await content.button("Skip").onclick();
  assert.deepEqual(actions, [["external_apply_decide", {id: preview.id, approve: false}]]);
});

test("failed draft save retains the edit, blocks approval and allows a retry with Escape", async t => {
  const reviews = {telegram: [preview]};
  const {content, actions} = await setupAutoApply(t, {reviews, handle(command, args) {
    if (actions.length === 1) throw Error("Failed to save");
    reviews.telegram = [{...preview, id: "edited", message: args.message}];
    return "edited";
  }});
  content.button("Review").onclick();
  const input = edit(content, "Corrected");
  await content.button("Send").onclick();
  assert.equal(actions.length, 1);
  assert.equal(input.value, "Corrected");
  assert.equal(input.readOnly, false);
  assert.ok(content.find(n => n.textContent === "Failed to save"));
  await content.find(n => n.tag === "dialog").oncancel({preventDefault() {}});
  assert.equal(actions[1][0], "apply_review_edit");
  assert.equal(content.button("Send"), undefined);
});

test("an unsuccessful send retries the saved revision without re-editing or sending twice", async t => {
  let finish;
  const reviews = {telegram: [preview]};
  const {content, actions, refresh} = await setupAutoApply(t, {reviews, handle(command, args) {
    if (command === "apply_review_edit") return new Promise(resolve => {
      finish = () => {
        reviews.telegram = [{...preview, id: "edited", message: args.message}];
        resolve("edited");
      };
    });
    if (actions.length === 2) throw Error("Daily limit");
    reviews.telegram = [];
    return 1;
  }});
  content.button("Review").onclick();
  const input = edit(content, "Corrected");
  const send = content.button("Send");
  const request = send.onclick();
  await send.onclick();
  assert.equal(input.readOnly, true);
  finish();
  await refresh("telegram");
  await request;
  assert.equal(input.readOnly, false);
  assert.equal(input.value, "Corrected");
  assert.equal(send.disabled, false);
  await send.onclick();
  assert.equal(actions.length, 3);
  assert.deepEqual(actions[1], ["telegram_apply_decide", {id: "edited", approve: true}]);
  assert.deepEqual(actions[2], actions[1]);
});

test("the list retains the saved edit if another preview arrived during editing and the next refresh fails", async t => {
  await setupAutoApply(t);
  const ui = createApplyReviews({
    tr: (_, en) => en, lang: "en", isCurrent: () => true,
    invoke: async () => "new-version",
  }, async () => { throw Error("Offline"); });
  ui.update("telegram", [{...preview}]);
  ui.section.button("Review").onclick();
  edit(ui.dialog, "New message");
  ui.update("telegram", [{...preview}, {...preview, id: "second"}]);
  await ui.dialog.button("Save and close").onclick();
  ui.section.button("Review").onclick();
  assert.equal(ui.dialog.find(n => n.tag === "textarea").value, "New message");
});
