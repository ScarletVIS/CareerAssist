import assert from "node:assert/strict";
import test from "node:test";
import {openCvImport} from "../../desktop/components/cv-import.mjs";
import {openExperienceAi} from "../../desktop/components/experience-ai.mjs";

class Element {
  children = [];
  attributes = {};
  value = "";
  constructor(tag) { this.tag = tag; }
  append(...nodes) { this.children.push(...nodes); }
  replaceChildren(...nodes) { this.children = nodes; }
  setAttribute(key, value) { this.attributes[key] = value; }
  focus() { this.focused = true; }
  get valueAsNumber() { return Number(this.value); }
  get validity() { return {valid:!this.required || Boolean(this.value)}; }
  reportValidity() { return this.validity.valid; }
  showModal() { this.open = true; }
  close() { this.open = false; this.onclose?.(); }
  remove() {}
  *walk() {
    yield this;
    for (const child of this.children) yield* child.walk();
  }
}

function screen(t, respond, open = openCvImport, inputLabel = "CV text") {
  const documentBefore = globalThis.document;
  const body = new Element("body");
  globalThis.document = {body, createElement: tag => new Element(tag)};
  t.after(() => { globalThis.document = documentBefore; });
  const calls = [], saves = [];
  open({
    lang:"en",
    aiPreferences:{provider:"ollama", models:{ollama:"test-model"}},
    invoke(command, args) {
      calls.push([command, args]);
      return respond(command, args);
    },
    afterImport: result => saves.push(result),
    afterSave: draft => saves.push(draft),
  });
  const [dialog] = body.children;
  const find = text => [...dialog.walk()].find(node => node.textContent === text);
  const input = find(inputLabel).children[0];
  const edit = value => { input.value = value; input.oninput(); };
  return {dialog, find, input, edit, calls, saves};
}

function experienceScreen(t, respond) {
  return screen(t, respond, openExperienceAi, "What experience would you like to add?");
}

test("loads a file locally and imports only explicitly reviewed data with usable links", async t => {
  const view = screen(t, command => {
    if (command === "read_cv_file") return "Raw CV text";
    if (command === "ai_parse_cv") return {
      profile:{name:"Sam", skills:["Rust"]},
      workplaces:[{key:"work", title:"Engineer", company:"Studio"}],
      projects:[{key:"project", title:"Scheduler", workplaceKey:"work"}],
      achievements:[{title:"Shipped scheduler", projectKey:"project"}],
      cases:[{title:"Migration", projectKey:"project", workplaceKey:"work", action:"Wrote the migration."}],
    };
    return {added:3, existing:0, profileUpdated:true};
  });
  const file = view.find("PDF, DOCX, TXT or Markdown file").children[0];
  const bytes = new Uint8Array([1, 2, 3]);
  file.files = [{name:"cv.docx", size:bytes.length, arrayBuffer:async () => bytes.buffer}];
  await file.onchange();
  assert.deepEqual(view.calls, [["read_cv_file", {name:"cv.docx", bytes:[1, 2, 3]}]]);
  assert.equal(view.input.value, "Raw CV text");
  view.edit("Reviewed CV text");
  await view.find("Analyze CV").onclick();
  assert.deepEqual(view.calls[1], ["ai_parse_cv", {provider:"ollama", model:"test-model", text:"Reviewed CV text"}]);
  assert.equal(view.calls.length, 2);

  const profileName = [...view.dialog.walk()].find(node => node.attributes["aria-label"] === "First name");
  profileName.value = "Samira";
  const excluded = [...view.dialog.walk()].find(node =>
    node.tag === "label" && node.children[1]?.textContent === "Engineer · Studio");
  excluded.children[0].checked = false;
  excluded.children[0].onchange();
  await view.find("Import selected").onclick();
  const [command, {draft}] = view.calls[2];
  assert.equal(command, "apply_cv_import");
  assert.deepEqual(draft.profile, {name:"Samira", skills:["Rust"]});
  assert.deepEqual(draft.workplaces, []);
  assert.equal(draft.projects[0].title, "Scheduler");
  assert.equal(draft.projects[0].workplaceKey, undefined);
  assert.equal(draft.cases[0].workplaceKey, undefined);
  assert.equal(draft.cases[0].projectKey, "project");
  assert.equal(view.dialog.open, false);
  assert.equal(view.saves.length, 1);
});

test("a model response for old text is ignored and a save failure leaves edits available", async t => {
  let finish;
  let attempts = 0;
  const view = screen(t, command => {
    if (command === "apply_cv_import") throw Error("Could not save");
    if (++attempts === 1) return new Promise(resolve => { finish = resolve; });
    return {profile:{name:"Sam"}};
  });
  const analyze = view.find("Analyze CV");
  const save = view.find("Import selected");
  view.edit("First input");
  const pending = analyze.onclick();
  view.edit("Revised");
  finish({profile:{name:"Stale"}});
  await pending;
  assert.equal(save.hidden, true);
  assert.equal(analyze.disabled, false);

  await analyze.onclick();
  const profileName = [...view.dialog.walk()].find(node => node.attributes["aria-label"] === "First name");
  profileName.value = "Revised name";
  await save.onclick();
  assert.equal(view.dialog.open, true);
  assert.equal(save.disabled, false);
  assert.equal(profileName.value, "Revised name");
  assert.ok(view.find("Could not save"));
});

