import assert from "node:assert/strict";
import test from "node:test";
import {setupAutoApply} from "./auto-apply-view.mjs";

const reviewedContacts = {name: "Demo", email: "contact@example.org"};

test("one form saves all active hh.ru searches only on explicit click and keeps drafts on pause", async t => {
  const {open, actions, content, rules, pause, refresh} = await setupAutoApply(t);
  const flow = open("external");
  assert.equal([...content.walk(true)].filter(item => item.tag === "form").length, 1);
  assert.equal(flow.button("Next"), undefined);
  assert.equal(flow.button("Review settings"), undefined);
  assert.equal(flow.find(item => item.className === "auto-apply-advanced").open, false);
  assert.ok(flow.find(item => item.textContent === "Demo · contact@example.org"));
  const origins = flow.find(item => item.tag === "textarea");
  assert.ok(flow.find(n => n.textContent?.includes("any employer site linked from the posting can receive")));
  origins.value = "https://jobs.example.org\n https://work.example.org ";
  origins.oninput();
  assert.ok(flow.find(n => n.textContent?.includes("only approved sites")));
  flow.find(item => item.max === "10080").value = "15";
  flow.find(item => item.max === "200").value = "6";
  await flow.submit();
  assert.deepEqual(actions, []);
  const original = rules.external;
  await flow.button("Enable automatic submissions").onclick();
  assert.deepEqual(actions, [["external_apply_save", {reviewedContacts, rule: {...original, enabled: true,
    dailyLimit: 6, intervalMinutes: 15, origins: ["https://jobs.example.org", "https://work.example.org"]}}]]);
  flow.find(item => item.max === "200").value = "9";
  open("telegram");
  await refresh("external");
  open("external");
  assert.equal(flow.find(item => item.max === "200").value, "9");
  await flow.button("Save changes").onclick();
  assert.equal(actions.at(-1)[1].rule.dailyLimit, 9);
  await pause("external").onclick();
  assert.deepEqual(actions.at(-1), ["external_apply_pause", undefined]);
  assert.equal(flow.find(item => item.max === "200").value, "9");
});

test("old scope remains unchanged until saving all current hh.ru searches", async t => {
  const {open, actions, rules} = await setupAutoApply(t, {enabled: true, sources: [
    {provider: "hh", id: 4, mode: "active"}, {provider: "hh", id: 6, mode: "active"},
    {provider: "hh", id: 3, mode: "paused"}, {provider: "telegram", id: 7, mode: "active"},
  ]});
  const flow = open("external");
  assert.ok(flow.find(n => n.textContent?.includes("After saving · 2")));
  assert.deepEqual(rules.external.searchIds, [4]);
  assert.deepEqual(actions, []);
  await flow.button("Save changes").onclick();
  assert.deepEqual(actions[0][1].rule.searchIds, [4, 6]);
  assert.ok(flow.find(n => n.textContent?.startsWith("All active searches · 2")));
});

test("a new rule displays the latest résumé, and missing documents block enabling", async t => {
  const {open} = await setupAutoApply(t, {resumeId: 0});
  assert.ok(open("external").find(n => n.tag === "small" && n.textContent.includes("#3 · Demo CV")));
  const empty = await setupAutoApply(t, {resumeId: 0, resumes: () => ({items: []})});
  const telegram = empty.open("telegram");
  assert.equal(telegram.find(n => n.className === "auto-apply-advanced").open, false);
  assert.ok(telegram.find(n => n.tag === "small" && n.textContent === "Add a résumé"));
  assert.ok(telegram.button("Enable automatic submissions").disabled);
});

test("a missing saved résumé reveals the required control inside delivery settings", async t => {
  const {open} = await setupAutoApply(t, {resumeId: 99});
  const flow = open("external");
  const advanced = flow.find(item => item.className === "auto-apply-advanced");
  const field = advanced.find(item => item.attributes.role === "combobox");
  assert.equal(advanced.open, false);
  assert.equal(field.reportValidity(), false);
  field.oninvalid();
  assert.equal(advanced.open, true);
});

