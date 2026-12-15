import assert from "node:assert/strict";
import test from "node:test";
import {renderPreparedApplications} from "../../desktop/components/prepared-applications.mjs";

function job(id, score, title, url = "https://jobs.example/apply") {
  return {id, score, title, company: "Example", url, skills: ["Rust"], matchedSkills: ["Rust"], coveredSkills: 1};
}

function fixture(t, handle, initialId) {
  const all = element => [element, ...element.children.flatMap(all)];
  class Element {
    children = [];
    attrs = {};
    constructor(tag) { this.tag = tag; }
    append(...nodes) { this.children.push(...nodes); }
    replaceChildren(...nodes) { this.children = nodes; }
    setAttribute(key, val) { this.attrs[key] = val; }
    querySelector(selector) {
      if (selector === "[role=alert]") return all(this).find(item => item.attrs.role === "alert");
      return all(this).find(item => item.tag === selector);
    }
    focus() {}
  }
  const previous = globalThis.document;
  t.after(() => {globalThis.document = previous;});
  globalThis.document = {createElement: tag => new Element(tag)};
  const content = new Element("main");
  const calls = [];
  const data = {revision: "collection-a", cards: [job(4, null, "Unknown"), job(2, 73, "Backend"), job(1, 91, "Platform")]};
  const context = {lang: "en", toolbar: new Element("header"), content, initialId, isCurrent: () => true,
    afterApplied: id => calls.push(["after", id]),
    async invoke(cmd, args) {
      calls.push([cmd, args]);
      if (cmd === "prepared_candidates") {
        if (data.error) throw data.error;
        const ranked = data.cards.toSorted((a, b) => (b.score ?? -1) - (a.score ?? -1) ||
          b.coveredSkills - a.coveredSkills || b.id - a.id);
        const index = ranked.findIndex(row => row.id === args.focusId);
        const offset = Math.floor((index >= 0 ? index : Math.min(args.offset, Math.max(0, ranked.length - 1))) / 20) * 20;
        return {revision: data.revision, cards: structuredClone(ranked.slice(offset, offset + 20)), total: ranked.length, offset};
      }
      if (cmd === "prepared_apply") {
        const result = await handle?.(cmd, args);
        data.cards = data.cards.filter(card => card.id !== args.id);
        return result;
      }
      if (cmd === "get_profile") return {name: "Alex", summary: "Engineer", skills: ["Rust"]};
      if (cmd === "library") return {cases: [
        {id: 10, title: "Rust services", action: "Rebuilt", result: "Reduced memory use", skills: ["Rust"]},
        {id: 11, title: "Other skill", action: "Other work", result: "Unrelated data", skills: ["Swift"]},
      ]};
      if (cmd === "resume_options") return {items:[{id:8,title:"General résumé"}, {id:9,title:"Other résumé"}], more:false, selected:null};
      if (cmd === "resume_version" && args.id === 8) return {id: 8, body: "General résumé", sources: []};
      return handle?.(cmd, args);
    }};
  return {context, calls, data, find: name => all(content).find(item => item.textContent === name),
    byTag: tag => all(content).filter(item => item.tag === tag)};
}

test("prepared applications rank by fit and tailor both documents from matching experience", async t => {
  const ui = fixture(t);
  await renderPreparedApplications(ui.context);
  assert.deepEqual(ui.byTag("strong").map(item => item.textContent), ["Platform", "Backend", "Unknown"]);
  const [letter, resume] = ui.byTag("textarea");
  for (const editor of [letter, resume]) {
    assert.match(editor.value, /Platform/);
    assert.match(editor.value, /Reduced memory use/);
    assert.doesNotMatch(editor.value, /Unrelated data/);
  }
  assert.match(resume.value, /General résumé/);
  resume.value = "Edited CV";
  resume.oninput();
  const selector = ui.byTag("select")[0];
  selector.value = "0";
  selector.onchange();
  assert.match(ui.byTag("textarea")[1].value, /Alex/);
  const current = ui.byTag("select")[0];
  current.value = "8";
  current.onchange();
  assert.equal(ui.byTag("textarea")[1].value, "Edited CV");
});

