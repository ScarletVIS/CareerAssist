import assert from "node:assert/strict";
import test from "node:test";
import {renderCompanies} from "../../desktop/components/companies.mjs";

class Element {
  children = [];
  attributes = {};
  constructor(tag) { this.tag = tag; }
  append(...nodes) { this.children.push(...nodes); }
  replaceChildren(...nodes) { this.children = nodes; }
  setAttribute(name, value) { this.attributes[name] = value; }
  focus() { document.activeElement = this; }
}

function setup(t, jobs, lang = "en") {
  globalThis.document = {createElement: tag => new Element(tag)};
  t.after(() => { delete globalThis.document; });
  const content = new Element("div"), toolbar = new Element("header");
  const opened = [];
  const context = {content, toolbar, lang, isCurrent: () => true, state: {},
    invoke: async command => { assert.equal(command, "vacancy_choices"); return jobs; },
    openCompany: name => opened.push(name), openVacancy: id => opened.push(id),
    back: () => opened.push("back")};
  return {
    render: (company, options) => renderCompanies({...context, company, ...options}),
    content, toolbar, opened,
    rows: () => content.children[1].children.map(item => item.children[0]),
    search(query) {
      const input = content.children[0].children[0];
      input.value = query;
      input.oninput();
    },
  };
}

test("Companies groups normalized names, skips blanks, and opens the right vacancy from all saved choices", async t => {
  const ui = setup(t, [
    {id: 5, title: "Ops", company: "   "},
    {id: 4, title: "Product designer", company: "Acme   Studio"},
    {id: 3, title: "Team lead", company: " ACME STUDIO "},
    {id: 2, title: "Support", company: "Acme"},
    {id: 1, title: "Developer", company: ""},
  ]);
  await ui.render();
  assert.deepEqual(ui.rows().map(row => row.children.map(el => el.textContent)), [
    ["Acme", "1 vacancy"], ["Acme Studio", "2 vacancies"],
  ]);
  ui.search("  aCMe  st ");
  assert.equal(ui.rows().length, 1);
  ui.rows()[0].onclick();
  await ui.render(" ACME   STUDIO ");
  assert.equal(ui.toolbar.children[0].textContent, "ACME STUDIO");
  assert.deepEqual(ui.rows().map(row => row.children[0].textContent), ["Product designer", "Team lead"]);
  ui.search(" LEAD ");
  ui.rows()[0].onclick();
  await ui.render("Acme Studio");
  assert.equal(document.activeElement, ui.rows()[0]);
  assert.equal(ui.rows().length, 1);
  ui.toolbar.children[1].onclick();
  assert.deepEqual(ui.opened, ["Acme Studio", 3, "back"]);
  await ui.render();
  assert.equal(ui.rows().length, 1);
  assert.equal(document.activeElement, ui.rows()[0]);
  await ui.render("Acme");
  assert.equal(ui.rows()[0].children[0].textContent, "Support");
  ui.search("missing");
  assert.equal(ui.content.children[2].hidden, false);
  assert.equal(ui.rows().length, 0);
  ui.search("");
  assert.equal(ui.rows().length, 1);
});

test("Companies paginates and returns to the selected company after insertions", async t => {
  const jobs = Array.from({length: 43}, (_, i) => ({id: i + 1, company: "Студия " + i, title: "Инженер"}));
  const ui = setup(t, jobs, "ru");
  await ui.render();
  assert.equal(ui.content.children[0].children[1].textContent, "43 компании");
  assert.equal(ui.rows().length, 20);
  ui.content.children[3].children.find(button => button.textContent === "Дальше").onclick();
  assert.equal(document.activeElement, ui.rows()[0]);
  ui.rows()[19].onclick();
  assert.equal(ui.opened[0], "Студия 39");
  jobs.push({id: 44, company: "Абв", title: "Аналитик"});
  await ui.render();
  assert.equal(ui.rows().length, 4);
  assert.equal(document.activeElement.children[0].textContent, "Студия 39");
  ui.search("Студия 1");
  assert.equal(ui.rows().length, 11);
  assert.equal(ui.content.children[3].hidden, true);
});

test("Companies shows empty and missing company states and ignores stale results", async t => {
  const ui = setup(t, []);
  await ui.render();
  assert.equal(ui.content.children[0].children[0].textContent, "No companies yet");
  await ui.render("Deleted");
  assert.equal(ui.content.children[0].children[0].textContent, "No vacancies left for this company");
  let current = true;
  await ui.render(null, {isCurrent: () => current, invoke: async () => {
    current = false;
    ui.content.replaceChildren();
    return [{id: 5, company: "Stale", title: "Tester"}];
  }});
  assert.deepEqual(ui.content.children, []);
});

test("Companies retries a failed read without changing the destination", async t => {
  const ui = setup(t, []);
  let failed = false;
  await ui.render("Example", {invoke: async () => {
    if (failed) return [{id: 7, company: "Example", title: "Engineer"}];
    failed = true;
    throw Error("Read failed");
  }});
  assert.equal(ui.content.children[0].attributes.role, "alert");
  await ui.content.children[1].onclick();
  ui.rows()[0].onclick();
  assert.deepEqual(ui.opened, [7]);
});
