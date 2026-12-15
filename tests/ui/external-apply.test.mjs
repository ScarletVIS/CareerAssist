import assert from "node:assert/strict";
import test from "node:test";
import {renderExternalApply} from "../../desktop/components/external-apply.mjs";

function setup(t, mutate = async () => {}) {
  class Element {
    children = [];
    attributes = {};
    constructor(tag) { this.tag = tag; }
    append(...children) {
      for (const child of children) child.parent = this;
      this.children.push(...children);
    }
    before(child) { this.parent.children.splice(this.parent.children.indexOf(this), 0, child); }
    replaceChildren(...children) { this.children = children; }
    setAttribute(key, value) { this.attributes[key] = value; }
    getAttribute(key) { return this.attributes[key]; }
    removeAttribute(key) { delete this.attributes[key]; }
  }
  const previous = globalThis.document;
  globalThis.document = {createElement: tag => new Element(tag)};
  t.after(() => { globalThis.document = previous; });
  const content = new Element("main");
  const rule = {enabled: false, searchId: 4, resumeId: 3, origins: [], dailyLimit: 5, name: "Demo", email: "demo@example.org", letter: ""};
  const snapshot = {rule, history: []};
  const commands = [];
  const ctx = {lang: "en", content, toolbar: new Element("div"), isCurrent: () => true,
    async invoke(command, args) {
      commands.push([command, args]);
      if (command === "external_apply_state") return structuredClone(snapshot);
      if (command === "scheduled_sources") return [
        {provider: "hh", id: 4, mode: "active", name: "Engineering"},
        {provider: "hh", id: 5, mode: "paused", name: "Paused"},
        {provider: "lever", id: 4, mode: "active", name: "Other site"},
      ];
      if (command === "resume_options") return {items:[{id:3,title:"Demo CV"}], more:false, selected:null};
      return mutate(command, args);
    },
  };
  const tree = item => [item, ...item.children.flatMap(tree)];
  const find = check => tree(content).find(check);
  return {ctx, snapshot, commands, find};
}

test("enabling uses the selected search and résumé, saves allowed sites and daily limit, and pausing keeps edits", async t => {
  const ui = setup(t);
  const reload = await renderExternalApply(ui.ctx);
  const {find} = ui;
  assert.equal(find(item => item.textContent === "Other site"), undefined);
  assert.equal(find(item => item.textContent === "Paused"), undefined);
  const origins = find(item => item.placeholder === "https://careers.example.com");
  origins.value = "\n  https://jobs.example.org  \nhttps://work.example.org";
  const limit = find(item => item.type === "number");
  limit.value = "6";
  const form = find(item => item.tag === "form");
  await form.onsubmit({preventDefault() {}});
  assert.deepEqual(ui.commands.at(-1), ["external_apply_save", {rule: {...ui.snapshot.rule, enabled: true,
    origins: ["https://jobs.example.org", "https://work.example.org"], dailyLimit: 6}}]);
  await find(item => item.textContent === "Pause submissions").onclick();
  assert.equal(ui.commands.at(-1)[0], "external_apply_pause");
  await reload();
  assert.equal(limit.value, "6");
});

test("failed settings writes retain text and leave disabled rules off", async t => {
  const ui = setup(t, async () => { throw Error("Неверный сайт / Invalid site"); });
  await renderExternalApply(ui.ctx);
  const input = ui.find(item => item.placeholder === "https://careers.example.com");
  input.value = "example.org/path";
  await ui.find(item => item.tag === "form").onsubmit({preventDefault() {}});
  assert.equal(ui.find(item => item.attributes.role === "alert").textContent, "Invalid site");
  assert.equal(ui.find(item => item.type === "submit").textContent, "Enable automatic submissions");
  assert.equal(input.value, "example.org/path");
});

test("large search and résumé selectors keep distant saved choices without creating full option lists", async t => {
  const ui = setup(t);
  const invoke = ui.ctx.invoke;
  ui.ctx.invoke = (command, args) => {
    if (command === "resume_options") {
      assert.deepEqual(args, {before:null,query:"",selectedId:3});
      return {items:Array.from({length:40}, (_, i) => ({id:503-i,title:"CV " + i})),
        more:true,selected:{id:3,title:"CV 500"}};
    }
    if (command === "scheduled_sources") return Array.from({length: 501}, (_, i) =>
      ({provider: "hh", id: 504 - i, name: "Search " + i, mode: "active"}));
    return invoke(command, args);
  };
  await renderExternalApply(ui.ctx);
  for (const [id, title] of [["4", "Search 500"], ["3", "#3 · CV 500"]]) {
    const select = ui.find(item => item.tag === "select" && item.value === id);
    assert.equal(select.hidden, true);
    assert.equal(select.children.length, 1);
    const input = ui.find(item => item.attributes.role === "combobox" && item.value === title);
    assert.equal(input.required, true);
  }
  await ui.find(item => item.tag === "form").onsubmit({preventDefault() {}});
  assert.deepEqual(ui.commands.at(-1), ["external_apply_save", {rule: {...ui.snapshot.rule, enabled: true}}]);
});

test("only hh-only vacancies can open the official response page", async t => {
  const ui = setup(t);
  const reload = await renderExternalApply(ui.ctx);
  const entry = {title: "Developer", company: "Studio", attemptedAt: 1740000000,
    hhUrl: "https://hh.ru/vacancy/42", status: "hhOnly", message: "No external form"};
  ui.snapshot.history = [entry];
  await reload();
  const response = ui.find(item => item.textContent === "Open application on hh.ru");
  assert.equal(response.href, "https://hh.ru/applicant/vacancy_response?vacancyId=42");
  let prevented = false;
  await response.onclick({preventDefault() { prevented = true; }});
  assert.equal(prevented, true);
  assert.deepEqual(ui.commands.at(-1), ["external_apply_open_hh", {vacancyId: "42", response: true}]);
  for (const item of [{...entry, hhUrl: "https://hh.ru.fake.example/vacancy/42"},
    {...entry, status: "uncertain"}, {...entry, status: "skipped"}]) {
    ui.snapshot.history = [item];
    await reload();
    assert.equal(ui.find(node => node.textContent === "Open application on hh.ru"), undefined);
  }
});
