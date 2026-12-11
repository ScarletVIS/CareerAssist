import assert from "node:assert/strict";
import test from "node:test";
import {editVacancyDetails, formatVacancyPay} from "../../desktop/components/fit.mjs";
import {vacancyCards} from "../../desktop/components/vacancy-cards.mjs";

class Element {
  children = [];
  attributes = {};
  classList = {add: value => { this.className += ` ${value}`; }};
  constructor(tag) { this.tagName = tag; }
  append(...nodes) {
    for (const node of nodes) node.parentElement = this;
    this.children.push(...nodes);
  }
  add(option) { this.append(option); }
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
      location: "Krasnoyarsk", workFormat: "remote", employmentType: "partTime", description: "Develop desktop tools", source: "example.org",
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
    for (const value of ["Rust engineer", "Example", "Krasnoyarsk", "Work arrangement", "Remote",
      "Employment type", "Part-time", "example.org", "Develop desktop tools",
      "0/100", "Matching skills 0/12", "+2"]) assert.ok(copy.includes(value), value);
    assert.equal(nodes.filter(node => node.className === "tag").length, 10);
    assert.ok(!copy.includes("Skill 11"));
    assert.equal(empty.descendants().find(node => node.tagName === "strong").textContent, "—");
    const emptyEmployment = empty.descendants().find(node => node.textContent === "Employment type");
    assert.equal(emptyEmployment.parentElement.children[1].textContent, "Unspecified");
    nodes.find(node => node.textContent === "Report").onclick();
    nodes.find(node => node.textContent === "Edit").onclick();
    assert.deepEqual(visits, [1, 12]);
  } finally {
    delete globalThis.document;
  }
});

test("vacancy details save and clear employment independently of work arrangement", () => {
  globalThis.document = {createElement: tag => new Element(tag)};
  globalThis.Option = class Option {
    constructor(text, value) {
      this.textContent = text;
      this.value = value;
    }
  };
  try {
    const fields = new Element("div");
    const readDetails = editVacancyDetails(fields, {workFormat: "hybrid", employmentType: "fullTime"}, "ru", "Описание");
    const employment = fields.children.find(node => node.textContent === "Тип занятости").children[0];
    assert.deepEqual(employment.children.map(option => [option.value, option.textContent]), [
      ["", "Не указано"], ["fullTime", "Полная занятость"], ["partTime", "Частичная занятость"], ["internship", "Стажировка"]
    ]);
    assert.equal(readDetails().employmentType, "fullTime");
    employment.value = "internship";
    assert.equal(readDetails().employmentType, "internship");
    assert.equal(readDetails().workFormat, "hybrid");
    employment.value = "";
    assert.equal(readDetails().employmentType, null);
  } finally {
    delete globalThis.document;
    delete globalThis.Option;
  }
});
