import assert from "node:assert/strict";
import test from "node:test";
import {renderVacancyInbox} from "../../desktop/components/vacancy-inbox.mjs";

class Node {
  children = [];
  attributes = {};
  constructor(tag) { this.tag = tag; }
  setAttribute(key, value) { this.attributes[key] = value; }
  append(...children) {
    for (const child of children) child.parent = this;
    this.children.push(...children);
  }
  remove() {
    this.parent.children = this.parent.children.filter(item => item !== this);
  }
  prepend(...children) { this.children.unshift(...children); }
  replaceChildren(...children) { this.children = []; this.append(...children); }
  focus() { document.activeElement = this; }
}
const link = "https://www.linkedin.com/jobs/view/12";
const posting = {title: "Release engineer", company: "Example", url: link, status: "new", description: "", skills: []};
const materialized = {
  card: {id: 3, title: "Backend engineer", company: "Studio", description: "Improve delivery.", workFormat: "remote",
    salaryMin: 3500, salary: 4500, currency: "USD", period: "month", skills: ["Rust", "SQL"]},
  provider: "hh", status: "new", confirmedSkills: ["Rust"],
};

function deferred() {
  let resolve, reject;
  const promise = new Promise((done, fail) => { resolve = done; reject = fail; });
  return {promise, resolve, reject};
}

async function setup(t, invoke, onChanged) {
  globalThis.document = {createElement: tag => new Node(tag)};
  t.after(() => { delete globalThis.document; });
  const content = new Node("main");
  const toolbar = new Node("header");
  const invoked = [];
  const opened = [];
  const refresh = await renderVacancyInbox({content, toolbar, lang: "en", isCurrent: () => true,
    async invoke(command, args) {
      invoked.push([command, args]);
      const response = await invoke(command, args);
      if (command !== "vacancy_inbox_list") return response;
      const counts = {new: 0, favorite: 0, hidden: 0};
      const rows = [...response.linkedin, ...response.vacancies];
      for (const row of rows) counts[row.status]++;
      const selected = rows.filter(row => row.status === args.status);
      const offset = Math.min(args.offset, Math.max(0, Math.floor((selected.length - 1) / 20) * 20));
      const page = structuredClone(selected.slice(offset, offset + 20));
      return {counts, offset, linkedin: page.filter(row => !row.card), vacancies: page.filter(row => row.card)};
    }, onChanged, back() {}, openVacancy(id) { opened.push(["vacancy", id]); },
    prepareApplication(id) { opened.push(["application", id]); }});
  const tree = node => [node, ...node.children.flatMap(tree)];
  const find = predicate => [...tree(toolbar), ...tree(content)].find(predicate);
  const button = caption => find(node => node.tag === "button"
    && (node.textContent === caption || node.textContent.startsWith(`${caption} · `)));
  const form = () => find(node => node.tag === "form");
  const input = () => find(node => node.tag === "textarea");
  return {find, button, form, input, invoked, opened, refresh};
}

test("triages vacancies persistently and shows which required skills are backed by experience", async t => {
  let status = "new";
  const view = await setup(t, (command, args) => {
    if (command === "vacancy_inbox_list") return {linkedin: [], vacancies: [{...materialized, status}]};
    assert.equal(command, "vacancy_inbox_set_status");
    assert.equal(args.id, 3);
    status = args.status;
  });
  assert.ok(view.find(node => node.textContent === "Remote"));
  assert.ok(view.find(node => node.textContent?.includes("3,500–4,500 USD")));
  assert.ok(view.find(node => node.attributes["aria-label"] === "Rust · supported by experience"));
  assert.equal(view.find(node => node.attributes["aria-label"] === "SQL · supported by experience"), undefined);
  await view.button("Favorite").onclick();
  assert.equal(status, "favorite");
  await view.button("Favorites").onclick();
  view.button("Prepare application").onclick();
  assert.deepEqual(view.opened, [["application", 3]]);
  await view.button("Hide").onclick();
  await view.button("Hidden").onclick();
  assert.equal(view.button("Prepare application"), undefined);
  await view.button("Show again").onclick();
  assert.equal(status, "new");
  await view.button("New").onclick();
  assert.ok(view.button("Backend engineer"));
});