test("failed website writes retain text and leave disabled rules off", async t => {
  const {open} = await setupAutoApply(t, {handle() { throw Error("Неверный сайт / Invalid site"); }});
  const flow = open("external");
  const input = flow.find(item => item.placeholder === "https://careers.example.com");
  input.value = "example.org/path";
  await flow.button("Enable automatic submissions").onclick();
  assert.ok(flow.find(item => item.attributes.role === "alert" && item.textContent === "Invalid site"));
  assert.ok(flow.button("Enable automatic submissions"));
  assert.equal(flow.find(item => item.placeholder === input.placeholder).value, "example.org/path");
});

test("hundreds of searches need no picker and a distant saved résumé stays selected", async t => {
  const {open, actions, rules, content} = await setupAutoApply(t, {
    sources: Array.from({length: 501}, (_, i) => ({provider: "hh", id: 504 - i, name: "Search " + i, mode: "active"})),
    resumes(args) {
      assert.deepEqual(args, {before: null, query: "", selectedId: 3});
      return {items: Array.from({length: 40}, (_, i) => ({id: 503 - i, title: "CV " + i})),
        more: true, selected: {id: 3, title: "CV 500"}};
    },
  });
  const flow = open("external");
  assert.equal([...content.walk()].filter(n => n.className === "directory-row").length, 3);
  assert.equal(content.find(n => n.textContent?.startsWith("Search ")), undefined);
  const select = [...flow.walk()].find(item => item.tag === "select" && item.value === "3");
  assert.equal(select.hidden, true);
  assert.equal(select.children.length, 1);
  const input = [...flow.walk()].find(item => item.attributes.role === "combobox" && item.value === "#3 · CV 500");
  assert.equal(input.required, true);
  const expected = {...rules.external, enabled: true, searchIds: Array.from({length: 501}, (_, i) => 504 - i)};
  await flow.button("Enable automatic submissions").onclick();
  assert.deepEqual(actions, [["external_apply_save", {reviewedContacts, rule: expected}]]);
});

test("a failed source or résumé lookup does not hide the pause action", async t => {
  for (const options of [{sources: Error("No sources")}, {resumes() { throw Error("No résumés"); }}]) {
    const {actions, pause, content} = await setupAutoApply(t, {...options, enabled: true});
    await pause("external").onclick();
    assert.deepEqual(actions, [["external_apply_pause", undefined]]);
    assert.equal(pause("external"), undefined);
    assert.ok(content.find(n => n.attributes.role === "alert" && n.textContent?.startsWith("No ")));
  }
});

test("missing profile contacts block website confirmation without blocking Telegram", async t => {
  const {open, actions} = await setupAutoApply(t, {contacts: null});
  const flow = open("external");
  assert.ok(flow.button("Open profile"));
  assert.ok(flow.button("Enable automatic submissions").disabled);
  const telegram = open("telegram");
  assert.equal(telegram.button("Enable automatic submissions").disabled, false);
  assert.deepEqual(actions, []);
});

test("filters and provider save without sending a prompt or copying credentials into the rule", async t => {
  const {open, actions} = await setupAutoApply(t, {
    aiPreferences: {provider: "ollama", models: {ollama: "fixture"}}, letterProvider: null,
  });
  const flow = open("external");
  flow.find(item => item.max === "100").value = "70";
  const skills = flow.find(item => item.attributes.role === "combobox");
  skills.value = "ru";
  await skills.oninput();
  flow.find(item => item.attributes.role === "option" && item.textContent === "Rust").onclick();
  assert.equal(skills.value, "");
  skills.value = "SQL, rust";
  await skills.oninput();
  flow.find(item => item.placeholder === "Internship, on-site").value = "Internship, junior";
  assert.equal(flow.button("Generate with AI"), undefined);
  assert.ok(flow.find(item => item.textContent?.includes("Requests run locally")));
  assert.equal(flow.find(n => n.className === "auto-apply-advanced").find(item => item.type === "checkbox").checked, false);
  assert.ok(flow.find(item => item.tag === "small" && item.textContent.includes("Ollama")));
  assert.deepEqual(actions, []);
  await flow.button("Enable automatic submissions").onclick();
  const {rule} = actions[0][1];
  assert.deepEqual(rule.filters, {minMatch: 70, keySkills: ["Rust", "SQL"], exclude: ["Internship", "junior"], includeCases: false});
  assert.equal(rule.letterProvider, "ollama");
  for (const key of ["email", "name", "letter", "model", "apiKey"]) assert.ok(!(key in rule));
});