test("closing the dialog while analyzing prevents a late reply from appearing", async t => {
  let finish;
  const view = screen(t, () => new Promise(resolve => { finish = resolve; }));
  view.edit("CV");
  const pending = view.find("Analyze CV").onclick();
  view.find("Close").onclick();
  finish({profile:{name:"Late"}});
  await pending;
  assert.equal(view.dialog.open, false);
  assert.equal(view.find("Import selected").hidden, true);
  assert.equal(view.calls.length, 1);
});

test("provider failure clears the progress message and allows a retry", async t => {
  let attempts = 0;
  const view = screen(t, () => {
    if (++attempts === 1) throw Error("Provider unavailable");
    return {profile:{name:"Sam"}};
  });
  view.edit("Sample CV");
  const analyze = view.find("Analyze CV");
  await analyze.onclick();
  assert.ok(view.find("Provider unavailable"));
  assert.equal(view.find("Analyzing the CV…"), undefined);
  assert.equal(analyze.disabled, false);
  await analyze.onclick();
  assert.ok(view.find("Review the fields and select what to import."));
});

test("asks for missing details, preserves the answer on failure, and saves only reviewed experience", async t => {
  const question = "How did you measure the outcome?";
  let attempts = 0;
  const view = experienceScreen(t, (command, args) => {
    if (command === "apply_cv_import") return {added:args.draft.cases.length};
    if (args.clarifications.length === 0) return {draft:{}, questions:[question]};
    if (++attempts === 1) throw Error("Provider unavailable");
    return {draft:{profile:{name:"Ignored"}, cases:[{title:"Search latency", result:"20% faster"}]}, questions:[]};
  });
  const generate = view.find("Prepare draft");
  const save = view.find("Save selected");
  await generate.onclick();
  assert.equal(view.calls.length, 0);
  view.edit("I improved search latency");
  await generate.onclick();
  assert.equal(save.hidden, true);
  assert.equal(view.find("Review draft"), undefined);
  const answer = view.find(question).children[0];
  const refine = view.find("Send answers");
  assert.equal(refine.disabled, true);
  answer.value = "  p95 fell by 20%.  ";
  answer.oninput();
  await refine.onclick();
  assert.ok(view.find("Provider unavailable"));
  assert.equal(view.input.value, "I improved search latency");
  assert.equal(answer.value, "  p95 fell by 20%.  ");
  await refine.onclick();
  assert.deepEqual(view.calls.slice(1, 3), Array(2).fill(["ai_draft_experience", {
    provider:"ollama", model:"test-model", text:"I improved search latency", language:"en",
    clarifications:[{question, answer:"p95 fell by 20%."}],
  }]));
  assert.equal(save.hidden, false);
  view.find("Outcome").children[0].value = "p95 latency fell by 20%.";
  await save.onclick();
  assert.equal(view.calls[3][0], "apply_cv_import");
  const [{cases, profile}] = view.saves;
  assert.deepEqual(profile, {});
  assert.equal(cases[0].result, "p95 latency fell by 20%.");
  assert.equal(view.dialog.open, false);
});

test("can skip optional questions and retains selected edits if saving fails", async t => {
  const view = experienceScreen(t, command => {
    if (command === "apply_cv_import") throw Error("Could not save");
    return {draft:{projects:[{key:"p1", title:"Search"}]}, questions:["How large was the team?"]};
  });
  view.edit("I worked on Search");
  await view.find("Prepare draft").onclick();
  const save = view.find("Save selected");
  assert.equal(save.hidden, true);
  view.find("Review draft").onclick();
  const title = view.find("Title").children[0];
  title.value = "Search project";
  await save.onclick();
  assert.equal(view.calls.length, 2);
  assert.equal(view.dialog.open, true);
  assert.equal(title.value, "Search project");
  assert.equal(save.disabled, false);
  assert.ok(view.find("Could not save"));
});

test("a case inherits the workplace of the project selected in the review", async t => {
  const view = experienceScreen(t, command => {
    if (command === "apply_cv_import") return {added:5};
    return {draft:{
      workplaces:[{key:"w1", title:"Engineer", company:"Studio"}, {key:"w2", title:"Lead", company:"Lab"}],
      projects:[{key:"p1", title:"Old project", workplaceKey:"w1"}, {key:"p2", title:"New project", workplaceKey:"w2"}],
      cases:[{title:"Migration", projectKey:"p1", workplaceKey:"w1"}],
    }, questions:[]};
  });
  view.edit("My migration project");
  await view.find("Prepare draft").onclick();
  const project = view.find("Project").children[0];
  const workplaces = [...view.dialog.walk()].filter(node => node.textContent === "Workplace");
  const workplace = workplaces.at(-1).children[0];
  assert.equal(workplace.disabled, true);
  project.value = "p2";
  project.onchange();
  await view.find("Save selected").onclick();
  const [{cases}] = view.saves;
  assert.equal(cases[0].projectKey, "p2");
  assert.equal(cases[0].workplaceKey, undefined);
});
