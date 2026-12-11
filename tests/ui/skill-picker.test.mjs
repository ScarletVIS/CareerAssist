import {test} from "node:test";
import assert from "node:assert/strict";
import {createSkillPicker, SkillSelection} from "../../desktop/components/skill-picker.mjs";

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

test("поиск по справочнику исключает выбранные навыки до их удаления", () => {
  const draft = new SkillSelection(["PostgreSQL"]);
  const catalog = ["PostgreSQL", "MySQL", "Rust"];
  assert.deepEqual(draft.suggestions(catalog, " SQL "), ["MySQL"]);
  draft.remove("PostgreSQL");
  assert.deepEqual(draft.suggestions(catalog, "sql"), ["PostgreSQL", "MySQL"]);
});

test("вставка списка навыков заменяет выделенный текст и объединяет повторы", () => {
  const input = {value: ""};
  const container = () => ({replaceChildren() {}, append() {}});
  const picker = createSkillPicker({
    input, addButton: {}, chips: container(), suggestions: container(),
    createButton: () => ({setAttribute() {}}), onChange() {}, removeLabel: name => name
  });
  picker.reset(["Rust"], ["Rust"]);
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
