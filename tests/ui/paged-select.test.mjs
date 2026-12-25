import test from "node:test";
import assert from "node:assert/strict";
import {dropdownOptions, focusSelect, setSelectDisabled, setSelectOptions, setSelectValue} from "../../desktop/components/paged-select.mjs";
import {resumeCatalog} from "../../desktop/components/application-fields.mjs";

class Element extends EventTarget {
  constructor(tag) { super(); this.tag = tag; }
  attributes = {};
  children = [];
  style = {};
  classList = {toggle() {}};
  clientHeight = 240;
  scrollTop = 0;
  value = "";
  getAttribute(key) { return this.attributes[key]; }
  setAttribute(key, value) { this.attributes[key] = value; }
  removeAttribute(key) { delete this.attributes[key]; }
  getBoundingClientRect() { return {left:12, top:20, bottom:60, width:180}; }
  append(...nodes) { this.children.push(...nodes); }
  before(node) { this.sibling = node; node.remove = () => { delete this.sibling; }; }
  replaceChildren(...nodes) { this.children = nodes; }
  select() {}
  focus() { document.activeElement = this; }
}

function fixture(t) {
  globalThis.document = {createElement: tag => new Element(tag)};
  globalThis.window = {innerHeight:768, innerWidth:1024};
  t.after(() => { delete globalThis.document; delete globalThis.window; });
  const select = new Element("select");
  select.required = true;
  select.setAttribute("aria-describedby", "hint");
  const entries = [["", "Choose"], ...Array.from({length:10_000}, (_, i) => [i+1, "Entry " + (i+1)])];
  const changes = [];
  select.addEventListener("change", () => changes.push(select.value));
  const input = setSelectOptions(select, entries, {lang:"en", label:"Entry", value:8217});
  const popup = select.sibling.children[1];
  const rows = () => popup.children[0].children;
  const key = name => input.onkeydown({key:name, preventDefault() {}, stopPropagation() {}});
  return {select, entries, input, changes, popup, rows, key};
}

test("large controls keep only the selected option and render a bounded window around a distant selection", t => {
  const {select, input, changes, popup, rows} = fixture(t);
  assert.equal(input.value, "Entry 8217");
  assert.equal(input.getAttribute("aria-describedby"), "hint");
  assert.equal(input.required, true);
  assert.equal(select.required, false);
  assert.equal(select.children.length, 1);
  assert.equal(rows().length, 0);
  input.onclick();
  assert.equal(rows().length, 20);
  assert.equal(rows().find(row => row.getAttribute("aria-selected") === "true").textContent, "Entry 8217");
  popup.scrollTop = 9999 * 36;
  popup.onscroll();
  assert.equal(rows().length, 20);
  const last = rows().at(-1);
  assert.equal(last.textContent, "Entry 10000");
  assert.equal(last.getAttribute("aria-posinset"), "10001");
  last.onclick({preventDefault() {}});
  assert.equal(select.value, "10000");
  assert.deepEqual(changes, ["10000"]);
  assert.equal(rows().length, 0);
});

test("search, keyboard navigation, cancellation and programmatic resets keep one form value", t => {
  const {select, input, changes, rows, key} = fixture(t);
  input.value = "ＥＮＴＲＹ   7821";
  input.oninput();
  assert.equal(rows().length, 1);
  assert.equal(rows()[0].id, input.getAttribute("aria-activedescendant"));
  key("Escape");
  assert.equal(input.value, "Entry 8217");
  assert.deepEqual(changes, []);
  input.value = "nothing";
  input.oninput();
  assert.equal(rows()[0].textContent, "No matches");
  key("Enter");
  assert.deepEqual(changes, []);
  input.onblur();
  key("ArrowDown");
  key("End");
  key("ArrowUp");
  key("Enter");
  assert.deepEqual(changes, ["9999"]);
  setSelectValue(select, "");
  assert.equal(input.value, "");
  assert.equal(input.placeholder, "Choose");
  setSelectDisabled(select, true);
  assert.equal(select.disabled, true);
  assert.equal(input.disabled, true);
  setSelectDisabled(select, false);
  focusSelect(select);
  assert.equal(document.activeElement, input);
  const short = setSelectOptions(select, [["", "Choose"], [3, "Three"]], {value:3});
  assert.equal(short.getAttribute("role"), "combobox");
  assert.equal(select.hidden, true);
  assert.equal(short.required, true);
  assert.equal(select.value, "3");
  assert.equal(select.children.length, 2);
  assert.equal(document.activeElement, short);
});

