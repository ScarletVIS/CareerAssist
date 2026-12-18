import test from "node:test";
import assert from "node:assert/strict";
import {composeDocument, renderDocuments, suggestedCases} from "../../desktop/components/documents.mjs";
import {createDocumentWorkspace} from "../../desktop/components/document-workspace.mjs";
import {createRewriteState} from "../../desktop/components/ai-draft.mjs";

const job = {title: "Backend developer", company: "Fixture"};
const profile = {name: "Sam", location: "Berlin", summary: "Backend engineer"};
const selected = [
  {title: "Release tooling", action: "Built the pipeline", result: "Saved one hour"},
  {title: "Rollbacks", action: "", result: "Restored service"},
];

test("résumé preserves selected case order, facts and profile", () => {
  assert.equal(composeDocument("resume", job, profile, selected, "en"), [
    "Sam", "Backend developer · Fixture", "Berlin", "Backend engineer", "Selected experience",
    "Release tooling\nBuilt the pipeline\nSaved one hour", "Rollbacks\nRestored service",
  ].join("\n\n"));
});

test("letters use the selected language, vacancy and only the requested case", () => {
  for (const [lang, greeting] of [["en", "Hello,"], ["ru", "Здравствуйте!"]]) {
    const letter = composeDocument("letter", job, profile, [selected[1]], lang);
    assert.ok(letter.startsWith(greeting));
    assert.match(letter, /Backend developer/);
    assert.match(letter, /Restored service/);
    assert.doesNotMatch(letter, /Release tooling/);
    assert.ok(letter.endsWith("Sam"));
  }
});

test("general résumé uses profile alone and keeps the employer out of the saved text", () => {
  const result = composeDocument("resume", null, {
    ...profile, role: "Rust engineer", skills: ["Rust", "SQL"], workFormat: "Remote"
  }, [], "en");
  assert.match(result, /Rust engineer/);
  assert.match(result, /Remote/);
  assert.match(result, /Skills: Rust, SQL/);
  assert.doesNotMatch(result, /Selected experience|Fixture|undefined/);
});

test("job role, description and explicit skills suggest only relevant cases", () => {
  const cases = [
    {id: 1, skills: ["Go"]}, {id: 2, skills: ["C++"]}, {id: 3, skills: ["SQL"]},
    {id: 4, skills: ["Rust"]}, {id: 5, skills: ["C"]},
  ];
  const job = {title:"Rust engineer", description:"C++ for a global team", skills:["SQL"]};
  const ranked = suggestedCases(job, cases);
  assert.deepEqual(ranked.filter(item => item.score > 0).map(item => item.story.id), [3,2,4]);
  assert.deepEqual(cases.map(item => item.id), [1,2,3,4,5]);
  assert.ok(suggestedCases(null, cases).every(item => item.score === 0));
});

test("application message names requirements only when backed by selected records", () => {
  const job = {title:"Engineer", company:"Example", skills:["Rust", "Kubernetes"], description:"Uses SQL"};
  const profile = {name:"Sam", skills:["rust", "German"]};
  const cases = [{title:"Reporting", result:"One hour saved", skills:["SQL","Rust"]}];
  const result = composeDocument("letter",job,profile,cases,"en");
  assert.match(result,/Engineer position at Example/);
  assert.match(result,/I have experience with SQL and Rust\./);
  assert.match(result,/One hour saved/);
  assert.doesNotMatch(result,/Skills:|Kubernetes|German/);
});

test("a letter uses one relevant example with an outcome, even for a long profile and many cases", () => {
  const job = {title: "Разработчик", company: "Пример", skills: ["PHP", "SQL", "Redis"]};
  const candidate = {name: "Вера", details: {familyName: "Петрова"}, summary: "Мой опыт. ".repeat(500)};
  const cases = [
    {title: "Сайт", skills: ["PHP"], result: "Выпустила сайт."},
    {title: "Платежи", skills: ["PHP", "SQL"], action: "Добавила подписки."},
    {title: "Поиск", skills: ["SQL", "Redis"], action: "Оптимизировала запросы. " + "Подробности. ".repeat(200),
      result: "Время ответа сократилось с 1,5 до 0,4 с. " + "Детали. ".repeat(200)},
  ];
  const result = composeDocument("letter", job, candidate, cases, "ru");
  assert.ok(result.length <= 600);
  assert.match(result, /вакансию «Разработчик» в компании «Пример»/);
  assert.match(result, /Оптимизировала запросы\. Время ответа сократилось с 1,5 до 0,4 с\./);
  assert.match(result, /обсужу задачи вашей команды\.\n\nВера Петрова$/);
  assert.doesNotMatch(result, /Выпустила|Добавила|Мой опыт|Подробности|Детали|Навыки:|Поиск/);
});