test("reading controls are specific to each prepared document and follow blank edits", async t => {
  const ui = fixture(t);
  await renderPreparedApplications(ui.context);
  const [letter, resume] = ui.byTag("textarea");
  const read = title => ui.byTag("button").find(node => node.attrs["aria-label"] === `Read · ${title}`);
  for (const [input, title] of [[letter, "Cover letter"], [resume, "Résumé"]]) {
    assert.equal(read(title).type, "button");
    assert.equal(read(title).disabled, false);
    input.value = " \n ";
    input.oninput();
    assert.equal(read(title).disabled, true);
    input.value = "Just edited";
    input.oninput();
    assert.equal(read(title).disabled, false);
  }
  assert.equal(ui.calls.some(([name]) => name === "prepared_apply" || name === "prepared_export"), false);
});

test("a single application keeps the exact edited text and leaves both documents available after browser handoff", async t => {
  const ui = fixture(t, () => true, 2);
  await renderPreparedApplications(ui.context);
  assert.equal(ui.byTag("h2").at(-1).textContent, "Backend");
  const [letter, resume] = ui.byTag("textarea");
  letter.value = "My edited letter";
  letter.oninput();
  await ui.find("Save DOCX").onclick();
  assert.deepEqual(ui.calls.at(-1), ["prepared_export", {kind: "letter", body: letter.value}]);
  const apply = ui.find("Apply");
  await Promise.all([apply.onclick(), apply.onclick()]);
  const sent = ui.calls.filter(([cmd]) => cmd === "prepared_apply");
  assert.equal(sent.length, 1);
  assert.equal(sent[0][1].resume, resume.value);
  assert.equal(sent[0][1].letter, letter.value);
  assert.equal(sent[0][1].revision, ui.data.revision);
  assert.equal(sent[0][1].id, 2);
  assert.deepEqual(sent[0][1].sources, {caseIds: [10], letterCaseIds: [10]});
  assert.deepEqual(ui.calls.at(-1), ["after", 2]);
  assert(ui.byTag("textarea").every(editor => editor.readOnly));
  assert.equal(ui.find("Apply"), undefined);
  assert.deepEqual(ui.byTag("strong").map(item => item.textContent), ["Platform", "Unknown"]);
});

test("a failed launch preserves edits, background updates remove auto-applied jobs and links are required", async t => {
  const ui = fixture(t, () => { throw new Error("Ошибка / Could not open"); });
  const refresh = await renderPreparedApplications(ui.context);
  const letter = ui.byTag("textarea")[0];
  letter.value = "Custom";
  letter.oninput();
  await ui.find("Apply").onclick();
  assert(ui.find("Could not open"));
  assert.equal(ui.find("Apply").disabled, false);
  ui.data.cards.push(job(5, 98, "Better match", ""));
  await refresh();
  assert.equal(ui.byTag("textarea")[0].value, "Custom");
  ui.data.cards = ui.data.cards.filter(item => item.id !== 1);
  await refresh();
  assert.equal(ui.find("Apply"), undefined);
  assert(ui.find("The selected job changed or is no longer available."));
  await ui.byTag("button").find(item => item.attrs["aria-pressed"] === "false").onclick();
  assert.equal(ui.byTag("h2").at(-1).textContent, "Better match");
  assert.equal(ui.find("Apply"), undefined);
  ui.data.cards = [];
  await refresh();
  assert(ui.find("No new jobs to apply to"));
  assert.equal(ui.byTag("textarea").length, 0);
});

test("a stale deep link cannot substitute a different employer", async t => {
  const ui = fixture(t, undefined, 99);
  const refresh = await renderPreparedApplications(ui.context);
  await refresh();
  assert.equal(ui.find("Apply"), undefined);
  assert(ui.find("The selected job changed or is no longer available."));
});


test("only the selected résumé loads, and a late version cannot replace the new draft", async t => {
  let finish;
  const ui = fixture(t, cmd => {
    assert.equal(cmd, "resume_version");
    return new Promise(resolve => { finish = resolve; });
  });
  await renderPreparedApplications(ui.context);
  assert.deepEqual(ui.calls.filter(([cmd]) => cmd === "resume_version"), [["resume_version", {id: 8}]]);
  const source = ui.byTag("select")[0];
  source.value = "9";
  const loading = source.onchange();
  assert.equal(ui.find("Apply"), undefined);
  const pending = ui.byTag("select")[0];
  pending.value = "0";
  await pending.onchange();
  const editor = ui.byTag("textarea")[1];
  editor.value = "Keep my edits";
  editor.oninput();
  finish({id: 9, body: "Late text", sources: []});
  await loading;
  assert.equal(ui.byTag("textarea")[1].value, "Keep my edits");
  assert.equal(ui.byTag("select")[0].value, "0");
});

