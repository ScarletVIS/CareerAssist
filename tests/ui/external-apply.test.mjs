import assert from "node:assert/strict";
import test from "node:test";
import {setupAutoApply} from "./auto-apply-view.mjs";

test("website submissions require review and confirmation, and pausing keeps edits", async t => {
  const {open, actions, rules, pause, refresh} = await setupAutoApply(t);
  const flow = open("external");
  for (const text of ["Other site", "Paused search", "Hiring"]) {
    assert.equal(flow.find(item => item.textContent === text), undefined);
  }
  const original = rules.external;
  await flow.next();
  const origins = flow.find(item => item.placeholder === "https://careers.example.com");
  origins.value = "\n  https://jobs.example.org  \nhttps://work.example.org";
  flow.find(item => item.type === "email").value = " contact@example.org ";
  flow.find(item => item.tag === "textarea" && item !== origins).value = " See my CV ";
  const limit = flow.find(item => item.type === "number");
  limit.value = "6";
  await flow.next();
  assert.deepEqual(actions, []);
  assert.ok(flow.find(item => item.textContent === "https://jobs.example.org\nhttps://work.example.org"));
  assert.ok(flow.find(item => item.textContent === "Demo · contact@example.org"));
  assert.ok(flow.find(item => item.textContent === "See my CV"));
  flow.button("Back").onclick();
  assert.equal(flow.find(item => item.type === "number").value, "6");
  await flow.next();
  assert.deepEqual(actions, []);
  await flow.button("Enable automatic submissions").onclick();
  assert.deepEqual(actions, [["external_apply_save", {rule: {...original, enabled: true, email: "contact@example.org", letter: "See my CV",
    origins: ["https://jobs.example.org", "https://work.example.org"], dailyLimit: 6}}]]);
  assert.equal(pause("telegram"), undefined);
  await open("external").next();
  flow.find(item => item.type === "number").value = "9";
  await flow.next();
  assert.equal(actions.length, 1);
  assert.ok(flow.find(item => item.tag === "dd" && item.textContent === "9"));
  await flow.button("Save changes").onclick();
  assert.deepEqual(actions.at(-1), ["external_apply_save", {rule: {...actions[0][1].rule, dailyLimit: 9}}]);
  await pause("external").onclick();
  assert.deepEqual(actions.at(-1), ["external_apply_pause", undefined]);
  await refresh("external");
  await open("external").next();
  assert.equal(flow.find(item => item.type === "number").value, "9");
});

test("failed website writes retain text and leave disabled rules off", async t => {
  const {open} = await setupAutoApply(t, {handle() { throw Error("Неверный сайт / Invalid site"); }});
  const flow = open("external");
  await flow.next();
  const input = flow.find(item => item.placeholder === "https://careers.example.com");
  input.value = "example.org/path";
  await flow.next();
  await flow.button("Enable automatic submissions").onclick();
  assert.ok(flow.find(item => item.attributes.role === "alert" && item.textContent === "Invalid site"));
  assert.ok(flow.button("Enable automatic submissions"));
  flow.button("Back").onclick();
  assert.equal(flow.find(item => item.placeholder === input.placeholder).value, "example.org/path");
});

test("large search and résumé selectors keep distant saved choices without creating full option lists", async t => {
  const {open, actions, rules} = await setupAutoApply(t, {
    sources: Array.from({length: 501}, (_, i) => ({provider: "hh", id: 504 - i, name: "Search " + i, mode: "active"})),
    resumes(args) {
      assert.deepEqual(args, {before: null, query: "", selectedId: 3});
      return {items: Array.from({length: 40}, (_, i) => ({id: 503 - i, title: "CV " + i})),
        more: true, selected: {id: 3, title: "CV 500"}};
    },
  });
  const flow = open("external");
  for (const [id, title] of [["4", "Search 500"], ["3", "#3 · CV 500"]]) {
    const select = [...flow.walk()].find(item => item.tag === "select" && item.value === id);
    assert.equal(select.hidden, true);
    assert.equal(select.children.length, 1);
    const input = [...flow.walk()].find(item => item.attributes.role === "combobox" && item.value === title);
    assert.equal(input.required, true);
  }
  const expected = {...rules.external, enabled: true};
  await flow.next();
  await flow.next();
  assert.ok(flow.find(item => item.textContent === "Any employer site linked for applications in the posting"));
  await flow.button("Enable automatic submissions").onclick();
  assert.deepEqual(actions, [["external_apply_save", {rule: expected}]]);
});

test("a failed source or résumé lookup does not hide the pause action", async t => {
  for (const options of [{sources: Error("No sources")}, {resumes() { throw Error("No résumés"); }}]) {
    const {actions, pause} = await setupAutoApply(t, {...options, enabled: true});
    await pause("external").onclick();
    assert.deepEqual(actions, [["external_apply_pause", undefined]]);
    assert.equal(pause("external"), undefined);
  }
});
