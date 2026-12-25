import {test} from "node:test";
import assert from "node:assert/strict";
import {collectSkills, experiencePeriod, renderExperience} from "../../desktop/components/experience.mjs";
import {editCaseDetails, loadExperienceParents} from "../../desktop/components/case-details.mjs";

test("период включает первый и последний календарные месяцы", () => {
  const now = new Date(2026, 11, 1);
  assert.equal(experiencePeriod({startMonth: "2024-09", ongoing: true}, "ru", now),
    "09.2024 — сейчас (2 года 4 месяца)");
  assert.equal(experiencePeriod({startMonth: "2024-02", endMonth: "2024-02"}, "en", now),
    "2024-02 — 2024-02 (1 month)");
  assert.equal(experiencePeriod({startMonth: "2024-02"}, "ru", now), "с 02.2024");
});

test("навык собирает источники из профиля, нескольких проектов и кейсов", () => {
  const skills = collectSkills({skills: ["SQL"]}, [
    {title: "Инженер", company: "Пример", skills: ["sql"]},
    {title: "Портал", skills: ["Rust", "SQL"]},
  ], [{title: "Поиск", skills: ["SQL"]}], {profile: "Профиль"}, "ru");
  assert.deepEqual(skills.map(item => item.name), ["Rust", "SQL"]);
  assert.deepEqual([...skills[1].sources], ["Профиль", "Инженер — Пример", "Портал", "Поиск"]);
});

class Element {
  children = [];
  attributes = {};
  offsetTop = 0;
  classList = {toggle() {}};
  constructor(tag) { this.tag = tag; }
  append(...children) { this.children.push(...children); }
  replaceChildren(...children) { this.children = children; }
  add(option) { this.append(option); }
  getAttribute(name) { return this.attributes[name]; }
  removeAttribute(name) { delete this.attributes[name]; }
  setAttribute(name, value) { this.attributes[name] = value; }
  focus() { document.activeElement = this; }
  descendants() { return this.children.flatMap(child => [child, ...child.descendants()]); }
}

function experienceDom(t) {
  const priorDocument = globalThis.document;
  const priorOption = globalThis.Option;
  globalThis.document = {createElement: tag => new Element(tag)};
  globalThis.Option = class extends Element {
    constructor(label, value) { super("option"); this.textContent = label; this.value = value; }
  };
  t.after(() => {
    if (priorDocument === undefined) delete globalThis.document;
    else globalThis.document = priorDocument;
    if (priorOption === undefined) delete globalThis.Option;
    else globalThis.Option = priorOption;
  });
}

test("кейсы открываются первыми и показывают сохранённый результат, задачу, связи и навыки", async t => {
  experienceDom(t);
  const cases = [
    {id: 30, title: "Ускорить загрузку", skills: ["SQL"], action: "Разделила поток", result: "28 минут"},
    {id: 20, title: "Выпустить портал", skills: ["Rust"], action: "Собрала сервис", result: ""},
  ];
  const snapshot = {entries: [
    {id: 1, kind: "workplace", title: "Инженер", company: "Контур"},
    {id: 2, kind: "project", title: "Платформа отчётов", workplaceId: 1},
  ], caseDetails: {30: {projectId: 2, problem: "Ночной импорт", mistake: "Пропустила проверку", lesson: "Добавила тест"}}};
  const state = {query: "", skill: "", id: null};
  const sent = [], edited = [], opened = [];
  const render = async () => {
    const content = new Element("div");
    await renderExperience({content, toolbar: new Element("div"), lang: "ru", caseView: state, library: {cases},
      invoke: async (command, args) => {
        sent.push([command, args]);
        if (command === "list_experience") return snapshot;
        assert.equal(command, "dropdown_options");
        return {items: [{value: "rust", label: "Rust"}, {value: "sql", label: "SQL"}], more: false};
      }, isCurrent: () => true,
      showError: assert.fail, openTab: tab => opened.push(tab), editCase: (...args) => edited.push(args)});
    return content;
  };
  let content = await render();
  const byClass = cls => content.descendants().find(node => node.className?.split(" ").includes(cls));
  const byText = (tag, value) => content.descendants().find(node => node.tag === tag && node.textContent === value);
  const choices = () => content.descendants().filter(node => node.className === "experience-case-choice");
  assert.deepEqual(sent, [
    ["list_experience", {kind: "cases"}],
    ["dropdown_options", {kind: "caseskill", lang: "ru", query: "", before: null, selected: null}],
  ]);
  assert.deepEqual(byClass("experience-tabs").children.map(node => [node.textContent, node.attributes["aria-current"]]),
    [["Кейсы", "page"], ["Места работы", undefined], ["Проекты", undefined], ["Достижения", undefined], ["Навыки", undefined]]);
  assert.equal(byClass("experience-case-outcome").children[1].textContent, "28 минут");
  assert.ok(byText("dd", "Ночной импорт"));
  assert.ok(byText("dd", "Пропустила проверку"));
  assert.ok(byText("dd", "Добавила тест"));
  assert.ok(byText("p", "Платформа отчётов · Инженер — Контур"));
  assert.ok(byText("span", "SQL"));
  choices()[1].onclick();
  assert.equal(state.id, 20);
  assert.equal(document.activeElement, choices()[1]);
  assert.equal(choices()[1].attributes["aria-pressed"], "true");
  assert.ok(byText("h3", "Выпустить портал"));
  assert.equal(byClass("experience-case-outcome"), undefined);
  byText("button", "Изменить").onclick();
  assert.deepEqual(edited, [[cases[1], snapshot]]);
  byText("button", "Места работы").onclick();
  assert.deepEqual(opened, ["workplaces"]);

  const search = byText("label", "Поиск кейсов").children[0];
  search.value = "28   КОНТУР sql";
  search.oninput();
  assert.equal(choices().length, 1);
  assert.ok(byText("h3", "Ускорить загрузку"));
  const filter = byClass("experience-case-filters").children[1].children[0];
  filter.value = "rust";
  filter.onchange();
  assert.ok(byText("li", "Кейсы не найдены. Измените запрос или сбросьте фильтры."));
  assert.equal(byClass("experience-case-inspector").hidden, true);
  assert.equal(byClass("experience-case-count").textContent, "Найдено 0 из 2");
  byText("button", "Сбросить фильтры").onclick();
  assert.equal(document.activeElement, search);
  assert.ok(byText("h3", "Выпустить портал"));
  filter.value = "rust";
  filter.onchange();
  content = await render();
  assert.equal(sent.at(-1)[1].selected, "rust");
  assert.equal(choices().length, 1);
  assert.ok(byText("h3", "Выпустить портал"));
  byText("button", "Добавить кейс").onclick();
  assert.deepEqual(edited.at(-1), [{}, snapshot]);

  Object.assign(state, {query: "контур 28", skill: "rust", reveal: 30});
  content = await render();
  assert.deepEqual(state, {id: 30, query: "контур 28", skill: ""});
  assert.ok(byText("h3", "Ускорить загрузку"));
  Object.assign(state, {query: "выпустить", skill: "sql", reveal: 30});
  content = await render();
  assert.deepEqual(state, {id: 30, query: "", skill: "sql"});
  byText("button", "Сбросить фильтры").onclick();
  byClass("experience-case-inspector").offsetTop = 200;
  choices()[1].onclick();
  assert.equal(document.activeElement, byText("h3", "Выпустить портал"));
});

