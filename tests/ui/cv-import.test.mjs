import assert from "node:assert/strict";
import test from "node:test";
import {openCvImport} from "../../desktop/components/cv-import.mjs";
import {createChatModel} from "../../desktop/components/chat-model.mjs";
import {createExperienceChat} from "../../desktop/components/experience-ai.mjs";

class Element {
  children = [];
  attributes = {};
  style = {};
  value = "";
  constructor(tag) { this.tag = tag; }
  append(...nodes) {
    for (const child of nodes) child.parent = this;
    this.children.push(...nodes);
  }
  replaceChildren(...nodes) { this.children = []; this.append(...nodes); }
  setAttribute(key, value) { this.attributes[key] = value; }
  focus() { this.focused = true; }
  get valueAsNumber() { return Number(this.value); }
  get validity() { return {valid:!this.required || Boolean(this.value)}; }
  reportValidity() { return this.validity.valid; }
  showModal() { this.open = true; }
  close() { this.open = false; this.onclose?.(); }
  remove() { this.parent.children = this.parent.children.filter(child => child !== this); }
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

function experienceScreen(t, respond, beforeChatSave, matched = {workplaces:{}, projects:{}, choices:[]}, resolveSavedQuestion, preferences) {
  const documentBefore = globalThis.document;
  globalThis.document = {createElement: tag => new Element(tag)};
  t.after(() => { globalThis.document = documentBefore; });
  const stored = new Map();
  let nextId = 1;
  const list = () => Array.from(stored, ([id, {chat}]) => ({id, title:chat.source})).reverse();
  function persist(id, chat, revision) {
    if (stored.get(id)?.revision !== revision) throw new Error("Chat changed. Reopen the conversation.");
    stored.delete(id);
    stored.set(id, {chat, revision:(revision ?? 0) + 1});
    return {id, revision:stored.get(id).revision, chats:list()};
  }
  function open() {
    const calls = [], opened = [], replies = [];
    const chat = createExperienceChat({
      getAiPreferences: () => preferences ?? {provider:"ollama", models:{ollama:"test-model"}},
      async invoke(command, args) {
        calls.push([command, args]);
        if (command === "experience_chat_list") return list();
        if (command === "experience_chat_get") return stored.get(args.id);
        if (command === "experience_chat_matches") return matched;
        if (command === "experience_chat_options") return matched.options?.(args) ?? {
          items:matched.choices.filter(item => item.kind === args.kind), more:false, before:null,
        };
        if (command === "experience_chat_resolve_saved_question") {
          const chat = resolveSavedQuestion?.(stored.get(args.id).chat);
          return chat ? {...persist(args.id, chat, args.revision), chat} : null;
        }
        if (command === "experience_chat_save") {
          await beforeChatSave?.();
          return persist(args.id ?? nextId++, args.chat, args.revision);
        }
        if (command === "experience_chat_apply") {
          const {added, existing = 0} = await respond(command, args);
          const chat = {...stored.get(args.id).chat, draft:null, saved:{tab:args.tab, added, existing}};
          return {...persist(args.id, chat, args.revision), chat};
        }
        return respond(command, args);
      },
      openExperience: tab => opened.push(tab),
      onReply: reply => replies.push(reply),
    });
    const ready = chat.activate("en");
    const {element} = chat;
    const find = text => [...element.walk()].find(node => node.tag !== "option" && node.textContent === text);
    const form = [...element.walk()].find(node => node.tag === "form");
    const input = form.children[0];
    const mode = [...element.walk()].find(node => node.attributes["aria-label"] === "Chat mode");
    const model = [...element.walk()].find(node => node.attributes["aria-label"] === "Chat model" && !node.hidden);
    const profile = [...element.walk()].find(node => node.type === "checkbox");
    if (!preferences) chat.startWith("");
    const history = [...element.walk()].find(node => node.attributes["aria-label"] === "Chat history");
    const edit = value => { input.value = value; input.oninput(); };
    const submit = () => form.onsubmit({preventDefault() {}});
    const choose = value => { history.value = String(value); return history.onchange(); };
    return {element, activate:chat.activate, startWith:chat.startWith, openChat:chat.openChat, find, input, edit,
      submit, mode, model, profile, history, choose, calls, opened, replies, ready, reopen:open};
  }
  return open();
}

test("prefills a new experience chat and only replaces an existing draft after confirmation", async t => {
  const view = experienceScreen(t, () => { throw Error("Unexpected provider request"); });
  await view.ready;
  assert.equal(view.startWith("I want to record a Rust example.\n"), true);
  assert.equal(view.input.value, "I want to record a Rust example.\n");
  view.startWith("I want to record a SQL example.\n");
  assert.equal(view.input.value, "I want to record a Rust example.\n");
  view.find("Cancel").onclick();
  assert.equal(view.input.value, "I want to record a Rust example.\n");
  view.startWith("I want to record a SQL example.\n");
  await view.find("Continue").onclick();
  assert.equal(view.input.value, "I want to record a SQL example.\n");
  assert.deepEqual(view.calls, [["experience_chat_list", undefined]]);
});

test("experience chat reports a saved reply and protects unsent text when opening it", async t => {
  let release, writing;
  const saving = new Promise(resolve => { writing = resolve; });
  const view = experienceScreen(t, () => ({draft:{cases:[{key:"case-a", title:"An experience draft"}]}, questions:[]}),
    () => new Promise(resolve => { release = resolve; writing(); }));
  await view.ready;
  view.edit("My original experience");
  const pending = view.submit();
  await saving;
  assert.deepEqual(view.replies, []);
  release();
  await pending;
  assert.deepEqual(view.replies, [{id:1, failed:false, hasDraft:true}]);
  await view.find("New chat").onclick();
  view.edit("Another unsent experience description");
  assert.equal(view.openChat(1), true);
  assert.equal(view.input.value, "Another unsent experience description");
  assert.ok(!view.find("Continue").parent.hidden);
  await view.find("Continue").onclick();
  assert.ok(view.find("My original experience"));
  assert.equal(view.input.value, "");
});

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

test("continues the conversation, keeps an unsent answer on failure, and saves only reviewed experience", async t => {
  const question = "How did you measure the outcome?";
  let attempts = 0;
  const view = experienceScreen(t, (command, args) => {
    if (command === "experience_chat_apply") return {added:args.draft.cases.length};
    if (args.clarifications.length === 0) return {draft:{}, questions:["Which project was this?", question]};
    if (++attempts === 1) throw Error("Provider unavailable");
    return {draft:{profile:{name:"Ignored"}, cases:[{title:"Search latency", result:"20% faster"}]}, questions:[]};
  });
  assert.ok(view.find("AI chat"));
  assert.equal([...view.element.walk()].some(node => node.tag === "dialog"), false);
  await view.submit();
  assert.deepEqual(view.calls, [["experience_chat_list", undefined]]);
  view.edit("I improved search latency");
  await view.submit();
  assert.equal(view.input.value, "");
  assert.equal(view.find("Review draft").hidden, true);
  assert.ok(view.find("I improved search latency"));
  assert.ok(view.find("Which project was this?"));
  assert.equal(view.find(question), undefined);
  await view.find("Next question").onclick();
  assert.ok(view.find(question));
  view.edit("  p95 fell by 20%.  ");
  await view.submit();
  assert.ok(view.find("Provider unavailable"));
  assert.equal(view.input.value, "  p95 fell by 20%.  ");
  assert.equal(view.find("p95 fell by 20%."), undefined);
  await view.submit();
  assert.deepEqual(view.calls.filter(([command]) => command === "ai_draft_experience").slice(1), Array(2).fill(["ai_draft_experience", {
    provider:"ollama", model:"test-model", text:"I improved search latency", language:"en",
    clarifications:[{question, answer:"p95 fell by 20%."}],
  }]));
  assert.ok(view.find("p95 fell by 20%."));
  const save = view.find("Save selected");
  assert.equal(save.hidden, true);
  await view.find("Review draft").onclick();
  assert.equal(save.hidden, false);
  view.find("Outcome").children[0].value = "p95 latency fell by 20%.";
  await save.onclick();
  const [command, {id, revision, tab, draft:{cases, profile}}] = view.calls.at(-1);
  assert.equal(command, "experience_chat_apply");
  assert.equal(id, 1);
  assert.equal(revision, 3);
  assert.equal(tab, "cases");
  assert.deepEqual(profile, {});
  assert.equal(cases[0].result, "p95 latency fell by 20%.");
  assert.ok(view.find("Records added — 1."));
  view.find("Open experience").onclick();
  assert.deepEqual(view.opened, ["cases"]);
  const reopened = view.reopen();
  await reopened.ready;
  await reopened.choose(id);
  assert.ok(reopened.find("Records added — 1."));
  assert.equal(reopened.find("Save selected").hidden, true);
  assert.equal(reopened.find("Send").parent.hidden, true);
  reopened.find("Open experience").onclick();
  assert.deepEqual(reopened.opened, ["cases"]);
});

test("can review without answering and retains edits through screen changes and a failed save", async t => {
  let finish;
  const view = experienceScreen(t, command => {
    if (command === "experience_chat_apply") throw Error("Could not save");
    return new Promise(resolve => { finish = resolve; });
  });
  view.edit("I worked on Search");
  const pending = view.submit();
  assert.equal(view.input.value, "");
  assert.ok(view.find("I worked on Search"));
  await view.submit();
  assert.equal(view.calls.filter(([command]) => command === "ai_draft_experience").length, 1);
  assert.equal(view.find("Send").disabled, true);
  assert.ok(view.find("Waiting for the AI…"));
  finish({draft:{projects:[{key:"p1", title:"Search"}]}, questions:["How large was the team?"]});
  await pending;
  await view.activate("en");
  assert.ok(view.find("How large was the team?"));
  await view.find("Review draft").onclick();
  const title = view.find("Title").children[0];
  title.value = "Search project";
  [...view.element.walk()].find(node => node.attributes["aria-label"] === "Experience records").oninput();
  view.find("Back to chat").onclick();
  await view.find("Review draft").onclick();
  const save = view.find("Save selected");
  await save.onclick();
  assert.equal(view.calls.filter(([command]) => command === "experience_chat_apply").length, 1);
  assert.equal(title.value, "Search project");
  assert.equal(save.hidden, false);
  assert.equal(save.disabled, false);
  assert.ok(view.find("Could not save"));
  view.find("New chat").onclick();
  assert.ok(view.find("I worked on Search"));
  await view.find("Continue").onclick();
  assert.equal(view.find("I worked on Search"), undefined);
  assert.equal(view.find("Review draft").hidden, true);
});

const savedChoices = [
  {key:"saved:1", id:1, kind:"workplace", title:"Engineer", company:"Studio", startMonth:"2022-01", workplaceId:null},
  {key:"saved:2", id:2, kind:"workplace", title:"Lead", company:"Lab", startMonth:"", workplaceId:null},
  {key:"saved:3", id:3, kind:"project", title:"Search", company:"", startMonth:"", workplaceId:1},
  {key:"saved:4", id:4, kind:"project", title:"Search", company:"", startMonth:"", workplaceId:2},
];

function enablePagedElements(t) {
  class PagedElement extends Element {
    classList = {toggle() {}};
    clientHeight = 240;
    scrollHeight = 756;
    scrollTop = 0;
    getBoundingClientRect() { return {left:12, top:20, bottom:60, width:180}; }
    before(node) { this.sibling = node; node.remove = () => { delete this.sibling; }; }
    getAttribute(name) { return this.attributes[name]; }
    removeAttribute(name) { delete this.attributes[name]; }
    select() {}
    dispatchEvent(event) { this["on" + event.type]?.(event); }
  }
  const prior = globalThis.window;
  globalThis.window = {innerHeight:768, innerWidth:1024};
  t.after(() => { globalThis.window = prior; });
  document.createElement = tag => new PagedElement(tag);
}

test("chat links share their first pages, preserve draft results and remember only the chosen saved records", async t => {
  const matches = {workplaces:{}, projects:{}, choices:[], options({kind, before, query}) {
    if (query) return {items:[{...savedChoices[3], ownerKey:"saved:2", ownerLabel:"Lead · Lab", ownerCompany:"Lab"}],
      before:null, more:false};
    if (before) return {items:[savedChoices[0]], before:null, more:false};
    const items = Array.from({length:20}, (_, index) => ({
      kind, id:10 + index, key:"saved:" + (10 + index), title:"Other " + index,
    }));
    return {items, before:"29", more:true};
  }};
  const view = experienceScreen(t, command => command === "experience_chat_apply" ? {added:2}
    : {draft:{projects:[{key:"draft", title:"Search draft"}], cases:[{title:"Delivery"}]}, questions:[]}, undefined, matches);
  view.edit("I delivered a project");
  await view.submit();

  enablePagedElements(t);
  await view.find("Review draft").onclick();
  const options = () => view.calls.filter(([name]) => name === "experience_chat_options").map(([, args]) => args);
  assert.equal(options().length, 2);
  const workplace = [...view.element.walk()].filter(node => node.textContent === "Workplace").at(-1).children[0];
  const [employer, jobs] = workplace.sibling.children;
  employer.onclick();
  jobs.scrollTop = 600;
  await jobs.onscroll();
  assert.deepEqual(options().at(-1), {id:1, revision:1, kind:"workplace", query:"", before:"29"});
  jobs.children[0].children.at(-1).onclick({preventDefault() {}});
  assert.equal(workplace.value, "saved:1");

  const project = view.find("Project").children[0];
  const [search, projects] = project.sibling.children;
  async function chooseProject() {
    search.value = "search";
    await search.oninput();
    assert.deepEqual(options().at(-1), {id:1, revision:1, kind:"project", query:"search", before:null});
    const rows = projects.children[0].children;
    assert.deepEqual(rows.map(row => row.textContent), ["Search draft", "Search · Lab"]);
    rows[1].onclick({preventDefault() {}});
  }
  await chooseProject();
  assert.equal(workplace.disabled, true);
  assert.equal(employer.value, "Lead · Lab");
  assert.equal(workplace.value, "saved:2");
  search.onclick();
  projects.children[0].children[0].onclick({preventDefault() {}});
  assert.equal(employer.value, "Engineer · Studio · 2022-01");
  assert.equal(workplace.value, "saved:1");
  await chooseProject();
  await view.find("Save selected").onclick();
  const [name, args] = view.calls.at(-1);
  assert.equal(name, "experience_chat_apply");
  assert.deepEqual(args.matches.choices, [savedChoices[3]]);
  assert.equal(args.draft.cases[0].projectKey, "saved:4");
  assert.equal(args.draft.cases[0].workplaceKey, undefined);
});

test("a case-only chat offers saved experience and saves just the chosen project after reopening", async t => {
  const matches = {workplaces:{}, projects:{}, choices:savedChoices};
  const view = experienceScreen(t, command => command === "experience_chat_apply" ? {added:1}
    : {draft:{cases:[{title:"Deployments"}]}, questions:[]}, undefined, matches);
  view.edit("I automated deployments");
  await view.submit();
  const reopened = view.reopen();
  await reopened.ready;
  await reopened.choose(1);
  await reopened.find("Review draft").onclick();
  const workplace = reopened.find("Workplace").children[0];
  const project = reopened.find("Project").children[0];
  assert.deepEqual(workplace.children.map(o => o.textContent), ["Unspecified", "Engineer · Studio · 2022-01", "Lead · Lab"]);
  assert.deepEqual(project.children.map(o => o.textContent), ["Unspecified", "Search · Studio", "Search · Lab"]);
  workplace.value = "saved:1";
  project.value = "saved:4";
  project.onchange();
  assert.equal(workplace.disabled, true);
  assert.equal(workplace.value, "saved:2");
  project.value = "";
  project.onchange();
  assert.equal(workplace.disabled, false);
  assert.equal(workplace.value, "saved:1");
  project.value = "saved:4";
  project.onchange();
  await reopened.find("Save selected").onclick();
  const [command, args] = reopened.calls.at(-1);
  assert.equal(command, "experience_chat_apply");
  assert.deepEqual(args.draft.workplaces, []);
  assert.deepEqual(args.draft.projects, []);
  assert.equal(args.draft.cases[0].projectKey, "saved:4");
  assert.equal(args.draft.cases[0].workplaceKey, undefined);
  assert.deepEqual(args.matches.choices, [savedChoices[3]]);
  assert.ok(reopened.find("Records added — 1."));
});

test("new projects and achievements can reference saved workplaces alongside draft records", async t => {
  const matches = {workplaces:{w:1}, projects:{p:3}, choices:savedChoices,
    suggestedLinks:{projects:{1:{workplaceKey:"saved:1"}}}};
  const view = experienceScreen(t, command => command === "experience_chat_apply" ? {added:2}
    : {draft:{
      workplaces:[{key:"w", title:"Engineer", company:"Studio"}],
      projects:[{key:"p", title:"Search", workplaceKey:"w"}, {key:"new", title:"Builds"}],
      achievements:[{title:"Faster builds", projectKey:"p"}],
    }, questions:[]}, undefined, matches);
  view.edit("Faster builds");
  await view.submit();
  await view.find("Review draft").onclick();
  const [owner, workplace] = [...view.element.walk()].filter(n => n.textContent === "Workplace").map(n => n.children[0]);
  const project = view.find("Project").children[0];
  assert.equal(owner.children.length, 3);
  assert.equal(owner.value, "saved:1");
  assert.equal(project.children.length, 4);
  assert.equal(project.value, "saved:3");
  assert.equal(workplace.value, "saved:1");
  project.value = "";
  project.onchange();
  owner.value = "saved:2";
  workplace.value = "saved:1";
  await view.find("Save selected").onclick();
  const [, args] = view.calls.at(-1);
  assert.equal(args.draft.projects.length, 1);
  assert.equal(args.draft.projects[0].workplaceKey, "saved:2");
  assert.equal(args.draft.achievements[0].workplaceKey, "saved:1");
  assert.equal(args.draft.achievements[0].projectKey, undefined);
  assert.deepEqual(args.matches.choices, savedChoices.slice(0, 2));
});

test("returning to an untouched review reloads saved options without replacing later edits", async t => {
  const matches = {workplaces:{}, projects:{}, choices:[]};
  const view = experienceScreen(t, () => ({draft:{cases:[{title:"Deployments"}]}, questions:[]}), undefined, matches);
  view.edit("I automated deployments");
  await view.submit();
  await view.find("Review draft").onclick();
  assert.equal(view.find("Workplace").children[0].children.length, 1);
  matches.choices = savedChoices;
  await view.activate("en");
  assert.equal(view.find("Workplace").children[0].children.length, 3);
  const project = view.find("Project").children[0];
  project.value = "saved:4";
  project.onchange();
  [...view.element.walk()].find(node => node.attributes["aria-label"] === "Experience records").onchange();
  await view.activate("en");
  assert.equal(view.find("Project").children[0].value, "saved:4");
});

test("a case inherits the workplace of the project selected in the review", async t => {
  const view = experienceScreen(t, command => {
    if (command === "experience_chat_apply") return {added:5};
    return {draft:{
      workplaces:[{key:"w1", title:"Engineer", company:"Studio"}, {key:"w2", title:"Lead", company:"Lab"}],
      projects:[{key:"p1", title:"Old project", workplaceKey:"w1"}, {key:"p2", title:"New project", workplaceKey:"w2"}],
      cases:[{title:"Migration", projectKey:"p1", workplaceKey:"w1"}],
    }, questions:[]};
  });
  view.edit("My migration project");
  await view.submit();
  await view.find("Review draft").onclick();
  const project = view.find("Project").children[0];
  const workplaces = [...view.element.walk()].filter(node => node.textContent === "Workplace");
  const workplace = workplaces.at(-1).children[0];
  assert.equal(workplace.disabled, true);
  project.value = "p2";
  project.onchange();
  assert.equal(workplace.value, "w2");
  const lead = view.find("Lead · Lab").parent.children[0];
  lead.checked = false;
  lead.onchange();
  assert.equal(workplace.value, "");
  lead.checked = true;
  lead.onchange();
  assert.equal(workplace.value, "w2");
  await view.find("Save selected").onclick();
  const [, {draft:{cases}}] = view.calls.at(-1);
  assert.equal(cases[0].projectKey, "p2");
  assert.equal(cases[0].workplaceKey, undefined);
});

test("the chat shows only the new case and preselects its saved project and workplace", async t => {
  const workplace = {key:"w1", title:"Engineer", company:"Studio", description:"AI phrasing"};
  const project = {key:"p1", title:"Сёрч", workplaceKey:"w1"};
  const matches = {workplaces:{w1:1}, projects:{p1:3}, choices:savedChoices};
  const view = experienceScreen(t, command => command === "experience_chat_apply" ? {added:1}
    : {draft:{workplaces:[workplace], projects:[project], cases:[{title:"Faster releases", projectKey:"p1"}]}, questions:[]},
  undefined, matches);
  view.edit("I automated deployments for the Search project at Studio.");
  await view.submit();
  await view.find("Review draft").onclick();
  assert.deepEqual(view.calls.slice(-3), [
    ["experience_chat_matches", {id:1, revision:1}],
    ["experience_chat_options", {id:1, revision:1, kind:"workplace", query:"", before:null}],
    ["experience_chat_options", {id:1, revision:1, kind:"project", query:"", before:null}],
  ]);
  assert.equal(view.find("Workplaces"), undefined);
  assert.equal(view.find("Projects"), undefined);
  assert.equal([...view.element.walk()].filter(node => node.tag === "article").length, 1);
  assert.equal(view.find("Review and edit").parent.open, true);
  assert.equal(view.find("Workplace").children[0].value, "saved:1");
  const projectInput = view.find("Project").children[0];
  assert.equal(projectInput.value, "saved:3");
  assert.equal(projectInput.children.find(option => option.value === projectInput.value).textContent, "Search · Studio");
  await view.find("Save selected").onclick();
  const [command, args] = view.calls.at(-1);
  assert.equal(command, "experience_chat_apply");
  assert.equal(args.tab, "cases");
  assert.deepEqual(args.matches.choices, [savedChoices[2]]);
  assert.deepEqual(args.draft.workplaces, []);
  assert.deepEqual(args.draft.projects, []);
  assert.equal(args.draft.cases[0].projectKey, "saved:3");
  assert.ok(view.find("Records added — 1."));
});

test("a suggested project fills an existing workplace link and can be cleared before saving", async t => {
  const matches = {workplaces:{w:1}, projects:{}, choices:savedChoices,
    suggestedLinks:{cases:{0:{projectKey:"saved:3"}}, achievements:{0:{workplaceKey:"saved:2"}}}};
  const view = experienceScreen(t, command => command === "experience_chat_apply" ? {added:2}
    : {draft:{
      workplaces:[{key:"w", title:"Engineer", company:"Studio"}],
      cases:[{title:"Release pipeline", workplaceKey:"w", projectKey:""}],
      achievements:[{title:"Award"}],
    }, questions:[]},
  undefined, matches);
  view.edit("I automated deployments and received an award");
  await view.submit();
  await view.find("Review draft").onclick();
  const [achievement, example] = [...view.element.walk()].filter(node => node.tag === "article");
  const field = (card, name) => [...card.walk()].find(node => node.textContent === name).children[0];
  const workplace = field(achievement, "Workplace");
  assert.equal(workplace.value, "saved:2");
  workplace.value = "saved:1";
  const project = field(example, "Project");
  assert.equal(project.value, "saved:3");
  assert.equal(field(example, "Workplace").value, "saved:1");
  project.value = "";
  project.onchange();
  assert.equal(field(example, "Workplace").value, "saved:1");
  field(example, "Workplace").value = "";
  await view.find("Save selected").onclick();
  const [, args] = view.calls.at(-1);
  assert.equal(args.draft.cases[0].projectKey, undefined);
  assert.equal(args.draft.cases[0].workplaceKey, undefined);
  assert.equal(args.draft.achievements[0].workplaceKey, "saved:1");
  assert.deepEqual(args.matches, {workplaces:{w:1}, projects:{}, choices:[savedChoices[0]]});
});

test("a draft with only matched records explains why there is nothing to save", async t => {
  const matches = {workplaces:{w:1}, projects:{p:3}, choices:savedChoices};
  const view = experienceScreen(t, () => ({draft:{
    workplaces:[{key:"w", title:"Engineer", company:"Studio"}],
    projects:[{key:"p", title:"Search", workplaceKey:"w"}],
  }, questions:[]}), undefined, matches);
  view.edit("I worked on Search at Studio");
  await view.submit();
  await view.find("Review draft").onclick();
  assert.ok(view.find("All suggested records are already in your experience. Return to the chat and describe what you did."));
  assert.equal(view.find("Save selected").hidden, true);
  assert.equal(view.find("Save selected").disabled, true);
  assert.equal(view.find("Back to chat").hidden, false);
  await view.find("Save selected").onclick();
  assert.equal(view.calls.some(([command]) => command === "experience_chat_apply"), false);
  await view.activate("ru");
  assert.ok(view.find("Все предложенные записи уже есть в опыте. Вернитесь в чат и опишите, что вы сделали."));
  view.find("Вернуться в чат").onclick();
  assert.equal(view.find("Отправить").parent.hidden, false);
});

test("reopens an earlier chat after restart and continues after a skipped question", async t => {
  const view = experienceScreen(t, (_, {clarifications}) => clarifications.length
    ? {draft:{}, questions:["What else did you do?"]}
    : {draft:{projects:[{key:"p1", title:"Queue"}]}, questions:["What was the project?", "What was the outcome?"]});
  view.edit("I improved the queue");
  await view.submit();
  await view.find("Next question").onclick();
  await view.find("New chat").onclick();
  assert.equal(view.find("What was the outcome?"), undefined);
  view.edit("I wrote a performance report");
  await view.submit();

  const reopened = view.reopen();
  await reopened.ready;
  assert.deepEqual(reopened.history.children.map(option => option.textContent),
    ["Choose a chat", "I wrote a performance report", "I improved the queue"]);
  await reopened.choose(1);
  assert.ok(reopened.find("What was the project?"));
  assert.ok(reopened.find("What was the outcome?"));
  assert.equal(reopened.find("Review draft").hidden, false);
  assert.equal([...reopened.element.walk()].filter(node => node.textContent === "I wrote a performance report").length, 1);
  reopened.edit("Wait times fell");
  await reopened.choose(2);
  assert.equal(reopened.history.value, "1");
  reopened.find("Cancel").onclick();
  await reopened.submit();
  assert.deepEqual(reopened.calls.find(([command]) => command === "ai_draft_experience")?.[1], {
    provider:"ollama", model:"test-model", text:"I improved the queue", language:"en",
    clarifications:[{question:"What was the outcome?", answer:"Wait times fell"}],
  });
  assert.ok(reopened.find("What else did you do?"));
  assert.equal(reopened.history.children[1].value, "1");
});

const roleQuestion = "What was your role at Studio?";
const outcomeQuestion = "What changed after your work?";
const savedRole = {question:roleQuestion, answer:"Backend engineer", fromExperience:true};

function resolveStudioRole(chat) {
  if (chat.questions[0] !== roleQuestion) return null;
  const questions = chat.questions.slice(1);
  const messages = [...chat.messages, {role:"savedExperience", text:savedRole.answer}];
  if (questions.length) messages.push({role:"assistant", text:questions[0]});
  return {...chat, questions, messages, clarifications:[...chat.clarifications, savedRole]};
}

test("advances an earlier saved chat locally and sends its profile answer with the next reply", async t => {
  const view = experienceScreen(t, (_, {clarifications}) => clarifications.length
    ? {draft:{}, questions:["Did you track release frequency?"]}
    : {draft:{}, questions:[roleQuestion, outcomeQuestion]}, undefined, undefined, resolveStudioRole);
  const description = "I automated deployments for Search at Studio.";
  view.edit(description);
  await view.submit();
  assert.ok(view.find(roleQuestion));

  const reopened = view.reopen();
  await reopened.ready;
  await reopened.choose(1);
  assert.deepEqual(reopened.calls.slice(1), [
    ["experience_chat_get", {id:1}],
    ["experience_chat_resolve_saved_question", {id:1, revision:1}],
  ]);
  assert.equal(reopened.history.value, "1");
  assert.equal(reopened.find("From saved experience").parent.children[1].textContent, savedRole.answer);
  assert.ok(reopened.find(outcomeQuestion));
  assert.equal(reopened.find("Continue with AI").hidden, true);
  reopened.edit("We released to dev more often.");
  await reopened.submit();
  assert.deepEqual(reopened.calls.find(([command]) => command === "ai_draft_experience")[1], {
    provider:"ollama", model:"test-model", text:description, language:"en",
    clarifications:[savedRole, {question:outcomeQuestion, answer:"We released to dev more often."}],
  });
  assert.equal(reopened.calls.at(-1)[1].id, 1);
  assert.equal(reopened.calls.at(-1)[1].revision, 2);
});

test("leaves the pending question alone while the current chat has an unsent answer or edited draft", async t => {
  const view = experienceScreen(t, () => ({
    draft:{projects:[{key:"p1", title:"Search"}]}, questions:[roleQuestion, outcomeQuestion],
  }), undefined, undefined, resolveStudioRole);
  view.edit("I automated deployments for Search at Studio.");
  await view.submit();
  view.edit("  I wanted to add some context.  ");
  await view.activate("en");
  assert.equal(view.input.value, "  I wanted to add some context.  ");
  assert.equal(view.find(outcomeQuestion), undefined);
  assert.equal(view.calls.some(([command]) => command === "experience_chat_resolve_saved_question"), false);

  view.edit("");
  await view.find("Review draft").onclick();
  const title = view.find("Title").children[0];
  title.value = "Search service";
  [...view.element.walk()].find(node => node.attributes["aria-label"] === "Experience records").oninput();
  await view.activate("en");
  assert.equal(title.value, "Search service");
  assert.equal(view.find(outcomeQuestion), undefined);
  assert.equal(view.calls.some(([command]) => command === "experience_chat_resolve_saved_question"), false);

  const reopened = view.reopen();
  await reopened.ready;
  await reopened.choose(1);
  assert.ok(reopened.find(outcomeQuestion));
});

test("can reopen the same chat after a stale revision during saved-role lookup", async t => {
  let firstLookup = true;
  const view = experienceScreen(t, () => ({draft:{}, questions:[roleQuestion, outcomeQuestion]}),
    undefined, undefined, chat => {
      if (!firstLookup) return resolveStudioRole(chat);
      firstLookup = false;
      throw Error("Chat changed. Reopen the conversation.");
    });
  view.edit("I automated deployments for Search at Studio.");
  await view.submit();
  const reopened = view.reopen();
  await reopened.ready;
  await reopened.choose(1);
  assert.ok(reopened.find("Chat changed. Reopen the conversation."));
  assert.equal(reopened.history.value, "");
  await reopened.choose(1);
  assert.ok(reopened.find(outcomeQuestion));
  assert.equal(reopened.history.value, "1");
  assert.equal(reopened.calls.some(([command]) => command === "ai_draft_experience"), false);
});

test("continues the current chat locally and retries an explicit AI continuation without a duplicate request", async t => {
  let failSave = false;
  const view = experienceScreen(t, (_, {clarifications}) => clarifications.length
    ? {draft:{}, questions:[outcomeQuestion]}
    : {draft:{projects:[{key:"p1", title:"Search"}]}, questions:[roleQuestion]}, () => {
      if (failSave) throw Error("Could not save chat");
    }, undefined, resolveStudioRole);
  const description = "I automated deployments for Search at Studio.";
  view.edit(description);
  await view.submit();
  await view.activate("en");
  const providerCalls = () => view.calls.filter(([command]) => command === "ai_draft_experience");
  assert.equal(providerCalls().length, 1);
  assert.equal(view.find("Review draft").hidden, false);
  assert.equal(view.find("Continue with AI").hidden, false);
  const continueWithAi = view.find("Continue with AI");
  failSave = true;
  await continueWithAi.onclick();
  assert.ok(view.find("Could not save chat"));
  assert.equal(continueWithAi.disabled, false);
  assert.deepEqual(providerCalls()[1][1], {
    provider:"ollama", model:"test-model", text:description, language:"en", clarifications:[savedRole],
  });
  failSave = false;
  await continueWithAi.onclick();
  assert.equal(providerCalls().length, 2);
  assert.equal(view.history.value, "1");
  assert.deepEqual(view.calls.at(-1)[1].chat.messages.map(message => message.role),
    ["user", "assistant", "savedExperience", "assistant"]);
  assert.ok(view.find(outcomeQuestion));
  assert.equal(view.find("Review draft").hidden, false);
  assert.equal(continueWithAi.hidden, true);
});

test("retries saving a model reply without sending the message to the model again", async t => {
  let attempts = 0;
  const view = experienceScreen(t, () => ({draft:{}, questions:["What was your role?"]}), () => {
    if (++attempts === 1) throw Error("Could not save chat");
  });
  view.edit("I improved a search engine");
  await view.submit();
  assert.ok(view.find("Could not save chat"));
  assert.equal(view.input.value, "I improved a search engine");
  assert.equal(view.history.children.length, 1);
  assert.equal(view.find("What was your role?"), undefined);
  await view.submit();
  assert.ok(view.find("What was your role?"));
  assert.equal(view.input.value, "");
  assert.equal(view.history.children.length, 2);
  assert.equal(view.calls.filter(([command]) => command === "ai_draft_experience").length, 1);
});

test("reloading a changed chat keeps the unsent answer and uses the latest question", async t => {
  const view = experienceScreen(t, () => ({draft:{}, questions:["Which project?", "What was the outcome?"]}));
  view.edit("I improved a queue");
  await view.submit();
  const other = view.reopen();
  await other.ready;
  await other.choose(1);
  await other.find("Next question").onclick();

  view.edit("It was twice as fast");
  await view.submit();
  assert.ok(view.find("Chat changed. Reopen the conversation."));
  assert.equal(view.history.value, "");
  await view.choose(1);
  assert.equal(view.input.value, "It was twice as fast");
  await view.submit();
  assert.deepEqual(view.calls.filter(([command]) => command === "ai_draft_experience").at(-1)?.[1].clarifications,
    [{question:"What was the outcome?", answer:"It was twice as fast"}]);
});

test("the Codex picker loads the next page on demand and waits for the final page to report missing models", async t => {
  const previous = globalThis.document;
  globalThis.document = {};
  t.after(() => { globalThis.document = previous; });
  enablePagedElements(t);
  const calls = [];
  const prefs = {provider:"codex", models:{codex:"saved-model"}};
  const model = createChatModel(async (command, {before}) => {
    assert.equal(command, "ai_codex_models");
    calls.push(before);
    if (before === null) return {items:[{id:"first"}], before:"next"};
    if (calls.length === 2) throw Error("temporary error");
    return {items:[
      {id:"first"}, {id:"saved-model", displayName:"Saved"}, {id:"other", displayName:"Other"},
    ], before:null};
  }, () => prefs, () => {});
  await model.activate("en");
  const select = model.field.children[1];
  const [input, popup] = select.sibling.children;
  const [list, more] = popup.children;
  const event = {preventDefault() {}};
  assert.equal(select.value, "saved-model");
  assert.equal(model.status.textContent, "");
  assert.equal(input.readOnly, true);
  input.onclick();
  assert.deepEqual(calls, [null]);
  await more.onclick(event);
  assert.match(more.textContent, /retry/);
  assert.equal(model.status.textContent, "");
  await more.onclick(event);
  assert.deepEqual(calls, [null, "next", "next"]);
  assert.deepEqual(list.children.map(row => row.textContent), ["Automatic", "Saved", "first", "Other"]);
  assert.equal(model.status.textContent, "");
  list.children.at(-1).onclick(event);
  assert.deepEqual(model.options(), {provider:"codex", model:"other"});
  assert.equal(input.value, "Other");
  input.onclick();
  await more.onclick(event);
  assert.deepEqual(calls, [null, "next", "next"]);
  assert.deepEqual(list.children.map(row => row.textContent), ["Automatic", "Other", "Saved", "first"]);
  input.onblur();

  prefs.models.codex = "retired";
  await model.activate("en");
  assert.equal(model.status.textContent, "");
  const [second, menu] = select.sibling.children;
  second.onclick();
  await menu.children[1].onclick(event);
  assert.match(model.status.textContent, /missing/);
  menu.children[0].children[0].onclick(event);
  assert.equal(model.status.textContent, "");
  assert.deepEqual(model.options(), {provider:"codex"});
});

test("general chat prefers an available Astra, sends the chosen model and only attaches the profile on request", async t => {
  const prefs = {provider:"codex", models:{codex:""}, apiKey:"other-provider-key"};
  const view = experienceScreen(t, (command, args) => {
    if (command === "ai_codex_models") return {items:[
      {id:"gpt-6.2-astra", displayName:"GPT-6.2 Astra"}, {id:"gpt-6.3-astra", displayName:"GPT-6.3 Astra"},
    ], before:null};
    assert.equal(command, "ai_chat_reply");
    return args.question.includeProfile ? "My LinkedIn post" : "Shorter post";
  }, undefined, undefined, undefined, prefs);
  await view.ready;
  assert.equal(view.mode.value, "general");
  assert.equal(view.profile.checked, false);
  assert.equal(view.model.value, "gpt-6.3-astra");
  await view.submit();
  assert.deepEqual(view.calls.map(([command]) => command), ["ai_codex_models", "experience_chat_list"]);
  assert.deepEqual(view.calls[0][1], {before:null});
  view.model.value = "gpt-6.2-astra";
  view.model.onchange();
  view.profile.checked = true;
  view.profile.onchange();
  assert.ok(view.find("OpenAI receives this conversation, your full profile including contacts and salary, all experience and cases."));
  view.edit("Write a LinkedIn post");
  await view.submit();
  assert.deepEqual(view.calls.at(-2), ["ai_chat_reply", {question:{
    provider:"codex", model:"gpt-6.2-astra", text:"Write a LinkedIn post", language:"en",
    includeProfile:true, id:null, revision:undefined,
  }}]);
  assert.equal(view.calls.at(-1)[1].chat.mode, "general");
  assert.equal(view.find("Review draft").hidden, true);
  assert.ok(view.find("My LinkedIn post"));
  assert.equal(view.profile.checked, true);
  assert.equal(prefs.models.codex, "");
  const reopened = view.reopen();
  await reopened.ready;
  await reopened.choose(1);
  assert.equal(reopened.profile.checked, false);
  assert.equal(reopened.mode.value, "general");
  assert.ok(reopened.find("My LinkedIn post"));
  reopened.edit("Shorten it");
  await reopened.submit();
  assert.deepEqual(reopened.calls.at(-2)[1].question, {
    provider:"codex", model:"gpt-6.3-astra", text:"Shorten it", language:"en",
    includeProfile:false, id:1, revision:1,
  });
  assert.ok(reopened.find("Shorter post"));
  reopened.mode.value = "experience";
  await reopened.mode.onchange();
  assert.equal(reopened.mode.value, "experience");
  assert.equal(reopened.profile.parent.hidden, true);
  assert.equal(reopened.find("Shorter post"), undefined);
});

test("returning to chat clears profile consent even when the provider stays the same", async t => {
  const prefs = {provider:"claude", models:{claude:"test-model"}, apiKey:"first-account"};
  const view = experienceScreen(t, () => "Reply", undefined, undefined, undefined, prefs);
  await view.ready;
  view.profile.checked = true;
  view.profile.onchange();
  view.edit("Keep this draft");
  prefs.apiKey = "second-account";
  await view.activate("en");
  assert.equal(view.profile.checked, false);
  assert.equal(view.input.value, "Keep this draft");
  await view.submit();
  const [command, {question}] = view.calls.at(-2);
  assert.equal(command, "ai_chat_reply");
  assert.equal(question.apiKey, "second-account");
  assert.equal(question.includeProfile, false);
});

test("free chat keeps failed input and retries a local write without another model request", async t => {
  let calls = 0, writes = 0;
  const prefs = {provider:"claudeCode", models:{claudeCode:""}, apiKey:"unrelated"};
  const view = experienceScreen(t, (command, {question}) => {
    assert.equal(command, "ai_chat_reply");
    assert.equal(question.provider, "claudeCode");
    assert.equal(question.model, "sonnet");
    assert.equal(question.apiKey, undefined);
    if (++calls === 1) throw Error("Provider unavailable");
    return "Plain text result";
  }, () => { if (++writes === 1) throw Error("Cannot save"); }, undefined, undefined, prefs);
  await view.ready;
  view.model.value = "sonnet";
  view.model.oninput();
  view.edit("  Write a post  ");
  await view.submit();
  assert.equal(view.input.value, "  Write a post  ");
  assert.ok(view.find("Provider unavailable"));
  await view.submit();
  assert.ok(view.find("Cannot save"));
  await view.submit();
  assert.equal(calls, 2);
  assert.ok(view.find("Plain text result"));
  view.profile.checked = true;
  prefs.provider = "ollama";
  prefs.models.ollama = "local";
  await view.activate("en");
  assert.equal(view.profile.checked, false);
});

test("general chat falls back to Astra 6.2, respects settings and lets a stale conversation reload", async t => {
  const prefs = {provider:"codex", models:{codex:""}};
  let answers = 0;
  const view = experienceScreen(t, (command, {question} = {}) => {
    if (command === "ai_codex_models") return {items:[{id:"other"}, {id:"gpt-6.2-astra"}], before:null};
    if (++answers === 2) throw Error("Chat changed. Reopen the conversation.");
    return question.model;
  }, undefined, undefined, undefined, prefs);
  await view.ready;
  assert.equal(view.model.value, "gpt-6.2-astra");
  prefs.models.codex = "other";
  await view.activate("en");
  assert.equal(view.model.value, "other");
  view.edit("Write a bio");
  await view.submit();
  view.edit("In French");
  await view.submit();
  assert.equal(view.history.value, "");
  assert.equal(view.input.value, "In French");
  await view.choose(1);
  assert.equal(view.history.value, "1");
  assert.equal(view.input.value, "In French");
  await view.submit();
  assert.equal(answers, 3);
});

test("matching all 20 workplaces on the second page leaves the third page reachable by scrolling", async t => {
  const catalog = Array.from({length:60}, (_, i) => ({
    ...savedChoices[0], id:i + 1, key:"saved:" + (i + 1), company:"Company " + (i + 1),
  }));
  const choices = catalog.slice(20, 40);
  const workplaces = choices.map(({id, title, company}) => ({key:"draft:" + id, title, company}));
  const draft = {workplaces, cases:[{title:"New case"}, {title:"Linked case", workplaceKey:"draft:31"}]};
  const cursors = [];
  const matches = {
    workplaces:Object.fromEntries(choices.map(({id}) => ["draft:" + id, id])), projects:{}, choices,
    options({kind, before}) {
      if (kind !== "workplace") return {items:[], more:false, before:null};
      cursors.push(before);
      const start = Number(before);
      const items = catalog.slice(start, start + 20);
      const more = start + items.length < catalog.length;
      return {items, more, before:more ? String(items.at(-1).id) : null};
    },
  };
  const view = experienceScreen(t, command => command === "experience_chat_apply" ? {added:2}
    : {draft, questions:[]}, undefined, matches);
  view.edit("Two project examples");
  await view.submit();

  const previous = globalThis.window;
  globalThis.window = {innerHeight:768, innerWidth:1024};
  t.after(() => { globalThis.window = previous; });
  document.createElement = tag => Object.assign(new Element(tag), {
    classList:{toggle() {}}, clientHeight:252, scrollTop:0, offsetHeight:36,
    getBoundingClientRect() { return {left:12, top:20, bottom:60, width:180}; },
    before(node) { this.sibling = node; },
    getAttribute(key) { return this.attributes[key]; },
    removeAttribute(key) { delete this.attributes[key]; },
    select() {},
    dispatchEvent(event) { this["on" + event.type]?.(event); },
  });
  await view.find("Review draft").onclick();
  const [blank, linked] = [...view.element.walk()].filter(node => node.textContent === "Workplace")
    .map(label => label.children[0]);
  assert.equal(linked.value, "saved:31");
  const [input, popup] = blank.sibling.children;
  const [list] = popup.children;
  input.onclick();
  function height() {
    assert.ok(list.children.length <= 20);
    return parseFloat(list.style.paddingTop) + list.children.length * 36 + parseFloat(list.style.paddingBottom);
  }
  async function scrollToBottom() {
    popup.scrollHeight = height();
    const bottom = popup.scrollHeight - popup.clientHeight;
    assert.ok(bottom > popup.scrollTop, "the previous page must add scrollable options");
    popup.scrollTop = bottom;
    await popup.onscroll();
  }
  assert.deepEqual(cursors, [null]);
  await scrollToBottom();
  await scrollToBottom();
  await scrollToBottom();
  assert.deepEqual(cursors, [null, "20", "40"]);
  const last = list.children.at(-1);
  assert.match(last.textContent, /Company 60/);
  last.onclick({preventDefault() {}});
  await view.find("Save selected").onclick();
  const [command, args] = view.calls.at(-1);
  assert.equal(command, "experience_chat_apply");
  assert.deepEqual(args.draft.cases.map(item => item.workplaceKey), ["saved:60", "saved:31"]);
  assert.deepEqual(args.matches.choices.map(item => item.id).sort((a, b) => a - b), [31, 60]);
});