test("failed résumé reads leave the picker available and retry the chosen version", async t => {
  let retries = 0;
  const ui = fixture(t, (cmd, args) => {
    assert.equal(cmd, "resume_version");
    assert.equal(args.id, 9);
    if (!retries++) throw Error("Missing résumé");
    return {id: 9, body: "Second résumé", sources: []};
  });
  await renderPreparedApplications(ui.context);
  const source = ui.byTag("select")[0];
  source.value = "9";
  await source.onchange();
  assert.ok(ui.find("Missing résumé"));
  assert.equal(ui.find("Apply"), undefined);
  await ui.find("Retry").onclick();
  assert.match(ui.byTag("textarea")[1].value, /Second résumé/);
});

test("shortlist requests only the selected page, preserves drafts and follows the active vacancy across ranking changes", async t => {
  const ui = fixture(t, undefined, 3);
  ui.data.cards = Array.from({length: 44}, (_, id) => job(id + 1, 75, "Job " + (id + 1)));
  const reload = await renderPreparedApplications(ui.context);
  const requests = () => ui.calls.filter(([name]) => name === "prepared_candidates").map(([, args]) => args);
  assert.deepEqual(requests(), [{offset: 0, initialId: 3, focusId: 3}]);
  assert.ok(ui.find("Page 3 of 3"));
  assert.equal(ui.byTag("strong").length, 4);
  const letter = ui.byTag("textarea")[0];
  letter.value = "Preserve this letter";
  letter.oninput();
  await ui.find("Previous").onclick();
  assert.deepEqual(requests().at(-1), {offset: 20, focusId: null, initialId: 3});
  assert.equal(ui.byTag("strong").length, 20);
  assert.equal(ui.byTag("h2").at(-1).textContent, "Job 24");
  ui.data.error = new Error("Page unavailable");
  await ui.find("Next").onclick();
  assert.ok(ui.find("Page 2 of 3"));
  assert.ok(ui.find("Page unavailable"));
  ui.data.error = null;
  await ui.find("Next").onclick();
  const title = ui.find("Job 3");
  await ui.byTag("button").find(item => item.children[0]?.children.includes(title)).onclick();
  assert.equal(ui.byTag("textarea")[0].value, "Preserve this letter");
  ui.data.cards = ui.data.cards.filter(row => row.id <= 25);
  await reload();
  assert.deepEqual(requests().at(-1), {offset: 40, focusId: 3, initialId: 3});
  assert.ok(ui.find("Page 2 of 2"));
  assert.equal(ui.byTag("textarea")[0].value, "Preserve this letter");
  ui.data.revision = "restored";
  await reload();
  assert.equal(ui.find("Apply"), undefined);
  assert.equal(ui.byTag("textarea").length, 0);
});

test("applying on the last page returns to the preceding page and keeps the submitted documents visible", async t => {
  const ui = fixture(t, () => true, 1);
  ui.data.cards = Array.from({length: 21}, (_, id) => job(id + 1, 50, "Job " + (id + 1)));
  await renderPreparedApplications(ui.context);
  assert.ok(ui.find("Page 2 of 2"));
  await ui.find("Apply").onclick();
  assert.equal(ui.byTag("strong").length, 20);
  assert.equal(ui.byTag("h2").at(-1).textContent, "Job 1");
  assert.ok(ui.byTag("textarea").every(editor => editor.readOnly));
  assert.equal(ui.find("Apply"), undefined);
});

test("a scheduled import during a page change refreshes the new page and keeps its active draft", async t => {
  const ui = fixture(t);
  ui.data.cards = Array.from({length: 25}, (_, id) => job(id + 1, 75, "Job " + (id + 1)));
  const refresh = await renderPreparedApplications(ui.context);
  const change = ui.find("Next").onclick();
  ui.data.cards.push(job(26, 40, "Just imported"));
  await refresh();
  await change;
  assert.ok(ui.find("Just imported"));
  assert.equal(ui.byTag("h2").at(-1).textContent, "Job 5");
});
