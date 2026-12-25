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

function setup(t, read, lang = "en") {
  globalThis.document = {createElement: tag => new Element(tag)};
  t.after(() => { delete globalThis.document; });
  const content = new Element("div"), toolbar = new Element("header");
  const opened = [], calls = [];
  const context = {content, toolbar, lang, isCurrent: () => true, state: {},
    invoke: async (command, args) => {
      assert.equal(command, "companies_page");
      calls.push(args);
      return read(args);
    },
    openCompany: name => opened.push(name), openVacancy: id => opened.push(id),
    back: () => opened.push("back")};
  return {
    render: (company, options) => renderCompanies({...context, company, ...options}),
    content, toolbar, opened, calls,
    rows: () => content.children[1].children.map(item => item.children[0]),
    search(query) {
      const input = content.children[0].children[0];
      input.value = query;
      return input.oninput();
    },
  };
}

const page = (items, total = items.length, filtered = total, start = 0) => ({items, total, filtered, start});
const studio = {id: "acme studio", name: "Acme Studio", count: 2};
const engineer = {id: 7, name: "Engineer"};

test("Companies uses the database counts and keeps directory and role searches separate", async t => {
  const ui = setup(t, ({company, query}) => {
    if (!company) return query ? page([studio], 2, 1) : page([{id: "acme", name: "Acme", count: 1}, studio]);
    if (company === "acme") return page([{id: 2, name: "Support"}]);
    if (query === "missing") return page([], 2, 0);
    const lead = {id: 3, name: "Team lead"};
    return query ? page([lead], 2, 1) : page([{id: 4, name: "Product designer"}, lead]);
  });
  await ui.render();
  assert.deepEqual(ui.calls, [{company: null, query: "", start: 0, focus: null, lang: "en"}]);
  assert.deepEqual(ui.rows().map(row => row.children.map(el => el.textContent)), [
    ["Acme", "1 vacancy"], ["Acme Studio", "2 vacancies"],
  ]);
  await ui.search("  aCMe  st ");
  assert.equal(ui.rows().length, 1);
  ui.rows()[0].onclick();
  await ui.render(" ACME   STUDIO ");
  assert.equal(ui.calls.at(-1).company, "acme studio");
  assert.equal(ui.toolbar.children[0].textContent, "ACME STUDIO");
  assert.deepEqual(ui.rows().map(row => row.children[0].textContent), ["Product designer", "Team lead"]);
  await ui.search(" LEAD ");
  ui.rows()[0].onclick();
  await ui.render("Acme Studio");
  assert.deepEqual(ui.calls.at(-1), {company: "acme studio", query: " LEAD ", start: 0, focus: 3, lang: "en"});
  assert.equal(document.activeElement, ui.rows()[0]);
  assert.equal(ui.rows().length, 1);
  ui.toolbar.children[1].onclick();
  assert.deepEqual(ui.opened, ["Acme Studio", 3, "back"]);
  await ui.render();
  assert.deepEqual(ui.calls.at(-1), {company: null, query: "  aCMe  st ", start: 0, focus: studio.id, lang: "en"});
  assert.equal(document.activeElement, ui.rows()[0]);
  await ui.render("Acme");
  assert.equal(ui.rows()[0].children[0].textContent, "Support");
  await ui.render("Acme Studio");
  await ui.search("missing");
  assert.equal(ui.content.children[2].hidden, false);
  assert.equal(ui.rows().length, 0);
  await ui.search("");
  assert.equal(ui.rows().length, 2);
});

test("Companies loads only one page at a time and follows the focused company and role across insertions", async t => {
  const ui = setup(t, ({company, start, focus, query}) => {
    if (query) return page([engineer], 44, 1);
    const moved = focus != null;
    const total = moved ? 44 : 43;
    const offset = moved ? 40 : start;
    const items = Array.from({length: Math.min(20, total - offset)}, (_, i) => {
      const n = offset + i - Number(moved);
      return company ? {id: 100 - n, name: "Вакансия " + n} : {id: "студия " + n, name: "Студия " + n, count: 43};
    });
    return page(items, total, total, offset);
  }, "ru");
  for (const company of [null, "Студия 39"]) {
    await ui.render(company);
    assert.equal(ui.content.children[0].children[1].textContent, company ? "43 вакансии" : "43 компании");
    assert.equal(ui.rows().length, 20);
    await ui.content.children[3].children.find(button => button.textContent === "Дальше").onclick();
    assert.equal(ui.calls.at(-1).start, 20);
    assert.equal(document.activeElement, ui.rows()[0]);
    ui.rows()[19].onclick();
    assert.equal(ui.opened.at(-1), company ? 61 : "Студия 39");
    await ui.render(company);
    assert.equal(ui.calls.at(-1).focus, company ? 61 : "студия 39");
    assert.equal(ui.rows().length, 4);
    assert.equal(document.activeElement.children[0].textContent, company ? "Вакансия 39" : "Студия 39");
    assert.equal(ui.content.children[3].children.at(-1).textContent, "Страница 3 из 3");
  }
  assert.deepEqual(ui.calls.map(request => request.start), [0, 20, 20, 0, 20, 20]);
  await ui.search("Engineer");
  assert.equal(ui.calls.at(-1).start, 0);
  assert.equal(ui.content.children[3].hidden, true);
  assert.equal(ui.rows().length, 1);
});

test("Companies shows empty and missing company states and ignores stale navigation", async t => {
  const ui = setup(t, () => page([]));
  await ui.render();
  assert.equal(ui.content.children[0].children[0].textContent, "No companies yet");
  await ui.render("Deleted");
  assert.equal(ui.content.children[0].children[0].textContent, "No vacancies left for this company");
  let current = true;
  await ui.render(null, {isCurrent: () => current, invoke: async () => {
    current = false;
    ui.content.replaceChildren();
    return page([studio]);
  }});
  assert.deepEqual(ui.content.children, []);
});

test("Companies retries the same query and destination and keeps the search control mounted", async t => {
  let attempts = 0;
  const ui = setup(t, () => {
    if (++attempts % 2) throw Error("Read failed");
    return page([engineer]);
  });
  await ui.render("Example");
  assert.equal(ui.content.children[0].attributes.role, "alert");
  await ui.content.children[1].onclick();
  const input = ui.content.children[0].children[0];
  await ui.search("engineer");
  const error = ui.content.children[4];
  assert.equal(error.children[0].attributes.role, "alert");
  await error.children[1].onclick();
  assert.equal(input, ui.content.children[0].children[0]);
  assert.deepEqual(ui.calls[2], ui.calls[3]);
  ui.rows()[0].onclick();
  assert.deepEqual(ui.opened, [7]);
});

test("Companies drops superseded searches before and after the database call", async t => {
  let resolveSlow, notify;
  const started = new Promise(resolve => { notify = resolve; });
  const ui = setup(t, ({query}) => {
    if (query === "slow") {
      notify();
      return new Promise(resolve => { resolveSlow = resolve; });
    }
    return page([studio]);
  });
  await ui.render();
  const skipped = ui.search("skipped");
  const slow = ui.search("slow");
  await started;
  await ui.search("latest");
  resolveSlow(page([]));
  await Promise.all([skipped, slow]);
  assert.deepEqual(ui.calls.map(call => call.query), ["", "slow", "latest"]);
  assert.equal(ui.rows()[0].children[0].textContent, "Acme Studio");
  assert.equal(ui.content.children[0].children[0].value, "latest");
});
