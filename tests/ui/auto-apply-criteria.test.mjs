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
    return input.oninput();
  };
  const key = async (key, isComposing = false) => {
    let prevented = false;
    await input.onkeydown({key, isComposing, preventDefault() { prevented = true; }, stopPropagation() {}});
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
  await type("jaVa");
  assert.equal(options().length, 20);
  assert.equal(options()[0].textContent, "Java");
  assert.equal(input.attributes["aria-activedescendant"], options()[0].id);
  await key("Enter", true);
  assert.equal(input.value, "jaVa");
  await key("Enter");
  assert.equal(input.value, "");
  assert.equal(document.activeElement, input);
  assert.equal(input.attributes["aria-expanded"], "false");
  assert.deepEqual(options(), []);
  await type("script");
  assert.deepEqual(options().map(n => n.textContent), ["JavaScript", "TypeScript"]);
  await key("ArrowDown");
  assert.equal(input.attributes["aria-activedescendant"], options()[1].id);
  await key("Enter");
  await type("Custom Skill");
  await key("Enter");
  await type("java");
  assert.deepEqual(options(), []);
  await key("Enter");
  await key("Enter");
  assert.deepEqual(tags().map(n => n.textContent), ["Java ×", "TypeScript ×", "Custom Skill ×"]);
  const remove = tags()[1];
  assert.equal(remove.attributes["aria-label"], "Remove skill TypeScript");
  remove.onclick();
  assert.equal(document.activeElement, input);
  assert.deepEqual(actions, []);
  await form.button("Enable automatic submissions").onclick();
  assert.deepEqual(actions[0][1].rule.filters.keySkills, ["Java", "Custom Skill"]);
});

test("profile skill options scroll both ways and keyboard selection can reach the last page", async t => {
  const skills = Array.from({length: 101}, (_, i) => "Skill " + i);
  const {open} = await setupAutoApply(t, {profile: {skills}});
  const form = open("external");
  const {input, options, tags, type, key} = edit(form);
  await type("Skill");
  const popup = form.find(n => n.id === input.attributes["aria-controls"]);
  popup.clientHeight = 180;
  const current = () => {
    assert.equal(options().length, 20);
    const selected = options().filter(option => option.attributes["aria-selected"] === "true");
    assert.equal(selected.length, 1);
    assert.equal(selected[0].id, input.attributes["aria-activedescendant"]);
    return selected[0].textContent;
  };
  assert.equal(current(), "Skill 0");
  assert.equal(options()[0].attributes["aria-setsize"], "-1");
  for (let count = 20; count <= 80; count += 20) {
    popup.scrollHeight = count * 36;
    popup.scrollTop = popup.scrollHeight - popup.clientHeight;
    await popup.onscroll();
    assert.equal(current(), "Skill " + (count - 5));
  }
  popup.scrollHeight = 100 * 36;
  popup.scrollTop = 68 * 36;
  await popup.onscroll();
  assert.equal(current(), "Skill 68");
  popup.scrollTop = 0;
  popup.onscroll();
  assert.equal(current(), "Skill 0");
  for (let i = 0; i < 21; i++) await key("ArrowDown");
  assert.equal(current(), "Skill 21");
  await key("PageDown");
  assert.equal(current(), "Skill 26");
  await key("End");
  assert.equal(current(), "Skill 99");
  await key("ArrowDown");
  assert.equal(current(), "Skill 100");
  await key("Enter");
  assert.equal(tags()[0].textContent, "Skill 100 ×");
  await type("Skill");
  assert.equal(current(), "Skill 0");
  await key("ArrowUp");
  assert.equal(current(), "Skill 19");
  await type("Skill 95");
  assert.equal(options().length, 1);
  options()[0].onclick();
  assert.equal(tags()[1].textContent, "Skill 95 ×");
});

test("saved skills, free text, paste and limits work without a profile", async t => {
  await setupAutoApply(t);
  const form = document.createElement("form");
  const filters = applicationCriteria({tr: ru => ru}, form, {keySkills: ["Go", "SQL"]});
  const {input, tags, type, key} = edit(form);
  input.setCustomValidity = message => { input.error = message; };
  assert.equal(tags()[0].attributes["aria-label"], "Удалить навык Go");
  await type("go,  Rust ; базы  данных");
  await key("Enter");
  assert.deepEqual(filters.values().keySkills, ["Go", "SQL", "Rust", "базы данных"]);
  await type("A".repeat(101));
  await key("Enter");
  assert.equal(input.value.length, 101);
  assert.match(input.error, /100/);
  assert.equal(tags().length, 4);
  await type(Array.from({length: 47}, (_, i) => "Skill " + i).join(", "));
  await key("Enter");
  assert.match(input.error, /50/);
  assert.equal(tags().length, 4);
  tags()[1].onclick();
  assert.equal(input.error, "");
  await key("Enter");
  assert.equal(tags().length, 50);
  assert.equal(input.value, "");
});

test("Escape dismisses matching suggestions so Enter can commit a shorter custom skill", async t => {
  const {open} = await setupAutoApply(t, {profile: {skills: ["C++", "C#"]}});
  const {input, options, tags, type, key} = edit(open("external"));
  await type("C");
  assert.equal(options().length, 2);
  await key("Escape");
  assert.deepEqual(options(), []);
  assert.equal(input.value, "C");
  await key("Enter");
  assert.equal(tags()[0].textContent, "C ×");
});
