import test from "node:test";
import assert from "node:assert/strict";
import {renderExperienceGaps} from "../../desktop/components/experience-gaps.mjs";

function fixture(t, {vacancies = () => initial, report = () => supported, evidence, ...options} = {}) {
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
  const calls = [];
  const caseIds = [];
  const prompts = [];
  const ready = renderExperienceGaps({
    content, toolbar, lang: "en", isCurrent: () => true,
    back() {}, openCase: id => caseIds.push(id), openExperienceChat: value => prompts.push(value),
    invoke(command, args) {
      calls.push([command, args]);
      return {recommendation_vacancies:vacancies, experience_gaps_report:report, experience_gaps_evidence:evidence}[command](args);
    },
    ...options,
  });
  const find = (value, root) => tree(root).find(item => item.textContent === value && !item.hidden);
  const nav = label => tree().find(item => item.attributes["aria-label"] === label);
  const inputs = type => tree().filter(item => item.tagName === "input" && item.type === type);
  const details = name => tree().find(item => item.tagName === "details" && item.children[0].textContent === name);
  async function expand(name) {
    const element = details(name);
    element.open = true;
    await element.ontoggle();
    return element;
  }
  function search(value) {
    const [control] = inputs("search");
    control.value = value;
    return control.oninput();
  }
  return {ready, find, inputs, calls, caseIds, prompts, tree, toolbar, nav, expand, search};
}

const initial = {
  items:[
    {id:10, title:"Backend developer", company:"Factory", checked:true},
    {id:6, title:"Platform developer", company:"Studio", checked:false},
  ],
  total:2, filtered:2, selectedCount:1, selectedFiltered:1, start:0,
};
const empty = {...initial, items:initial.items.map(job => ({...job, checked:false})), selectedCount:0, selectedFiltered:0};
const ci = {
  id:3, skill:"CI/CD", vacancyCount:1, declared:true, caseCount:1, experienceCount:1,
  cases:[{id:9, title:"Deploy pipeline"}],
  experience:[{id:8, title:"Gateway", kind:"project"}],
};
const supported = {
  vacancyCount:1, vacanciesWithoutRequirements:0, skillCount:1, supportedCount:1,
  filter:"all", start:0, priority:ci, skills:[ci],
};
const initialRead = ["recommendation_vacancies", {query:"", start:0, change:null}];
const allSkills = ["experience_gaps_report", {filter:"all", start:0}];

test("keeps SQL selection and loads case and workplace links only on expansion", async t => {
  const ui = fixture(t, {evidence:({kind}) => ({items:ci[kind], total:1, start:0})});
  await ui.ready;
  assert.deepEqual(ui.calls, [initialRead, allSkills]);
  assert.deepEqual(ui.inputs("checkbox").map(input => input.checked), [true, false]);
  assert.ok(ui.find("Vacancies · 1 of 1"));
  assert.ok(ui.find("Listed in your profile"));
  assert.ok(ui.find("Cases · 1"));
  assert.equal(ui.find("Project · Gateway"), undefined);
  assert.equal(ui.find("Deploy pipeline"), undefined);
  ui.find("Add experience with AI").onclick();
  assert.match(ui.prompts[0], /CI\/CD.*Deploy pipeline/);
  const linked = await ui.expand("Projects and workplaces · 1");
  assert.ok(ui.find("Project · Gateway", linked));
  await ui.expand("Cases · 1");
  ui.find("Deploy pipeline").onclick();
  assert.deepEqual(ui.caseIds, [9]);
  assert.deepEqual(ui.calls.slice(2), [
    ["experience_gaps_evidence", {id:3, kind:"experience", start:0}],
    ["experience_gaps_evidence", {id:3, kind:"cases", start:0}],
  ]);
});

test("a late comparison does not replace newer results and failures leave the selection ready to retry", async t => {
  let outdated, attempts = 0;
  const ui = fixture(t, {
    vacancies:({change}) => change?.action === "clear" ? empty : initial,
    report() {
      if (++attempts === 1) return new Promise(resolve => { outdated = resolve; });
      if (attempts === 2) throw "Cannot read skills";
      return {...supported, vacanciesWithoutRequirements:1, skillCount:0, supportedCount:0, priority:null, skills:[]};
    },
  });
  await new Promise(setImmediate);
  await ui.find("Clear selection").onclick();
  assert.ok(ui.find("Select vacancies to see where you need examples."));
  await ui.find("Select results").onclick();
  assert.ok(ui.find("Cannot read skills"));
  await ui.find("Try again").onclick();
  assert.ok(ui.find("The selected vacancies have no recorded skill requirements."));
  outdated(supported);
  await ui.ready;
  assert.equal(ui.find("CI/CD"), undefined);
  assert.deepEqual(ui.calls.slice(-2), [allSkills, allSkills]);
});

