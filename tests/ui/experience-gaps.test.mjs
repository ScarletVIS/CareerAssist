import test from "node:test";
import assert from "node:assert/strict";
import {renderExperienceGaps} from "../../desktop/components/experience-gaps.mjs";

function fixture(t, context) {
  class Element {
    children = [];
    attributes = {};
    style = {setProperty(key, value) { this[key] = value; }};
    constructor(tagName) { this.tagName = tagName; }
    append(...children) { this.children.push(...children); }
    replaceChildren(...children) { this.children = children; }
    setAttribute(name, value) { this.attributes[name] = value; }
    focus() { document.activeElement = this; }
  }
  const original = globalThis.document;
  globalThis.document = {createElement: tag => new Element(tag)};
  t.after(() => { globalThis.document = original; });
  const content = new Element("main");
  const toolbar = new Element("div");
  const tree = (root = content) => [root, ...root.children.flatMap(tree)];
  const vacancies = [
    {id: 6, title: "Platform developer", company: "Studio"},
    {id: 10, title: "Backend developer", company: "Factory"},
  ];
  const calls = [];
  const caseIds = [];
  const prompts = [];
  const {invoke, ...options} = context;
  const ready = renderExperienceGaps({
    content, toolbar, lang: "en", library: {vacancies}, isCurrent: () => true,
    back() {}, openCase: id => caseIds.push(id), openExperienceChat: value => prompts.push(value),
    invoke(command, args) { calls.push([command, args]); return invoke(args.ids); },
    ...options,
  });
  const find = (value) => tree().find(item => item.textContent === value);
  const inputs = type => tree().filter(item => item.tagName === "input" && item.type === type);
  return {ready, find, inputs, calls, caseIds, prompts, tree, toolbar};
}

const supported = {
  vacancyCount: 1,
  vacanciesWithoutRequirements: 0,
  skills: [{skill: "CI/CD", vacancyCount: 1, declared: true, cases: [{id: 9, title: "Deploy pipeline"}],
    experience: [{id: 8, title: "Gateway", kind: "project"}]}],
};

test("chooses favorites first and keeps declared skills, linked work, and case actions distinct", async t => {
  const selection = {ids: null};
  const ui = fixture(t, {selection, favoriteIds: [10, 100], invoke: () => supported});
  await ui.ready;
  assert.deepEqual(ui.calls, [["experience_gaps_report", {ids: [10]}]]);
  assert.deepEqual(ui.inputs("checkbox").map(input => input.checked), [true, false]);
  assert.ok(ui.find("Vacancies · 1 of 1"));
  assert.ok(ui.find("Listed in your profile"));
  assert.ok(ui.find("Cases · 1"));
  assert.ok(ui.find("Project · Gateway"));
  ui.find("Deploy pipeline").onclick();
  ui.find("Add experience with AI").onclick();
  assert.deepEqual(ui.caseIds, [9]);
  assert.match(ui.prompts[0], /CI\/CD.*Deploy pipeline/);

  const [search] = ui.inputs("search");
  search.value = "studio";
  search.oninput();
  assert.equal(ui.inputs("checkbox").length, 1);
  await ui.find("Select results").onclick();
  assert.deepEqual(selection.ids, [10, 6]);
  assert.deepEqual(ui.calls.at(-1), ["experience_gaps_report", {ids: [10, 6]}]);

  await ui.find("Clear selection").onclick();
  assert.deepEqual(selection.ids, []);
  assert.equal(ui.calls.length, 2);
  assert.ok(ui.find("Select vacancies to see where you need examples."));
});

test("a late comparison does not replace newer results and failures leave the selection ready to retry", async t => {
  let outdated;
  const selection = {ids: []};
  const ui = fixture(t, {selection, invoke(ids) {
    if (ids.length === 1) {
      return new Promise(resolve => { outdated = resolve; });
    }
    if (ui.calls.length === 2) return Promise.reject("Cannot read skills");
    return {vacancyCount: 2, vacanciesWithoutRequirements: 1, skills: []};
  }});
  await ui.ready;
  const checks = ui.inputs("checkbox");
  checks[0].checked = true;
  const first = checks[0].onchange();
  checks[1].checked = true;
  await checks[1].onchange();
  assert.ok(ui.find("Cannot read skills"));
  assert.deepEqual(selection.ids, [6, 10]);
  await ui.find("Try again").onclick();
  assert.ok(ui.find("The selected vacancies have no recorded skill requirements."));
  outdated(supported);
  await first;
  assert.equal(ui.find("CI/CD"), undefined);
});