test("case links use the pinned project and its workplace across catalog pages", async t => {
  experienceDom(t);
  const saved = {projectId: 42, importance: 4};
  const snapshot = {caseDetails: {7: saved}};
  const calls = [];
  const invoke = async (command, args) => {
    assert.equal(command, "dropdown_options");
    calls.push(args);
    if (args.kind === "workplace") return {items: [{value: "1", label: "Designer"}], more: true, before: "1"};
    assert.equal(args.kind, "project");
    if (args.before) return {items: [{value: "30", label: "Reports", workplaceId: 99, workplaceLabel: "Lead"}], more: false};
    return {items: [{value: "2", label: "Search"}], more: true, before: "2",
      selected: {value: "42", label: "Portal", workplaceId: 86, workplaceLabel: "Engineer"}};
  };
  const parents = await loadExperienceParents(invoke, "en", saved);
  assert.deepEqual(calls.map(({kind, selected}) => [kind, selected]), [["workplace", null], ["project", "42"]]);
  // Expose the actual combobox input to verify a linked workplace outside the first page.
  document.createElement = tag => {
    const node = new Element(tag);
    if (tag === "select") node.before = root => { node.picker = root.children[0]; };
    return node;
  };
  const context = new Element("div");
  const read = editCaseDetails(context, new Element("div"), snapshot, 7, "en", parents);
  const [workplace, project] = context.descendants().filter(node => node.tag === "select");
  assert.equal(project.picker.value, "Portal");
  assert.equal(workplace.picker.disabled, true);
  assert.equal(workplace.picker.value, "Engineer");
  assert.equal(read().projectId, 42);
  assert.equal(read().workplaceId, null);
  await parents.project.source.load("", parents.project.source.before);
  assert.equal(calls.at(-1).before, "2");
  project.value = "30";
  project.onchange();
  assert.equal(workplace.picker.value, "Lead");
  assert.equal(read().projectId, 30);
  project.value = "";
  project.onchange();
  assert.equal(workplace.picker.disabled, false);
  assert.equal(read().workplaceId, 99);
  assert.equal(read().projectId, null);
  assert.equal(read().importance, 4);
});

test("project editing loads only workplaces on demand and allows retry when the catalog is unavailable", async t => {
  experienceDom(t);
  const content = new Element("div");
  const calls = [];
  await renderExperience({content, toolbar: new Element("div"), lang: "en", tab: "projects",
    library: {}, isCurrent: () => true, invoke: async (command, args) => {
      calls.push([command, args.kind, args.selected]);
      if (command === "list_experience") return {entries: [
        {kind: "project", id: 4, title: "Platform", workplaceId: 90, skills: [], startMonth: ""},
      ], caseDetails: {}};
      throw Error("Unavailable");
    }});
  assert.deepEqual(calls, [["list_experience", "projects", undefined]]);
  const edit = content.descendants().find(node => node.textContent === "Edit");
  await edit.onclick();
  assert.ok(content.descendants().some(node => node.textContent === "Error: Unavailable"));
  await edit.onclick();
  assert.deepEqual(calls.slice(1), [["dropdown_options", "workplace", "90"], ["dropdown_options", "workplace", "90"]]);
});

test("пустая коллекция показывает, зачем добавить кейс, и сохраняет действия", async t => {
  experienceDom(t);
  const content = new Element("div");
  const opened = [];
  await renderExperience({content, toolbar: new Element("div"), lang: "en", tab: "cases", library: {cases: []},
    invoke: async () => ({entries: [], caseDetails: {}}), isCurrent: () => true,
    importCases: () => opened.push("import"), openAiExperience: () => opened.push("ai")});
  const nodes = content.descendants();
  assert.ok(nodes.find(node => node.textContent === "Add a case with a concrete result and the skills you used to achieve it."));
  assert.ok(!nodes.some(node => node.tag === "input"));
  await nodes.find(node => node.textContent === "Import experience").onclick();
  nodes.find(node => node.textContent === "Add experience with AI").onclick();
  assert.deepEqual(opened, ["import", "ai"]);
});