test("manual scrolling clears an off-screen match before Enter and restarts arrows inside the viewport", t => {
  const {input, popup, key, changes, rows} = fixture(t);
  input.value = "Entry";
  input.oninput();
  assert.equal(input.getAttribute("aria-activedescendant"), rows()[0].id);
  popup.scrollTop = 500 * 36;
  popup.onscroll();
  assert.equal(input.getAttribute("aria-activedescendant"), undefined);
  key("Enter");
  assert.deepEqual(changes, []);
  key("ArrowDown");
  const selected = rows().find(row => row.id === input.getAttribute("aria-activedescendant"));
  assert.equal(selected.textContent, "Entry 501");
  key("Enter");
  assert.deepEqual(changes, ["501"]);
});

test("draft search text never reaches parent forms as a committed change", t => {
  const {input, changes, key} = fixture(t);
  const stopped = [];
  input.value = "Entry 299";
  input.oninput({stopPropagation() { stopped.push("input"); }});
  input.onchange({stopPropagation() { stopped.push("change"); }});
  key("Escape");
  assert.deepEqual(stopped, ["input", "change"]);
  assert.deepEqual(changes, []);
});

test("résumé options fetch one cursor page near the bottom, keep a saved ID and retry failures without changing it", async t => {
  fixture(t);
  const calls = [];
  const items = max => Array.from({length:20}, (_, i) => ({id:max - i, title:"Version " + (max - i)}));
  const catalog = await resumeCatalog(async (command, args) => {
    assert.equal(command, "resume_options");
    calls.push(args);
    if (args.before == null) return {items:items(39).slice(0,19), more:true, selected:{id:7, title:"Version 7"}};
    if (calls.length === 2) throw Error("offline");
    return {items:items(20), more:false, selected:null};
  }, 7);
  const select = catalog.field(new Element("form"), "Résumé", ["", "Select"], {value:7, lang:"en"});
  const [input, popup] = select.sibling.children;
  const [list, status] = popup.children;
  assert.equal(input.value, "#7 · Version 7");
  input.onclick();
  assert.deepEqual(calls, [{before:null, query:"", selectedId:7}]);
  popup.scrollHeight = 21 * 36;
  popup.scrollTop = popup.scrollHeight - popup.clientHeight;
  await popup.onscroll();
  assert.match(status.textContent, /retry/);
  assert.equal(select.value, "7");
  await input.onkeydown({key:"Enter",preventDefault() {}});
  assert.equal(status.textContent, "");
  assert.deepEqual(calls.slice(1), Array(2).fill({before:21, query:"", selectedId:null}));
  popup.scrollTop = 40 * 36 - popup.clientHeight;
  popup.onscroll();
  assert.equal(list.children.at(-1).textContent, "#1 · Version 1");
  assert.equal(list.children.at(-1).getAttribute("aria-setsize"), "40");
  list.children.at(-1).onclick({preventDefault() {}});
  assert.equal(select.value, "1");
  const recreated = catalog.field(new Element("form"), "Résumé", ["0", "Profile"], {value:1, lang:"en"});
  assert.equal(recreated.sibling.children[0].value, "#1 · Version 1");
  assert.equal(calls.length, 3);
});

test("résumé searches restart from the newest version and discard a late result from a previous term", async t => {
  fixture(t);
  let resolveOld, notifyStart;
  const started = new Promise(resolve => { notifyStart = resolve; });
  const calls = [];
  const catalog = await resumeCatalog(async (_, args) => {
    calls.push(args);
    if (!args.query) return {items:[{id:100, title:"Latest"}], more:true};
    if (args.query === "Data") return new Promise(resolve => { resolveOld = resolve; notifyStart(); });
    return {items:[{id:17, title:"Data analyst"}], more:false};
  });
  const select = catalog.field(new Element("form"), "Résumé", ["", "Select"], {value:100, lang:"en"});
  const [input, popup] = select.sibling.children;
  input.value = "Data";
  const older = input.oninput();
  await started;
  input.value = "Data analyst ";
  await input.oninput();
  resolveOld({items:[{id:78,title:"Data engineer"}], more:false});
  await older;
  assert.deepEqual(calls.at(-1), {before:null, query:"Data analyst", selectedId:null});
  assert.equal(popup.children[0].children[0].textContent, "#17 · Data analyst");
  assert.equal(select.value, "100");
  input.onkeydown({key:"Enter", preventDefault() {}});
  assert.equal(select.value, "17");
});

