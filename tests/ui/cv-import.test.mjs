import assert from "node:assert/strict";
import test from "node:test";
import {openCvImport} from "../../desktop/components/cv-import.mjs";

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

function screen(t, respond) {
  const documentBefore = globalThis.document;
  const body = new Element("body");
  globalThis.document = {body, createElement: tag => new Element(tag)};
  t.after(() => { globalThis.document = documentBefore; });
  const calls = [], saves = [];
  openCvImport({
    lang:"en",
    aiPreferences:{provider:"ollama", models:{ollama:"test-model"}},
    invoke(command, args) {
      calls.push([command, args]);
      return respond(command, args);
    },
    afterImport: result => saves.push(result),
  });
  const [dialog] = body.children;
  const find = text => [...dialog.walk()].find(node => node.textContent === text);
  const input = find("CV text").children[0];
  const edit = value => { input.value = value; input.oninput(); };
  return {dialog, find, input, edit, calls, saves};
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