test("shows the company job board that supplied each scheduled vacancy", async t => {
  const vacancies = ["greenhouse", "lever", "ashby"].map((provider, index) => ({
    ...materialized, provider, card: {...materialized.card, id: index + 1},
  }));
  const view = await setup(t, () => ({linkedin: [], vacancies}));
  for (const brand of ["Greenhouse", "Lever", "Ashby"]) {
    assert.ok(view.find(node => node.textContent === `Studio · ${brand}`));
  }
});

test("keeps failed LinkedIn input and waits for local app refresh before exposing the saved card", async t => {
  const refreshed = deferred();
  const startedRefresh = deferred();
  let fail = true, saved = false;
  const view = await setup(t, (command, args) => {
    if (command === "vacancy_inbox_list") return saved
      ? {linkedin: [], vacancies: [materialized]}
      : {linkedin: [posting], vacancies: []};
    assert.equal(command, "vacancy_inbox_paste_linkedin");
    assert.deepEqual(args, {url: link, description: "We maintain delivery pipelines."});
    if (fail) throw new Error("Could not save fixture");
    saved = true;
  }, () => { startedRefresh.resolve(); return refreshed.promise; });
  assert.ok(view.find(node => node.textContent === "Description needed"));
  view.input().value = "We maintain delivery pipelines.";
  view.input().oninput();
  const submit = () => view.form().onsubmit({preventDefault() {}});
  await submit();
  assert.equal(view.input().value, "We maintain delivery pipelines.");
  assert.ok(view.find(node => node.textContent === "Could not save fixture"));
  assert.equal(view.button("Refresh").disabled, false);

  fail = false;
  const request = submit();
  await startedRefresh.promise;
  assert.equal(view.button("Prepare application"), undefined);
  assert.equal(view.button("Refresh").disabled, true);
  assert.equal(view.button("Hidden").disabled, true);
  refreshed.resolve();
  await request;
  assert.equal(view.button("Refresh").disabled, false);
  view.button("Prepare application").onclick();
  assert.deepEqual(view.opened, [["application", 3]]);
});

test("historic saved LinkedIn vacancies can repair description in place and report refresh failure after save", async t => {
  const sameVacancy = {...materialized, provider: "linkedin", linkedinUrl: link, card: {...materialized.card, description: ""}};
  let saved = false;
  const view = await setup(t, (command, args) => {
    if (command === "vacancy_inbox_list") return {linkedin: [], vacancies: [sameVacancy]};
    assert.equal(command, "vacancy_inbox_paste_linkedin");
    assert.equal(args.url, link);
    saved = true;
  }, () => { throw new Error("Fixture refresh failed"); });
  assert.ok(view.button("Backend engineer"));
  assert.ok(view.find(node => node.textContent === "Description needed"));
  view.input().value = "Maintain the old release setup.";
  view.input().oninput();
  await view.form().onsubmit({preventDefault() {}});
  assert.equal(saved, true);
  assert.equal(view.input(), undefined);
  assert.ok(view.find(node => node.textContent === "Vacancy saved."));
  assert.ok(view.find(node => node.textContent?.includes("Fixture refresh failed")));
  view.button("Backend engineer").onclick();
  assert.deepEqual(view.opened, [["vacancy", 3]]);
});

test("a rejected triage action preserves the rendered card and its error", async t => {
  const response = deferred();
  const view = await setup(t, command => command === "vacancy_inbox_list"
    ? {linkedin: [], vacancies: [{...materialized}]}
    : response.promise);
  const request = view.button("Hide").onclick();
  assert.equal(view.button("Favorites").disabled, true);
  await view.button("Favorites").onclick();
  response.reject(new Error("Fixture mutation failed"));
  await request;
  assert.equal(view.button("Favorites").disabled, false);
  assert.ok(view.button("Backend engineer"));
  assert.ok(view.find(node => node.textContent === "Fixture mutation failed"));
});

