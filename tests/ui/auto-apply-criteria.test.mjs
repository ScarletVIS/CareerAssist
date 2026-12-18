import assert from "node:assert/strict";
import test from "node:test";
import {applicationCriteria} from "../../desktop/components/auto-apply-criteria.mjs";
import {setupAutoApply} from "./auto-apply-view.mjs";

function edit(form) {
  const input = form.find(n => n.attributes.role === "combobox");
  const options = () => [...form.walk(true)].filter(n => n.attributes.role === "option");
  const tags = () => [...form.walk(true)].filter(n => n.className === "tag");
  const type = text => {
    input.value = text;
    input.oninput();
  };
  const key = (key, isComposing = false) => {
    let prevented = false;
    input.onkeydown({key, isComposing, preventDefault() { prevented = true; }, stopPropagation() {}});
    assert.equal(prevented, !isComposing);
  };
  return {input, options, tags, type, key};
}

test("skill suggestions stay hidden until typing, and Enter adds several tags without advancing", async t => {
  const skills = ["JavaScript", "TypeScript", "Java", "javascript", "Java, SQL",
    ...Array.from({length: 100}, (_, i) => "Java " + i)];
  const {open, actions} = await setupAutoApply(t, {profile: {skills}});
  const form = open("external");
  const {input, options, tags, type, key} = edit(form);
  assert.deepEqual(options(), []);
  assert.deepEqual(tags(), []);
  type("jaVa");
  assert.equal(options().length, 6);
  assert.equal(options()[0].textContent, "Java");
  assert.equal(input.attributes["aria-activedescendant"], options()[0].id);
  key("Enter", true);
  assert.equal(input.value, "jaVa");
  key("Enter");
  assert.equal(input.value, "");
  assert.equal(document.activeElement, input);
  assert.equal(input.attributes["aria-expanded"], "false");
  assert.deepEqual(options(), []);
  type("script");
  assert.deepEqual(options().map(n => n.textContent), ["JavaScript", "TypeScript"]);
  key("ArrowDown");
  assert.equal(input.attributes["aria-activedescendant"], options()[1].id);
  key("Enter");
  type("Custom Skill");
  key("Enter");
  type("java");
  assert.deepEqual(options(), []);
  key("Enter");
  key("Enter");
  assert.deepEqual(tags().map(n => n.textContent), ["Java ×", "TypeScript ×", "Custom Skill ×"]);
  const remove = tags()[1];
  assert.equal(remove.attributes["aria-label"], "Remove skill TypeScript");
  remove.onclick();
  assert.equal(document.activeElement, input);
  assert.deepEqual(actions, []);
  await form.next();
  await form.next();
  assert.ok(form.find(n => n.tag === "dd" && n.textContent === "Java, Custom Skill"));
  await form.button("Enable automatic submissions").onclick();
  assert.deepEqual(actions[0][1].rule.filters.keySkills, ["Java", "Custom Skill"]);
});

test("saved skills, free text, paste and limits work without a profile", async t => {
  await setupAutoApply(t);
  const form = document.createElement("form");
  const filters = applicationCriteria({tr: ru => ru}, form, {keySkills: ["Go", "SQL"]});
  const {input, tags, type, key} = edit(form);
  input.setCustomValidity = message => { input.error = message; };
  assert.equal(tags()[0].attributes["aria-label"], "Удалить навык Go");
  type("go,  Rust ; базы  данных");
  key("Enter");
  assert.deepEqual(filters.values().keySkills, ["Go", "SQL", "Rust", "базы данных"]);
  type("A".repeat(101));
  key("Enter");
  assert.equal(input.value.length, 101);
  assert.match(input.error, /100/);
  assert.equal(tags().length, 4);
  type(Array.from({length: 47}, (_, i) => "Skill " + i).join(", "));
  key("Enter");
  assert.match(input.error, /50/);
  assert.equal(tags().length, 4);
  tags()[1].onclick();
  assert.equal(input.error, "");
  key("Enter");
  assert.equal(tags().length, 50);
  assert.equal(input.value, "");
});

test("Escape dismisses matching suggestions so Enter can commit a shorter custom skill", async t => {
  const {open} = await setupAutoApply(t, {profile: {skills: ["C++", "C#"]}});
  const {input, options, tags, type, key} = edit(open("external"));
  type("C");
  assert.equal(options().length, 2);
  key("Escape");
  assert.deepEqual(options(), []);
  assert.equal(input.value, "C");
  key("Enter");
  assert.equal(tags()[0].textContent, "C ×");
});
