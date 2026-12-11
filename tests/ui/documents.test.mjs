import test from "node:test";
import assert from "node:assert/strict";
import {composeDocument, suggestedCases} from "../../desktop/components/documents.mjs";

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