test("requests one page, fills gaps without rebuilding other cards and clamps the final page", async t => {
  const vacancies = Array.from({length: 22}, (_, id) => ({
    ...materialized, card: {...materialized.card, id, title: "Job " + id},
  }));
  const view = await setup(t, (command, args) => {
    if (command === "vacancy_inbox_list") return {linkedin: [], vacancies};
    assert.equal(command, "vacancy_inbox_set_status");
    vacancies[args.id].status = args.status;
  });
  assert.deepEqual(view.invoked, [["vacancy_inbox_list", {status: "new", offset: 0}]]);
  assert.ok(view.button("New · 22"));
  const other = view.button("Job 1");
  assert.equal(view.button("Job 20"), undefined);
  await view.button("Favorite").onclick();
  assert.equal(view.button("Job 1"), other);
  assert.equal(view.button("Job 0"), undefined);
  assert.ok(view.button("Job 20"));
  assert.ok(view.button("Favorites · 1"));
  await view.button("Next").onclick();
  assert.deepEqual(view.invoked.at(-1), ["vacancy_inbox_list", {status: "new", offset: 20}]);
  assert.ok(view.button("Job 21"));
  await view.button("Hide").onclick();
  assert.ok(view.button("Job 1"));
  assert.equal(view.button("Next").disabled, true);
  assert.ok(view.button("New · 20"));
  await view.button("Hidden").onclick();
  assert.deepEqual(view.invoked.at(-1), ["vacancy_inbox_list", {status: "hidden", offset: 0}]);
  assert.ok(view.button("Job 21"));
  await view.button("Show again").onclick();
  assert.equal(view.invoked.at(-1)[0], "vacancy_inbox_set_status");
  assert.ok(view.button("Hidden · 0"));
});

test("keeps pending LinkedIn drafts and previous page after a failed page request", async t => {
  const vacancies = Array.from({length: 20}, (_, id) => ({
    ...materialized, card: {...materialized.card, id, title: "Job " + id},
  }));
  let fail = true;
  const view = await setup(t, (command, args) => {
    if (fail && args.offset) throw new Error("Page unavailable");
    return {linkedin: [posting], vacancies};
  });
  view.input().value = "Unsaved draft";
  view.input().oninput();
  await view.button("Next").onclick();
  assert.ok(view.find(node => node.textContent === "Page unavailable"));
  assert.equal(view.input().value, "Unsaved draft");
  assert.equal(view.button("Next").disabled, false);
  fail = false;
  await view.button("Next").onclick();
  assert.ok(view.button("Job 19"));
  assert.equal(view.input(), undefined);
  await view.button("Previous").onclick();
  assert.equal(view.input().value, "Unsaved draft");
});

test("coalesces scheduled refreshes arriving while the last visible card is being triaged", async t => {
  const write = deferred();
  let vacancies = [materialized];
  const view = await setup(t, command => command === "vacancy_inbox_list"
    ? {linkedin: [], vacancies}
    : write.promise);
  const hide = view.button("Hide").onclick();
  vacancies = [{...materialized, status: "hidden"},
    {...materialized, card: {...materialized.card, id: 9, title: "Scheduled import"}}];
  view.refresh();
  view.refresh();
  write.resolve();
  await hide;
  assert.ok(view.button("Scheduled import"));
  assert.ok(view.button("Hidden · 1"));
  assert.equal(view.invoked.filter(([command]) => command === "vacancy_inbox_list").length, 2);
});

test("opening LinkedIn in the connected browser keeps the inbox draft and ordinary link", async t => {
  const ui = await setup(t, command => command === "vacancy_inbox_list"
    ? {linkedin: [posting], vacancies: []} : {connected: true});
  ui.input().value = "Partial description";
  ui.input().oninput();
  assert.equal(ui.find(node => node.tag === "a").href, link);
  await ui.button("Open in LinkedIn").onclick();
  assert.deepEqual(ui.invoked.slice(1), [["linkedin_browser_open", {input: link}]]);
  assert.equal(ui.input().value, "Partial description");
});
