import test from "node:test";
import assert from "node:assert/strict";
import {composeDocument, suggestedCases} from "../../desktop/components/documents.mjs";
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
  assert.match(result,/Engineer · Example/);
  assert.match(result,/Skills: rust, SQL/);
  assert.match(result,/One hour saved/);
  assert.doesNotMatch(result,/Kubernetes|German/);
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
