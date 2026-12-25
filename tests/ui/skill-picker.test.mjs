import {test} from "node:test";
import assert from "node:assert/strict";
import {createSkillPicker, skillPages, SkillSelection} from "../../desktop/components/skill-picker.mjs";

test("сохраняет первое написание навыка и игнорирует пустой ввод", () => {
  const draft = new SkillSelection();
  draft.add(" Базы   данных ");
  draft.add("БАЗЫ ДАННЫХ");
  draft.add(" ");
  assert.deepEqual(draft.names, ["Базы данных"]);
});

test("отмена черновика сохраняет исходные навыки карточки", () => {
  const original = ["Rust"];
  const draft = new SkillSelection(original);
  draft.remove("Rust");
  draft.add("SQL");
  assert.deepEqual(original, ["Rust"]);
  assert.deepEqual(draft.names, ["SQL"]);
});

test("one pending skill page is shared and a retry uses the same cursor", async () => {
  const requests = [];
  const page = skillPages(async (command, args) => {
    assert.equal(command, "skill_options");
    requests.push(args);
    if (requests.length === 2) throw Error("offline");
    return args.before ? {items:["Y"], before:null} : {items:["X"], before:"x"};
  }, " SQL ", ["PostgreSQL"]);
  await Promise.all([page.load(), page.load()]);
  assert.equal(requests.length, 1);
  assert.deepEqual(requests[0], {query:" SQL ", before:null, excluded:["PostgreSQL"], profileOnly:false});
  await assert.rejects(page.load(), /offline/);
  await page.load();
  assert.deepEqual(requests.map(row => row.before), [null, "x", "x"]);
  assert.deepEqual(page.items, ["X", "Y"]);
  assert.equal(page.more, false);
});

test("late skill suggestions cannot overwrite the results of a newer search", async () => {
  const input = {value:""};
  const suggestions = {replaceChildren(...nodes) { this.children = nodes; }};
  const picker = createSkillPicker({
    input, addButton:{}, chips:{replaceChildren() {}}, suggestions,
    createButton: name => ({name}), onChange() {}, removeLabel:name => name,
  });
  let finish;
  const initial = picker.reset([], async (_, {query}) => query
    ? {items:["Rust"], before:null} : new Promise(resolve => { finish = resolve; }));
  input.value = "ru";
  await input.oninput();
  finish({items:["Java"], before:"java"});
  await initial;
  assert.deepEqual(suggestions.children.map(row => row.name), ["Rust"]);
});

test("вставка списка навыков заменяет выделенный текст и объединяет повторы", () => {
  const input = {value: ""};
  const container = () => ({replaceChildren() {}, append() {}});
  const picker = createSkillPicker({
    input, addButton: {}, chips: container(), suggestions: container(),
    createButton: () => ({setAttribute() {}}), onChange() {}, removeLabel: name => name
  });
  picker.reset(["Rust"], async () => ({items:[], before:null}));
  input.value = "PostgreSQL";
  input.selectionStart = 7;
  input.selectionEnd = 10;
  let prevented = false;
  input.onpaste({
    clipboardData: {getData: () => "SQL\r\nrUsT\n\n SQL   tuning  "},
    preventDefault() { prevented = true; }
  });
  assert.equal(prevented, true);
  assert.deepEqual(picker.commit(), ["Rust", "PostgreSQL", "SQL tuning"]);
});

test("подсказки навыков подгружаются при прокрутке и ищут по всему справочнику", async () => {
  const input = {value:""};
  const suggestions = {
    children:[], clientHeight:96, scrollHeight:320,
    replaceChildren(...nodes) { this.children = nodes; },
  };
  const picker = createSkillPicker({
    input, addButton:{}, chips:{replaceChildren() {}, append() {}}, suggestions,
    createButton: (name, onclick) => ({name, onclick, style:{}, setAttribute() {},
      focus() { suggestions.focused = this; }}), onChange() {}, removeLabel:name => name,
  });
  const requests = [];
  await picker.reset(["Skill 1"], async (command, args) => {
    assert.equal(command, "skill_options");
    requests.push(args);
    if (args.query) return {items:["Skill 1000"], before:null};
    const start = Number(args.before ?? 2);
    const items = Array.from({length:20}, (_, i) => "Skill " + (start + i));
    return {items, before:String(start + items.length)};
  });
  assert.equal(requests.length, 1);
  assert.deepEqual(requests[0].excluded, ["Skill 1"]);
  assert.equal(suggestions.children.length, 20);
  assert.equal(suggestions.children[0].name, "Skill 2");
  suggestions.scrollTop = 224;
  await suggestions.onscroll();
  assert.equal(suggestions.children.length, 20);
  assert.equal(suggestions.children[0].name, "Skill 12");
  await suggestions.children.at(-1).onkeydown({key: "ArrowRight", preventDefault() {}});
  assert.equal(suggestions.focused.name, "Skill 32");
  assert.equal(suggestions.children.length, 20);
  suggestions.scrollTop = 0;
  await suggestions.onscroll();
  assert.equal(suggestions.children[0].name, "Skill 2");
  assert.equal(suggestions.children.length, 20);
  input.value = "SKILL 1000";
  await input.oninput();
  assert.deepEqual(requests.map(r => r.before), [null, "22", null]);
  assert.equal(suggestions.children.length, 1);
  suggestions.children[0].onclick();
  assert.deepEqual(picker.names, ["Skill 1", "Skill 1000"]);
});