test("limits checkboxes to one page, keeps selections and selects the entire filtered result", async t => {
  const vacancies = Array.from({length: 43}, (_, i) => ({
    id: i + 1, title: "Developer " + (i + 1), company: i % 2 ? "North" : "South",
  }));
  const selection = {ids: []};
  const ui = fixture(t, {library: {vacancies}, selection, invoke: () => supported});
  await ui.ready;
  assert.equal(ui.inputs("checkbox").length, 20);
  assert.equal(ui.find("Developer 21"), undefined);
  ui.find("Next").onclick();
  assert.ok(ui.find("Developer 21"));
  const first = ui.inputs("checkbox")[0];
  first.checked = true;
  await first.onchange();
  assert.deepEqual(selection.ids, [21]);
  ui.find("Previous").onclick();
  assert.equal(ui.inputs("checkbox")[0].checked, false);
  ui.find("Next").onclick();
  assert.equal(ui.inputs("checkbox")[0].checked, true);
  const [search] = ui.inputs("search");
  search.value = "north";
  search.oninput();
  assert.ok(ui.find("Developer 2"));
  assert.equal(ui.inputs("checkbox").length, 20);
  await ui.find("Select results").onclick();
  assert.deepEqual(selection.ids, [21, ...vacancies.filter(job => job.company === "North").map(job => job.id)]);
  ui.find("Next").onclick();
  assert.equal(ui.inputs("checkbox").length, 1);
  assert.equal(ui.inputs("checkbox")[0].checked, true);
  await ui.find("Clear selection").onclick();
  ui.find("Previous").onclick();
  assert.ok(ui.inputs("checkbox").every(item => !item.checked));
});

test("recommendations compare the collection, filter and switch views without fetching again", async t => {
  const selection = {ids: null};
  const missing = {skill: "Docker", vacancyCount: 2, declared: true, cases: [], experience: []};
  const ui = fixture(t, {selection, favoriteIds: [999], invoke: ids => ids.length === 2
    ? {...supported, vacancyCount: 2, skills: [missing, ...supported.skills]} : supported});
  await ui.ready;
  assert.deepEqual(ui.calls, [["experience_gaps_report", {ids: [6, 10]}]]);
  assert.equal(ui.toolbar.children[0].textContent, "Recommendations");
  const edit = ui.toolbar.children.at(-1);
  assert.equal(edit.attributes["aria-expanded"], "false");
  assert.equal(ui.find("50%").style["--coverage"], "50%");
  assert.ok(ui.find("Add an example · Docker"));
  ui.find("No examples · 1").onclick();
  ui.find("Cards").onclick();
  assert.equal(selection.layout, "cards");
  assert.equal(ui.find("Cards").attributes["aria-pressed"], "true");
  assert.equal(ui.find("CI/CD"), undefined);
  assert.ok(ui.find("Docker"));
  assert.equal(ui.calls.length, 1);
  edit.onclick();
  assert.equal(edit.attributes["aria-expanded"], "true");
  const check = ui.inputs("checkbox")[0];
  check.checked = false;
  await check.onchange();
  assert.equal(ui.find("All skills · 1").attributes["aria-pressed"], "true");
  assert.equal(ui.find("No examples · 0").disabled, true);
  assert.ok(ui.find("CI/CD"));
  assert.ok(ui.find("100%"));
  ui.find("Done").onclick();
  assert.equal(document.activeElement, edit);
});

test("skill pages are independent of vacancy pages and survive a layout switch", async t => {
  const skills = Array.from({length: 22}, (_, i) => ({...supported.skills[0], skill: "Skill " + i}));
  const ui = fixture(t, {invoke: () => ({...supported, skills})});
  await ui.ready;
  assert.equal(ui.tree().filter(node => node.tagName === "article").length, 20);
  const pages = ui.tree().find(node => node.attributes["aria-label"] === "Skill pages");
  ui.tree(pages).find(node => node.textContent === "Next").onclick();
  ui.find("Cards").onclick();
  assert.ok(ui.find("Skill 21"));
  assert.equal(ui.find("Skill 0"), undefined);
  assert.equal(ui.inputs("checkbox").length, 2);
  assert.equal(ui.calls.length, 1);
});
