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
    "Sam", "Backend developer", "Berlin", "Backend engineer", "Selected experience",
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

test("links and contact handles do not add job requirements to the picker or letter", () => {
  const listing = {title: "Backend", description: "Rust ⟨https://example.org/Kafka⟩ @Kafka"};
  const stories = [{title: "Queue", action: "Published events", skills: ["Kafka"]}];
  assert.equal(suggestedCases(listing, stories)[0].score, 0);
  assert.doesNotMatch(composeDocument("letter", listing, {}, stories, "en"), /Kafka/);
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

test("a letter uses all three selected examples even for a long profile and long cases", () => {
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
  assert.match(result, /вакансию Разработчик в Пример/);
  assert.match(result, /Оптимизировала запросы\. Время ответа сократилось с 1,5 до 0,4 с\./);
  assert.match(result, /обсужу задачи вашей команды\.\n\nВера Петрова$/);
  assert.match(result, /Выпустила сайт/);
  assert.match(result, /Добавила подписки/);
  assert.doesNotMatch(result, /Мой опыт|Подробности|Детали|Навыки:|Поиск/);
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

function letterPicker(t, caseIds) {
  const previous = globalThis.document;
  globalThis.document = {createElement: tag => new Element(tag)};
  t.after(() => {
    if (previous === undefined) delete globalThis.document;
    else globalThis.document = previous;
  });
  const storage = memoryStorage();
  const content = new Element("main");
  const cases = [...selected, {title: "Cache", result: "Faster reads"}, {title: "Backup", action: "Automated backups"}]
    .map((story, index) => ({...story, id: index + 1, skills: [index === 3 ? "Docker" : "SQL"]}));
  const saved = [];
  const ctx = {
    lang: "en", content, toolbar: new Element("header"), workspace: createDocumentWorkspace(storage),
    isCurrent: () => true, createKind: "letter",
    library: {vacancies: [{...job, id: 9, skills: ["SQL"]}], cases},
    invoke(command, args) {
      if (command === "get_profile") return profile;
      if (command === "vacancy_job") return ctx.library.vacancies[0];
      if (command === "letter_case_ids") {
        assert.deepEqual(args, {id: 9});
        return caseIds;
      }
      if (command === "save_document") {
        saved.push(args.item);
        return {id: 20, ...args.item, sources: ctx.workspace.open(9).editor.sources};
      }
      return [];
    },
  };
  const choices = () => [...content.visible()].filter(node => node.tagName === "input");
  return {ctx, choices, content, storage, saved};
}

test("a letter retains up to three case choices and saves their facts and IDs in selection order", async t => {
  const {ctx, choices, content, storage, saved} = letterPicker(t, [3, 1, 2]);
  await renderDocuments(9, ctx);
  assert.ok(choices().every(input => input.type === "checkbox"));
  assert.deepEqual(choices().map(input => input.checked), [true, true, true, false]);
  assert.ok(choices()[3].disabled);
  const first = choices()[0];
  first.checked = false;
  first.onchange();
  assert.equal(choices()[3].disabled, false);
  const other = choices()[3];
  other.checked = true;
  other.onchange();
  ctx.workspace = createDocumentWorkspace(storage);
  await renderDocuments(9, ctx);
  assert.deepEqual(choices().map(input => input.checked), [false, true, true, true]);
  content.button("Compose text").onclick();
  const draft = ctx.workspace.open(9).editor;
  assert.deepEqual(draft.sources.map(source => source.id), [3, 2, 4]);
  assert.match(draft.body, /Faster reads.*Restored service.*Automated backups/s);
  assert.doesNotMatch(draft.body, /Saved one hour|Docker/);
  await [...content.visible()].find(node => node.tagName === "form").onsubmit({preventDefault() {}});
  assert.deepEqual(saved, [{kind: "letter", vacancyId: 9, body: draft.body, caseIds: [3, 2, 4]}]);
});

test("without matches a letter waits for a manual choice and can use just one case", async t => {
  const {ctx, choices, content} = letterPicker(t, []);
  ctx.library.vacancies[0].skills = ["Go"];
  await renderDocuments(9, ctx);
  assert.ok(choices().every(input => !input.checked));
  assert.ok(content.button("Compose text").disabled);
  const second = choices()[1];
  second.checked = true;
  second.onchange();
  content.button("Compose text").onclick();
  const draft = ctx.workspace.open(9).editor;
  assert.deepEqual(draft.sources, [{id: 2, title: "Rollbacks"}]);
  assert.match(draft.body, /Restored service/);
  assert.doesNotMatch(draft.body, /Saved one hour/);
});

test("when examples do not fit, the picker keeps the selection for correction", async t => {
  const {ctx, content, choices} = letterPicker(t, [2, 3]);
  Object.assign(ctx.library.cases[1], {title: "A".repeat(200), result: "B".repeat(800)});
  await renderDocuments(9, ctx);
  content.button("Compose text").onclick();
  assert.ok([...content.visible()].some(node => node.textContent?.includes("600 characters")));
  assert.deepEqual(ctx.workspace.open(9).editor.caseIds, [2, 3]);
  const second = choices()[1];
  second.checked = false;
  second.onchange();
  content.button("Compose text").onclick();
  assert.match(ctx.workspace.open(9).editor.body, /Faster reads/);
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
      if (command === "vacancy_job") return ctx.library.vacancies[0];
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

test("the résumé picker reads the selected problem, preserves details and shows gaps outside the PDF", async t => {
  const {ctx, content, choices, storage, saved} = letterPicker(t, []);
  ctx.createKind = "resume";
  const item = (id, title, action, result = "") => ({id, title, action, result, skills: ["SQL"]});
  ctx.library.cases = [
    item(1, "Release automation", "Configured two GitLab runners. Automated delivery after merge.", "Updates reach the test environment automatically."),
    item(2, "Monitoring", "Set up Prometheus and Grafana dashboards.", "CPU load fell from 80% to 30%."),
    item(3, "Favorites", "Found a bug with regions."),
    item(4, "Events", "Published order events. Added a CRM subscriber.\nOpen items:\n- contact TEST_SECRET"),
  ];
  const invoke = ctx.invoke;
  ctx.invoke = (command, args) => {
    if (command === "list_experience") return {caseDetails: {
      1: {problem: "Developers deployed each build manually.", lesson: "TEST_SECRET", mistake: "TEST_SECRET"},
      3: {problem: "TEST_SECRET"},
      4: {problem: "CRM downtime interrupted checkout."},
    }};
    return invoke(command, args);
  };
  await renderDocuments(9, ctx);
  assert.ok([...content.visible()].some(node => node.textContent?.includes("Monitoring alone")));
  const third = choices()[2];
  third.checked = false;
  third.onchange();
  ctx.workspace = createDocumentWorkspace(storage);
  await renderDocuments(9, ctx);
  content.button("Compose text").onclick();
  const draft = ctx.workspace.open(9).editor;
  assert.deepEqual(draft.sources.map(s => s.id), [1, 2, 4]);
  assert.match(draft.body, /Release automation\nDevelopers deployed each build manually\.\nConfigured two GitLab runners\. Automated delivery after merge\.\nUpdates reach/);
  assert.match(draft.body, /Events\nCRM downtime interrupted checkout\.\nPublished order events\. Added a CRM subscriber\./);
  assert.match(draft.body, /Set up Prometheus and Grafana dashboards/);
  assert.doesNotMatch(draft.body, /80%|30%|TEST_SECRET|Open items|Monitoring alone|Favorites/);
  await [...content.visible()].find(node => node.tagName === "form").onsubmit({preventDefault() {}});
  assert.deepEqual(saved, [{kind: "resume", vacancyId: 9, body: draft.body, caseIds: [1, 2, 4]}]);
});

test("the résumé picker resolves only explicit project links and freezes the names when saving", async t => {
  const {ctx, content, choices, saved} = letterPicker(t, []);
  ctx.createKind = "resume";
  ctx.lang = "ru";
  const snapshot = {
    entries: [
      {id: 11, kind: "project", title: "Сервис рассылок", description: "PRIVATE"},
      {id: 12, kind: "workplace", title: "PRIVATE", company: "PRIVATE"},
      {id: 13, kind: "achievement", title: "PRIVATE"},
      {id: 14, kind: "project", title: "Невыбранный проект"},
    ],
    caseDetails: {
      1: {projectId: 11}, 2: {workplaceId: 12}, 3: {projectId: 13},
      4: {projectId: 14}, 5: {projectId: 999},
    },
  };
  ctx.library.cases = [1, 2, 3, 4, 5].map(id => ({
    id, title: "Кейс " + id, action: "Настроил обработку.", result: "Очередь разгрузилась.", skills: ["SQL"],
  }));
  const previous = ctx.invoke;
  ctx.invoke = (command, args) => command === "list_experience" ? snapshot : previous(command, args);
  await renderDocuments(9, ctx);
  assert.ok([...content.visible()].some(node => node.textContent === "Проект «Сервис рассылок»"));
  const unchecked = choices()[3];
  unchecked.checked = false;
  unchecked.onchange();
  content.button("Составить текст").onclick();
  const draft = ctx.workspace.open(9).editor;
  assert.match(draft.body, /Кейс 1\nПроект «Сервис рассылок»\nНастроил обработку\./);
  assert.equal(draft.body.match(/Проект «/gu).length, 1);
  assert.doesNotMatch(draft.body, /PRIVATE|Невыбранный|undefined|Кейс 4/);
  assert.deepEqual(draft.sources.map(item => item.title), ["Кейс 1", "Кейс 2", "Кейс 3", "Кейс 5"]);
  await [...content.visible()].find(node => node.tagName === "form").onsubmit({preventDefault() {}});
  snapshot.entries[0].title = "Новое название";
  assert.match(saved[0].body, /Проект «Сервис рассылок»/);
  assert.deepEqual(saved[0].caseIds, [1, 2, 3, 5]);
});