test("shows 20 vacancies and asks SQL to select every match across all pages", async t => {
  const selection = {};
  let selectedCount = 0;
  const ui = fixture(t, {selection, vacancies({query, start, change}) {
    if (change?.action === "toggle") selectedCount = 1;
    if (change?.action === "selectResults") selectedCount = 22;
    if (change?.action === "clear") selectedCount = 0;
    const filtered = query ? 21 : 43;
    const items = Array.from({length:Math.min(filtered - start, 20)}, (_, i) => {
      const id = (start + i + 1) * (query ? 2 : 1);
      return {id, title:"Developer " + id, company:id % 2 ? "South" : "North",
        checked:selectedCount > 0 && (id === 21 || (selectedCount === 22 && !(id % 2)))};
    });
    const selectedFiltered = query ? Math.max(0, selectedCount - 1) : selectedCount;
    return {items, total:43, filtered, selectedCount, selectedFiltered, start};
  }});
  await ui.ready;
  const pages = ui.nav("Vacancies to compare pages");
  assert.equal(ui.inputs("checkbox").length, 20);
  assert.equal(ui.find("Developer 21"), undefined);
  await ui.find("Next", pages).onclick();
  assert.ok(ui.find("Developer 21"));
  const first = ui.inputs("checkbox")[0];
  first.checked = true;
  await first.onchange();
  assert.deepEqual(ui.calls.at(-2), ["recommendation_vacancies",
    {query:"", start:20, change:{action:"toggle", id:21, checked:true}}]);
  assert.deepEqual(ui.calls.at(-1), allSkills);
  assert.equal(ui.inputs("checkbox")[0], first);
  await ui.find("Previous", pages).onclick();
  assert.equal(ui.inputs("checkbox")[0].checked, false);
  await ui.find("Next", pages).onclick();
  assert.equal(ui.inputs("checkbox")[0].checked, true);
  await ui.search("north");
  assert.deepEqual(ui.calls.at(-1), ["recommendation_vacancies", {query:"north", start:0, change:null}]);
  assert.ok(ui.find("Developer 2"));
  assert.equal(ui.inputs("checkbox").length, 20);
  await ui.find("Select results").onclick();
  assert.deepEqual(ui.calls.at(-2), ["recommendation_vacancies",
    {query:"north", start:0, change:{action:"selectResults"}}]);
  assert.equal(ui.find("Select results").disabled, true);
  assert.ok(ui.find("Selected 22 of 43"));
  await ui.find("Next", pages).onclick();
  assert.equal(ui.inputs("checkbox").length, 1);
  assert.equal(ui.inputs("checkbox")[0].checked, true);
  await ui.find("Clear selection").onclick();
  assert.deepEqual(ui.calls.at(-1), ["recommendation_vacancies", {query:"north", start:20, change:{action:"clear"}}]);
  await ui.find("Previous", pages).onclick();
  assert.ok(ui.inputs("checkbox").every(item => !item.checked));
  assert.deepEqual(selection, {});
  assert.equal(ui.calls.filter(([command]) => command === "experience_gaps_report").length, 2);
});