test("short remote pages can be continued without typing or scrolling", async t => {
  const {select} = fixture(t);
  const source = {before:"next", readOnly:true, async load(query, before) {
    assert.equal(query, "");
    assert.equal(before, "next");
    return {entries:[["b", "Second"]], more:false};
  }};
  const input = setSelectOptions(select, [["a", "First"]], {source, lang:"en"});
  assert.equal(input.readOnly, true);
  input.onclick();
  const [list, status] = select.sibling.children[1].children;
  assert.equal(status.textContent, "Show more");
  await status.onclick({preventDefault() {}});
  assert.equal(status.textContent, "");
  assert.equal(list.children[1].textContent, "Second");
});

test("a duplicate-only page at the bottom still offers the next cursor", async t => {
  const {select, entries} = fixture(t);
  const initial = entries.slice(1, 21);
  const source = {before:"20", readOnly:true, async load(query, before) {
    return before === "20" ? {entries:initial, before:"40", more:true}
      : {entries:[["41", "Last"]], more:false};
  }};
  const input = setSelectOptions(select, initial, {source, lang:"en"});
  input.onclick();
  const popup = select.sibling.children[1];
  const [list, status] = popup.children;
  popup.scrollHeight = 20 * 36;
  popup.scrollTop = popup.scrollHeight - popup.clientHeight;
  await popup.onscroll();
  assert.equal(status.textContent, "Show more");
  await status.onclick({preventDefault() {}});
  assert.equal(list.children.at(-1).textContent, "Last");
  assert.equal(status.textContent, "");
});

test("short lists use the themed popup and skip disabled entries", t => {
  const {select, changes} = fixture(t);
  select.sibling.children[0].required = false;
  const input = setSelectOptions(select, [["a", "A"], ["b", "B", true], ["c", "C", false, "en"]]);
  const key = key => input.onkeydown({key, preventDefault() {}, stopPropagation() {}});
  assert.ok(input.readOnly && select.hidden);
  key(" ");
  const rows = select.sibling.children[1].children[0].children;
  assert.equal(rows.length, 3);
  assert.equal(rows[2].lang, "en");
  key("ArrowDown");
  key("Enter");
  assert.equal(input.value, "C");
  assert.deepEqual(changes, ["c"]);
});

test("a project can set a workplace outside the initial options and restore the original list", t => {
  const {select} = fixture(t);
  const input = setSelectOptions(select, [["", "Choose"], ["1", "Local"]]);
  setSelectValue(select, "87", "Saved workplace");
  assert.equal(input.value, "Saved workplace");
  assert.deepEqual(select.children.map(o => o.value), ["87"]);
  setSelectValue(select, "1");
  assert.equal(input.value, "Local");
  assert.deepEqual(select.children.map(o => o.value), ["", "1"]);
});

test("vacancies fetch 20 at a time on scroll and keep the chosen label on reopen", async t => {
  const {select} = fixture(t);
  const calls = [];
  const catalog = await dropdownOptions(async (command, args) => {
    assert.equal(command, "dropdown_options");
    calls.push(args);
    const start = Number(args.before);
    const items = Array.from({length: Math.min(20, 43 - start)}, (_, i) =>
      ({value: String(start+i+1), label: "Job " + (start+i+1)}));
    return {items, more: start < 40, before: String(start + items.length)};
  }, "vacancy", "en");
  const input = setSelectOptions(select, catalog.entries, {source:catalog.source, label:"Vacancy"});
  input.onclick();
  const popup = select.sibling.children[1];
  const rows = () => popup.children[0].children;
  assert.equal(calls.length, 1);
  for (const size of [20, 40, 43]) {
    popup.scrollHeight = 36 * size;
    popup.scrollTop = popup.scrollHeight - popup.clientHeight;
    await popup.onscroll();
    assert.equal(rows().length, 20);
  }
  assert.deepEqual(calls.map(call => call.before), [null, "20", "40"]);
  rows().at(-1).onclick({preventDefault() {}});
  assert.equal(select.value, "43");
  input.onclick();
  assert.equal(rows()[0].textContent, "Job 43");
  assert.equal(rows().length, 20);
});
