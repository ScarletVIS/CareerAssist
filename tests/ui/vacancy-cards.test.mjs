import assert from "node:assert/strict";
import test from "node:test";
import {formatVacancyPay} from "../../desktop/components/fit.mjs";
import {vacancyCards} from "../../desktop/components/vacancy-cards.mjs";

class Element {
  children = [];
  attributes = {};
  classList = {add: value => { this.className += ` ${value}`; }};
  constructor(tag) { this.tagName = tag; }
  append(...nodes) { this.children.push(...nodes); }
  setAttribute(name, value) { this.attributes[name] = value; }
  descendants() { return this.children.flatMap(node => [node, ...node.descendants()]); }
}

test("vacancy pay distinguishes a range, one bound, and an exact amount", () => {
  assert.equal(formatVacancyPay({salaryMin: 150000, salary: 230000, currency: "USD", period: "year"}, "en"), "150,000–230,000 USD / year");
  assert.equal(formatVacancyPay({salaryMin: 100, currency: "USD"}, "en"), "from 100 USD");
  assert.equal(formatVacancyPay({salary: 100}, "en"), "up to 100");
  assert.equal(formatVacancyPay({salaryMin: 100, salary: 100}, "en"), "100");
  assert.equal(formatVacancyPay({salary: null}, "en"), "");
});

test("cards cap visible skills, preserve the whole skill set for editing and show zero as a score", () => {
  const items = [
    {id: 1, title: "Rust engineer", company: "Example", skills: Array.from({length: 12}, (_, i) => `Skill ${i + 1}`),
      location: "Krasnoyarsk", workFormat: "remote", description: "Develop desktop tools", source: "example.org",
      score: 0, coveredSkills: 0, requiredSkills: 12},
    {id: 2, title: "Engineer", skills: [], score: null}
  ];
  const visits = [];
  globalThis.document = {createElement: tag => new Element(tag)};
  try {
    const grid = vacancyCards(items, {lang: "en", openReport: id => visits.push(id), edit: item => visits.push(item.skills.length)});
    const [populated, empty] = grid.children;
    const nodes = populated.descendants();
    const copy = nodes.map(node => node.textContent);
    for (const value of ["Rust engineer", "Example", "Krasnoyarsk", "Remote", "example.org", "Develop desktop tools",
      "0/100", "Matching skills 0/12", "+2"]) assert.ok(copy.includes(value), value);
    assert.equal(nodes.filter(node => node.className === "tag").length, 10);
    assert.ok(!copy.includes("Skill 11"));
    assert.equal(empty.descendants().find(node => node.tagName === "strong").textContent, "—");
    nodes.find(node => node.textContent === "Report").onclick();
    nodes.find(node => node.textContent === "Edit").onclick();
    assert.deepEqual(visits, [1, 12]);
  } finally {
    delete globalThis.document;
  }
});