test("filters are applied by SQL, including fallback to all, while layout switches stay local", async t => {
  const selection = {};
  const missing = {id:23, skill:"Docker", vacancyCount:2, declared:true, caseCount:0, experienceCount:0,
    cases:[], experience:[]};
  let all = true;
  const ui = fixture(t, {selection, vacancies({change}) {
    if (change) all = false;
    return all ? {...initial, selectedCount:2, selectedFiltered:2, items:initial.items.map(job => ({...job, checked:true}))}
      : initial;
  }, report({filter}) {
    return all ? {...supported, filter, vacancyCount:2, skillCount:2, priority:missing,
      skills:filter === "missing" ? [missing] : [missing, ci]} : supported;
  }});
  await ui.ready;
  assert.equal(ui.toolbar.children[0].textContent, "Recommendations");
  const edit = ui.toolbar.children.at(-1);
  assert.equal(edit.attributes["aria-expanded"], "false");
  assert.equal(ui.find("50%").style["--coverage"], "50%");
  assert.ok(ui.find("Add an example · Docker"));
  await ui.find("No examples · 1").onclick();
  assert.deepEqual(ui.calls.at(-1), ["experience_gaps_report", {filter:"missing", start:0}]);
  ui.find("Cards").onclick();
  assert.deepEqual(selection, {layout:"cards"});
  assert.equal(ui.find("Cards").attributes["aria-pressed"], "true");
  assert.equal(ui.find("CI/CD"), undefined);
  assert.ok(ui.find("Docker"));
  assert.ok(ui.find("50%"));
  assert.equal(ui.calls.length, 3);
  edit.onclick();
  assert.equal(edit.attributes["aria-expanded"], "true");
  const check = ui.inputs("checkbox")[1];
  check.checked = false;
  await check.onchange();
  assert.deepEqual(ui.calls.at(-1), ["experience_gaps_report", {filter:"missing", start:0}]);
  assert.equal(ui.find("All skills · 1").attributes["aria-pressed"], "true");
  assert.equal(ui.find("No examples · 0").disabled, true);
  assert.ok(ui.find("CI/CD"));
  assert.ok(ui.find("100%"));
  ui.find("Done").onclick();
  assert.equal(document.activeElement, edit);
});

test("skill pages are independent of vacancy pages and survive a layout switch", async t => {
  const ui = fixture(t, {report:({start}) => ({
    ...supported, skillCount:22, supportedCount:22, start,
    skills:Array.from({length:start ? 2 : 20}, (_, i) => ({...ci, id:start + i + 1, skill:"Skill " + (start + i)})),
  })});
  await ui.ready;
  assert.equal(ui.tree().filter(node => node.tagName === "article").length, 20);
  await ui.find("Next", ui.nav("Skill pages")).onclick();
  ui.find("Cards").onclick();
  assert.ok(ui.find("Skill 21"));
  assert.equal(ui.find("Skill 0"), undefined);
  assert.ok(ui.find("All skills · 22"));
  assert.equal(ui.inputs("checkbox").length, 2);
  assert.deepEqual(ui.calls, [initialRead, allSkills, ["experience_gaps_report", {filter:"all", start:20}]]);
});

test("an empty collection never requests a comparison", async t => {
  const ui = fixture(t, {vacancies:() => ({...empty, items:[], total:0, filtered:0})});
  await ui.ready;
  assert.ok(ui.find("Add vacancies with skill requirements."));
  assert.deepEqual(ui.calls, [initialRead]);
});

test("rapid changes reach SQLite in order before a new search reads the resulting selection", async t => {
  let release;
  const changes = [];
  const ui = fixture(t, {vacancies({change, query}) {
    if (!change && !query) return empty;
    if (change) {
      changes.push(change);
      if (changes.length === 1) return new Promise(resolve => { release = () => resolve(initial); });
    }
    return {...initial, selectedCount:2, selectedFiltered:query ? 1 : 2, filtered:query ? 1 : 2,
      items:initial.items.slice(query ? 1 : 0).map(job => ({...job, checked:true}))};
  }});
  await ui.ready;
  const [first, second] = ui.inputs("checkbox");
  first.checked = second.checked = true;
  const responses = [first.onchange(), second.onchange(), ui.search("studio")];
  await new Promise(setImmediate);
  assert.deepEqual(changes, [{action:"toggle", id:10, checked:true}]);
  release();
  await Promise.all(responses);
  assert.deepEqual(changes.at(-1), {action:"toggle", id:6, checked:true});
  assert.deepEqual(ui.calls.slice(-2), [
    ["recommendation_vacancies", {query:"studio", start:0, change:null}], allSkills,
  ]);
  assert.equal(ui.calls.filter(([command]) => command === "experience_gaps_report").length, 1);
  assert.equal(ui.inputs("checkbox").length, 1);
  assert.ok(ui.find("Selected 2 of 2"));
});

test("typing skips intermediate queries and late search replies cannot replace new matches", async t => {
  let finish, notify;
  const pending = new Promise(resolve => { notify = resolve; });
  const ui = fixture(t, {vacancies({query}) {
    if (query === "old") return new Promise(resolve => { finish = resolve; notify(); });
    if (query === "new") return {...initial, filtered:0, selectedFiltered:0, items:[]};
    return initial;
  }});
  await ui.ready;
  const stale = ui.search("old");
  await pending;
  await Promise.all([ui.search("n"), ui.search("ne"), ui.search("new")]);
  finish(initial);
  await stale;
  assert.deepEqual(ui.calls.slice(2).map(([, args]) => args.query), ["old", "new"]);
  assert.ok(ui.find("No vacancies found."));
  assert.equal(ui.find("Select results").disabled, true);
  assert.equal(ui.inputs("checkbox").length, 0);
  assert.ok(ui.find("CI/CD"));
});

