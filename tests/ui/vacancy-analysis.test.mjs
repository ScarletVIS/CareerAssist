import assert from "node:assert/strict";
import test from "node:test";
import {createVacancyAnalysis} from "../../desktop/components/vacancy-analysis.mjs";

class Element {
  children = [];
  constructor(tag) { this.tag = tag; }
  append(...nodes) { this.children.push(...nodes); }
  replaceChildren(...nodes) { this.children = nodes; }
  attributes = {};
  setAttribute(key, value) { this.attributes[key] = value; }
  focus() { this.focused = true; }
  *walk() {
    yield this;
    for (const child of this.children) yield* child.walk();
  }
}

const item = {id: 17, title: "Engineer", company: "Studio", skills: ["SQL"], customDescription: "Reviewed notes",
  description: "Truncated preview", requirements: {months: 12, languages: [], seniority: ""}};
const description = `Original advert. ${"Details of the position. ".repeat(50)}`;

function screen(t, respond, changes = {}) {
  const doc = globalThis.document;
  globalThis.document = {createElement: tag => new Element(tag)};
  t.after(() => { globalThis.document = doc; });
  const calls = [];
  let active = true, saves = 0;
  const section = createVacancyAnalysis({
    item, sources: [{description, analysis: "Legacy analysis"}], lang: "en",
    isCurrent: () => active, aiPreferences: {provider:"codex"}, onSaved: () => { saves++; },
    async invoke(command, args) {
      calls.push([command,args]);
      return respond(command,args);
    },
    ...changes,
  });
  const find = value => [...section.walk()].find(node => node.textContent === value);
  const box = value => [...section.walk()].find(node =>
    node.tag === "label" && node.children[1]?.children[0]?.textContent === value).children[0];
  const read = title => [...section.walk()].find(node => node.attributes["aria-label"] === `Read · ${title}`);
  return {find, box, calls, read, leave: () => { active = false; }, saves: () => saves,
    draft: () => [...section.walk()].find(node => node.tag === "textarea")};
}

test("reading distinguishes saved analysis from the unsaved draft and ignores blank edits", async t => {
  const view = screen(t, () => ({analysis:"First analysis"}), {sources: [{description}]});
  assert.equal(view.read("AI analysis").hidden, true);
  await view.find("Run analysis").onclick();
  const readDraft = view.read("New analysis");
  assert.equal(readDraft.disabled, false);
  view.draft().value = "  ";
  view.draft().oninput();
  assert.equal(readDraft.disabled, true);
  view.draft().value = "Revised analysis";
  view.draft().oninput();
  assert.equal(readDraft.disabled, false);
  await view.find("Save analysis").onclick();
  assert.equal(view.read("AI analysis").hidden, false);
  assert.ok(view.find("Revised analysis"));
});

test("rerun submits the full posting and keeps existing fields unless a change is checked", async t => {
  const view = screen(t, command => command === "ai_analyze_vacancy" ? {
    analysis:"New overview", title:"Data engineer", skills:["Rust"], conditions:{months:24},
  } : undefined, {aiPreferences: {provider:"codex", models:{codex:"demo-model"}}});
  assert.ok(view.find("Legacy analysis"));
  await view.find("Run analysis again").onclick();
  assert.deepEqual(view.calls, [["ai_analyze_vacancy", {provider:"codex", model:"demo-model", language:"en",
    posting:{title:"Engineer", company:"Studio", description:`Reviewed notes\n\n${description.trim()}`, skills:["SQL"]}}]]);
  assert.equal(view.draft().value, "New overview");
  assert.ok(view.draft().focused);
  const title = view.box("Vacancy title");
  assert.equal(title.checked, false);
  assert.equal(view.box("Required skills").checked, false);
  title.checked = true;
  view.draft().value = "Reviewed overview";
  await view.find("Save analysis").onclick();
  assert.deepEqual(view.calls[1], ["save_vacancy_analysis", {
    id:17, analysis:"Reviewed overview", suggestions:{title:"Data engineer"},
  }]);
  assert.ok(view.find("Reviewed overview"));
  assert.equal(view.saves(), 1);
});

test("provider and save failures permit a retry without removing the previous analysis", async t => {
  let attempts = 0;
  const view = screen(t, command => {
    if (++attempts === 1 || command === "save_vacancy_analysis") throw Error("Temporarily unavailable");
    return {analysis:"Proposed overview", metadata:{salary:5000, currency:"USD"}};
  });
  const run = view.find("Run analysis again");
  await run.onclick();
  assert.ok(view.find("Temporarily unavailable"));
  assert.ok(view.find("Legacy analysis"));
  await run.onclick();
  await view.find("Save analysis").onclick();
  assert.deepEqual(view.calls.at(-1), ["save_vacancy_analysis", {id:17, analysis:"Proposed overview"}]);
  assert.equal(view.draft().value, "Proposed overview");
  assert.equal(view.saves(), 0);
  assert.ok(view.find("Legacy analysis"));
});

test("analysis displays saved eligibility and allows accepting the extracted remote scope", async t => {
  const remoteScope = {kind:"restricted", countries:["US"], cities:["Toronto"]};
  const view = screen(t, command => command === "ai_analyze_vacancy" ? {
    analysis:"Work remotely from the US or Toronto.", metadata:{remoteScope},
  } : undefined, {item:{...item, workLocation:"relocationRequired"}});
  assert.ok(view.find("Relocation required"));
  await view.find("Run analysis again").onclick();
  assert.ok(view.find("Countries — US · Cities — Toronto"));
  const scope = view.box("Remote work eligibility");
  assert.equal(scope.checked, false);
  scope.checked = true;
  await view.find("Save analysis").onclick();
  assert.deepEqual(view.calls[1], ["save_vacancy_analysis", {
    id:17, analysis:"Work remotely from the US or Toronto.", suggestions:{remoteScope},
  }]);
});

test("ignores repeated clicks and replies arriving after navigation", async t => {
  let finish;
  const view = screen(t, () => new Promise(resolve => { finish = resolve; }));
  const run = view.find("Run analysis again");
  const pending = run.onclick();
  await run.onclick();
  assert.equal(view.calls.length, 1);
  view.leave();
  finish({analysis:"Late overview", title:"Updated title"});
  await pending;
  assert.equal(view.draft().value, undefined);
  await view.find("Save analysis").onclick();
  assert.equal(view.calls.length, 1);
});