test("the first fact preserves .NET and distinguishes Go from Google and C from C#", () => {
  const job = {title: "Инженер", skills: ["Go", "C"]};
  const cases = [{action: "Поддерживал C# и .NET. Улучшил SQL.", result: "Настроил Google Cloud.", skills: ["Go", "C"]}];
  const text = composeDocument("letter", job, {}, cases, "ru");
  assert.match(text, /опыт работы с Go и C\. Поддерживал C# и \.NET\. Настроил Google Cloud\./);
  assert.doesNotMatch(text, /Улучшил SQL/);
});

test("long fields cannot truncate facts or exceed the letter budget", () => {
  const oversized = "Never split this ".repeat(150);
  for (const lang of ["ru", "en"]) {
    const job = {title: oversized, company: oversized};
    const candidate = {name: oversized, summary: oversized};
    const cases = [{title: "API", action: oversized, result: "Latency dropped by 42.5%."}];
    const body = composeDocument("letter", job, candidate, cases, lang);
    assert.ok(body.length <= 600);
    assert.match(body, /Latency dropped by 42\.5%\./);
    assert.doesNotMatch(body, /Never split|undefined|…/);
    const fallback = composeDocument("letter", job, candidate, [{title: "API", result: oversized}], lang);
    assert.match(fallback, /API/);
    assert.doesNotMatch(fallback, /Never split/);
  }
});

function memoryStorage() {
  const data = new Map();
  return {
    get length() { return data.size; },
    getItem: key => data.get(key) ?? null,
    setItem: (key, value) => data.set(key, value),
    removeItem: key => data.delete(key),
    key: index => [...data.keys()][index] ?? null,
  };
}

class Element extends EventTarget {
  children = [];
  style = {setProperty() {}};
  classList = {add() {}, toggle() {}};
  constructor(tagName) { super(); this.tagName = tagName; }
  append(...nodes) { this.children.push(...nodes); }
  prepend(...nodes) { this.children.unshift(...nodes); }
  replaceChildren(...nodes) { this.children = nodes; }
  setAttribute() {}
  removeAttribute() {}
  focus() {}
  querySelector() { return null; }
  *visible() {
    if (this.hidden) return;
    yield this;
    for (const child of this.children) yield* child.visible();
  }
  button(label) {
    return [...this.visible()].find(node => node.tagName === "button" && node.textContent === label);
  }
}

test("the letter picker preselects a single match and saves only the user's replacement as a source", async t => {
  const previous = globalThis.document;
  globalThis.document = {createElement: tag => new Element(tag)};
  t.after(() => {
    if (previous === undefined) delete globalThis.document;
    else globalThis.document = previous;
  });
  const workspace = createDocumentWorkspace(memoryStorage());
  const content = new Element("main");
  const cases = selected.map((story, index) => ({...story, id: index + 1, skills: ["SQL"]}));
  const ctx = {
    lang: "en", content, toolbar: new Element("header"), workspace, isCurrent: () => true, createKind: "letter",
    library: {vacancies: [{...job, id: 9, skills: ["SQL"]}], cases},
    invoke: command => command === "get_profile" ? profile : [],
  };
  await renderDocuments(9, ctx);
  const choices = () => [...content.visible()].filter(node => node.tagName === "input");
  assert.deepEqual(choices().map(input => [input.type, input.checked]), [["radio", true], ["radio", false]]);
  workspace.open(9).editor.caseIds = [1, 2]; // selection saved before the picker became single-choice
  await renderDocuments(9, ctx);
  assert.deepEqual(choices().map(input => input.checked), [true, false]);
  const second = choices()[1];
  second.checked = true;
  second.onchange();
  content.button("Compose text").onclick();
  const draft = workspace.open(9).editor;
  assert.deepEqual(draft.sources, [{id: 2, title: "Rollbacks"}]);
  assert.match(draft.body, /Restored service/);
  assert.doesNotMatch(draft.body, /Saved one hour/);
});

for (const [lang, edit, improve, read, review, apply] of [
  ["ru", "Править", "Улучшить с помощью ИИ", "Читать", "Посмотреть правку ИИ", "Применить к черновику"],
  ["en", "Edit", "Improve with AI", "Read", "Review AI edit", "Apply to draft"],
]) {
  test(lang + " general résumé reader requests a single AI edit and waits for acceptance", async t => {
    const previous = globalThis.document;
    globalThis.document = {createElement: tag => new Element(tag)};
    t.after(() => {
      if (previous === undefined) delete globalThis.document;
      else globalThis.document = previous;
    });
    const content = new Element("main");
    const storage = memoryStorage();
    const workspace = createDocumentWorkspace(storage);
    const body = "Sam\nRust developer";
    const suggestion = "Sam\nRust engineer";
    workspace.open(null).editor = {step: "text", kind: "resume", body, sources: [], rewrite: createRewriteState(body)};
    const calls = [];
    await renderDocuments(null, {
      lang, content, toolbar: new Element("header"), workspace, isCurrent: () => true,
      library: {vacancies: [], cases: []}, aiPreferences: {provider: "codex"},
      invoke(command, args) {
        if (command === "list_documents") return [];
        if (command === "get_profile") return profile;
        calls.push([command, args]);
        return suggestion;
      },
    });
    const bar = () => [...content.visible()].find(node => node.className === "reading-bar");
    assert.ok(bar().button(edit));
    const request = bar().button(improve);
    assert.ok(request);
    assert.equal(request.type, "button");
    assert.deepEqual(calls, []);
    await request.onclick();
    assert.deepEqual(calls, [["ai_rewrite", {provider: "codex", language: lang, model: null, apiKey: null, text: body}]]);
    const draft = [...content.visible()].find(node => node.tagName === "textarea");
    assert.equal(draft.value, body);
    assert.ok([...content.visible()].some(node => node.textContent === suggestion));
    const reopened = createDocumentWorkspace(storage).open(null).editor;
    assert.equal(reopened.body, body);
    assert.equal(reopened.rewrite.proposal, suggestion);
    content.button(read).onclick();
    assert.ok(bar().button(edit));
    await bar().button(review).onclick();
    assert.equal(calls.length, 1);
    assert.ok([...content.visible()].some(node => node.textContent === suggestion));
    content.button(apply).onclick();
    assert.equal(draft.value, suggestion);
    assert.equal(createDocumentWorkspace(storage).open(null).editor.body, suggestion);
    assert.equal(calls.length, 1);
  });
}

test("each vacancy reopens its own editor, draft and completed AI suggestion from storage", () => {
  const storage = memoryStorage();
  const workspace = createDocumentWorkspace(storage);
  const first = workspace.open(15);
  const body = "Draft one\n\nSecond paragraph.";
  first.editor = {step: "text", kind: "letter", body, sources: [{id: 7, title: "Migration"}],
    rewrite: createRewriteState(body)};
  first.versionId = 22;
  first.persist();
  const second = workspace.open(19);
  second.editor = {step: "cases", kind: "resume", caseIds: [12]};
  second.persist();
  first.editor.rewrite.pending = true;
  first.editor.rewrite.proposal = "Completed after navigating away.";
  first.persist();

  const reopened = createDocumentWorkspace(storage);
  const draft = reopened.open(15);
  assert.equal(draft.versionId, 22);
  assert.equal(draft.editor.body, body);
  assert.deepEqual(draft.editor.sources, [{id: 7, title: "Migration"}]);
  assert.equal(draft.editor.rewrite.proposal, "Completed after navigating away.");
  assert.equal(draft.editor.rewrite.original, body);
  assert.equal(draft.editor.rewrite.pending, false);
  assert.deepEqual(reopened.open(19).editor, {step: "cases", kind: "resume", caseIds: [12]});
  assert.equal(reopened.open(null).editor, null);
  draft.showDraft = false;
  draft.persist();
  assert.equal(createDocumentWorkspace(storage).open(15).showDraft, false);
});

test("deleting a vacancy or replacing the collection detaches drafts from late replies", async () => {
  const storage = memoryStorage();
  storage.setItem("careerassist.theme", "system");
  const workspace = createDocumentWorkspace(storage);
  const first = workspace.open(15);
  first.editor = {step: "cases", kind: "letter", caseIds: [7]};
  first.persist();
  workspace.remove(15);
  first.persist();
  assert.equal(workspace.open(15).editor, null);

  const second = workspace.open(19);
  second.editor = {step: "cases", kind: "resume", caseIds: [12]};
  second.persist();
  let finish;
  second.write = new Promise(resolve => { finish = resolve; });
  let settled = false;
  const writes = workspace.settleWrites().then(() => { settled = true; });
  await Promise.resolve();
  assert.equal(settled, false);
  finish();
  await writes;
  workspace.clear();
  second.persist();
  assert.equal(createDocumentWorkspace(storage).open(19).editor, null);
  assert.equal(storage.getItem("careerassist.theme"), "system");
});

test("PDF export follows the edited résumé, handles cancellation and never saves a version", async t => {
  const previous = globalThis.document;
  globalThis.document = {createElement: tag => new Element(tag)};
  t.after(() => { if (previous) globalThis.document = previous; else delete globalThis.document; });
  const workspace = createDocumentWorkspace(memoryStorage());
  const content = new Element("main");
  const body = "Старая версия";
  const record = {step: "text", kind: "resume", body, sources: [{id: 4, title: "Скрытый кейс"}],
    rewrite: createRewriteState(body)};
  workspace.open(null).editor = record;
  const calls = [], notices = [];
  await renderDocuments(null, {
    lang: "ru", content, toolbar: new Element("header"), workspace, isCurrent: () => true,
    library: {vacancies: [], cases: []}, notice: message => notices.push(message),
    invoke(command, args) {
      if (command === "get_profile") return profile;
      if (command === "list_documents") return [];
      calls.push([command, args]);
      if (calls.length === 2) throw Error("Ошибка записи. / Write failed.");
      return calls.length === 3;
    },
  });
  content.button("Править").onclick();
  const field = [...content.visible()].find(node => node.tagName === "textarea");
  const download = content.button("Сохранить в PDF");
  assert.equal(download.type, "button");
  field.value = "  ";
  field.dispatchEvent(new Event("input"));
  assert.ok(download.disabled);
  field.value = "Анна\n\nРазработчик\n\nНавыки: SQL";
  field.dispatchEvent(new Event("input"));
  await download.onclick();
  assert.deepEqual(calls, [["export_resume_pdf", {language: "ru", blocks: [
    {style: "title", text: "Анна"}, {style: "subtitle", text: "Разработчик"},
    {style: "section", text: "Навыки:"}, {style: "body", text: "SQL"},
  ]}]]);
  assert.deepEqual(notices, []);
  await download.onclick();
  assert.ok([...content.visible()].some(node => node.textContent === "Ошибка записи."));
  assert.equal(workspace.open(null).editor.body, field.value);
  await download.onclick();
  assert.deepEqual(notices, ["Резюме сохранено в PDF."]);
  assert.equal(calls.length, 3);
});

test("saved PDF uses the selected résumé, and letters request a short AI rewrite instead", async t => {
  const previous = globalThis.document;
  globalThis.document = {createElement: tag => new Element(tag)};
  t.after(() => { if (previous) globalThis.document = previous; else delete globalThis.document; });
  const workspace = createDocumentWorkspace(memoryStorage());
  const content = new Element("main");
  const calls = [];
  const letter = {id: 20, kind: "letter", body: "Hello, Sam!", sources: []};
  const resume = {id: 21, kind: "resume", body: "Sam\n\nSearch\nSaved one hour.",
    sources: [{id: 2, title: "Search"}], sentAt: 100};
  const ctx = {
    lang: "en", content, toolbar: new Element("header"), workspace, isCurrent: () => true,
    library: {vacancies: [{...job, id: 7}], cases: []}, aiPreferences: {provider: "codex"},
    invoke(command, args) {
      if (command === "get_profile") return profile;
      if (command === "list_documents") return [letter, resume];
      if (command === "vacancy_sources") return [];
      calls.push([command, args]);
      return command === "ai_rewrite" ? "Short message." : false;
    },
  };
  await renderDocuments(7, {...ctx, openVersionId: 21});
  await content.button("Save as PDF").onclick();
  assert.deepEqual(calls[0], ["export_resume_pdf", {language: "en", blocks: [
    {style: "title", text: "Sam"}, {style: "project", text: "Search"}, {style: "body", text: "Saved one hour."},
  ]}]);
  await renderDocuments(7, {...ctx, openVersionId: 20});
  assert.equal(content.button("Save as PDF"), undefined);
  content.button("Edit a copy").onclick();
  assert.equal(content.button("Save as PDF"), undefined);
  await content.button("Suggest an edit with AI").onclick();
  assert.deepEqual(calls[1], ["ai_rewrite", {provider: "codex", language: "en", model: null,
    apiKey: null, text: letter.body, kind: "letter"}]);
  assert.equal(workspace.open(7).editor.body, letter.body);
});
