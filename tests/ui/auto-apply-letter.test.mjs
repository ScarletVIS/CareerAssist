import assert from "node:assert/strict";
import test from "node:test";
import {setupAutoApply} from "./auto-apply-view.mjs";

for (const channel of ["external", "telegram"]) {
  test(`${channel} shares cases only after reviewing and saving the choice`, async t => {
    const {open, actions} = await setupAutoApply(t);
    const flow = open(channel);
    await flow.next();
    const checkbox = flow.find(n => n.type === "checkbox");
    assert.equal(checkbox.checked, false);
    const disclosure = n => n.textContent?.includes("up to three matching cases");
    assert.equal(flow.find(disclosure), undefined);
    checkbox.checked = true;
    checkbox.onchange();
    assert.ok(flow.find(disclosure));
    await flow.next();
    assert.ok(flow.find(disclosure));
    assert.deepEqual(actions, []);
    await flow.button("Enable automatic submissions").onclick();
    assert.equal(actions[0][1].rule.filters.includeCases, true);
  });

  test(`${channel} requires a configured provider even when a résumé and profile are available`, async t => {
    const {open, actions} = await setupAutoApply(t, {aiPreferences: {provider: "claude", models: {claude: "model"}}});
    const flow = open(channel);
    await flow.next();
    assert.equal(flow.button("Set up AI").onclick(), "settings");
    assert.ok(flow.button("Review settings").disabled);
    await flow.next();
    assert.equal(flow.button("Enable automatic submissions"), undefined);
    assert.deepEqual(actions, []);
  });

  test(`${channel} requires professional details and keeps the profile link available`, async t => {
    const {open, actions} = await setupAutoApply(t, {
      profile: {name: "Test", role: " ", summary: "", details: {positions: [{title: " "}]}, skills: []},
    });
    const flow = open(channel);
    await flow.next();
    assert.equal(flow.button("Open profile").onclick(), "profile");
    assert.ok(flow.button("Review settings").disabled);
    await flow.next();
    assert.equal(flow.button("Enable automatic submissions"), undefined);
    assert.deepEqual(actions, []);
  });

  test(`${channel} discloses generation, provider, cost and failures on both steps before confirming a change`, async t => {
    const {open, actions, refresh} = await setupAutoApply(t, {
      letterProvider: "claudeCode", profile: {details: {positions: [{title: "Engineer"}]}},
      aiPreferences: {provider: "claude", models: {claude: "fixture-model"}, apiKey: "test-key"},
    });
    const flow = open(channel);
    const changed = n => n.textContent?.includes("changed from Anthropic (Claude Code) to Anthropic (Claude API)");
    const description = channel === "telegram" ? "Before each résumé is sent on Telegram" : "has a cover letter field";
    for (const step of [1, 2]) {
      await flow.next();
      const text = [...flow.walk(true)].map(n => n.textContent).join(" ");
      for (const phrase of [description, "Anthropic (Claude API)", "desired roles", "job requirements", "may incur charges",
        "skip the application"]) assert.ok(text.includes(phrase), phrase);
      for (const secret of ["fixture-model", "test-key"]) assert.ok(!text.includes(secret));
      if (step === 1) assert.ok(flow.find(changed));
      assert.deepEqual(actions, []);
    }
    await flow.button("Enable automatic submissions").onclick();
    assert.equal(actions.length, 1);
    const [[command, args]] = actions;
    assert.equal(command, channel + "_apply_save");
    assert.equal(args.rule.letterProvider, "claude");
    for (const key of ["letter", "message", "apiKey", "model", "profile"]) assert.ok(!(key in args.rule));
    await refresh(channel);
    await open(channel).next();
    assert.equal(flow.find(changed), undefined);
  });
}