test("failed reads and checkbox changes can be retried without losing the stored selection", async t => {
  let attempts = 0;
  const ui = fixture(t, {vacancies({change}) {
    if (++attempts === 1) throw "Vacancies unavailable";
    if (attempts === 3) throw "Could not change selection";
    return change ? empty : initial;
  }});
  await ui.ready;
  assert.ok(ui.find("Vacancies unavailable"));
  assert.equal(ui.find("Done").disabled, true);
  await ui.find("Try again").onclick();
  const [check] = ui.inputs("checkbox");
  check.checked = false;
  await check.onchange();
  assert.ok(ui.find("Could not change selection"));
  assert.ok(ui.find("CI/CD"));
  assert.ok(ui.find("100%"));
  assert.equal(check.checked, true);
  await ui.find("Try again").onclick();
  assert.deepEqual(ui.calls.filter(([, args]) => args.change), Array(2).fill(["recommendation_vacancies",
    {query:"", start:0, change:{action:"toggle", id:10, checked:false}}]));
  assert.equal(check.checked, false);
  assert.ok(ui.find("Select vacancies to see where you need examples."));
});

test("a pending or failed search never applies a bulk change to invisible matches", async t => {
  let retry = false;
  const ui = fixture(t, {vacancies({query}) {
    if (!query) return initial;
    if (!retry) throw "Search unavailable";
    return {...initial, items:[initial.items[1]], filtered:1, selectedFiltered:0};
  }});
  await ui.ready;
  const select = ui.find("Select results");
  const list = ui.tree().find(node => node.className === "experience-gaps-choices");
  assert.equal(select.disabled, false);
  const pending = ui.search("studio");
  assert.equal(select.disabled, true);
  assert.equal(list.hidden, true);
  await select.onclick();
  await pending;
  assert.ok(ui.find("Search unavailable"));
  assert.equal(select.disabled, true);
  assert.equal(list.hidden, true);
  await select.onclick();
  assert.equal(ui.calls.some(([, args]) => args.change), false);
  retry = true;
  await ui.find("Try again").onclick();
  assert.equal(select.disabled, false);
  assert.equal(list.hidden, false);
  assert.equal(ui.inputs("checkbox").length, 1);
  assert.equal(ui.find("Factory"), undefined);
});

test("case totals use SQL counts, with retry, paging and a direct link on the second evidence page", async t => {
  let failed = false;
  const ui = fixture(t, {
    report:() => ({...supported, priority:null, skills:[{...ci, caseCount:21}]}),
    evidence({start}) {
      if (start && !failed) { failed = true; throw "Cases unavailable"; }
      return {total:21, start, items:Array.from({length:start ? 1 : 20}, (_, i) => ({
        id:start + i + 1, title:"Case " + (start + i + 1),
      }))};
    },
  });
  await ui.ready;
  assert.ok(ui.find("Examples available"));
  assert.equal(ui.find("Add another"), undefined);
  const panel = await ui.expand("Cases · 21");
  assert.ok(ui.find("Case 20"));
  assert.equal(ui.find("Case 21"), undefined);
  const pages = ui.nav("Cases · 21 · CI/CD");
  await ui.find("Next", pages).onclick();
  assert.ok(ui.find("Cases unavailable"));
  await ui.find("Try again", panel).onclick();
  assert.equal(ui.find("Case 20"), undefined);
  ui.find("Cards").onclick();
  ui.find("Case 21").onclick();
  assert.deepEqual(ui.caseIds, [21]);
  assert.deepEqual(ui.calls.slice(2), [0, 20, 20].map(start =>
    ["experience_gaps_evidence", {id:3, kind:"cases", start}]));
});

test("a failed second click preserves the first committed change and its report", async t => {
  const ui = fixture(t, {vacancies({change}) {
    if (!change) return empty;
    if (change.id === 6) throw "Write failed";
    return initial;
  }});
  await ui.ready;
  const [first, second] = ui.inputs("checkbox");
  first.checked = second.checked = true;
  await Promise.all([first.onchange(), second.onchange()]);
  assert.equal(first.checked, true);
  assert.equal(second.checked, false);
  assert.ok(ui.find("Selected 1 of 2"));
  assert.ok(ui.find("Write failed"));
  assert.ok(ui.find("CI/CD"));
});
