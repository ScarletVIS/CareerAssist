import assert from "node:assert/strict";
import test from "node:test";
import {editVacancyDetails, formatVacancyPay} from "../../desktop/components/fit.mjs";
import {vacancyCards, vacancyDetail} from "../../desktop/components/vacancy-cards.mjs";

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

test("preview cards cap skills, show zero as a score and open through the only button", () => {
  const items = [
    {id: 1, title: "Rust engineer", company: "Example", skills: Array.from({length: 12}, (_, i) => `Skill ${i + 1}`),
      location: "Krasnoyarsk", workFormat: "remote", employmentType: "partTime", description: "Develop desktop tools", source: "example.org",
      score: 0, coveredSkills: 0, requiredSkills: 12},
    {id: 2, title: "Engineer", skills: [], score: null}
  ];
  const visits = [];
  globalThis.document = {createElement: tag => new Element(tag)};
  try {
    const grid = vacancyCards(items, {lang: "en", open: id => visits.push(id)});
    const [populated, empty] = grid.children;
    const nodes = populated.descendants();
    const copy = nodes.map(node => node.textContent);
    for (const value of ["Rust engineer", "Example", "Krasnoyarsk", "Work format", "Remote",
      "Employment type", "Part-time", "example.org", "Develop desktop tools",
      "0/100", "Matching skills 0/12", "+2"]) assert.ok(copy.includes(value), value);
    assert.equal(nodes.filter(node => node.className === "tag").length, 10);
    assert.ok(!copy.includes("Skill 11"));
    assert.equal(empty.descendants().find(node => node.tagName === "strong").textContent, "—");
    const emptyEmployment = empty.descendants().find(node => node.textContent === "Employment type");
    assert.equal(emptyEmployment.parentElement.children[1].textContent, "Unspecified");
    const buttons = nodes.filter(node => node.tagName === "button");
    assert.equal(buttons.length, 1);
    assert.equal(buttons[0].textContent, "Rust engineer");
    buttons[0].onclick();
    assert.deepEqual(visits, [1]);
  } finally {
    delete globalThis.document;
  }
});

test("full cards show every skill, both descriptions and saved analysis", () => {
  const original = `Develop desktop tools\n${"Original source text. ".repeat(40)}`;
  const item = {id: 1, title: "Rust engineer", skills: Array.from({length: 12}, (_, i) => `Skill ${i + 1}`),
    employmentType: "partTime", salaryMin: 100, salaryBasisUnknown: true, customDescription: "Edited description",
    requirements: {months: 24, languages: [{code: "en", level: "b2"}], seniority: "senior"}};
  globalThis.document = {createElement: tag => new Element(tag)};
  try {
    const card = vacancyDetail(item, [{description: original, analysis: "Remote development role", url: "https://example.org/jobs/1"}], "en");
    const nodes = card.descendants();
    const copy = nodes.map(node => node.textContent);
    for (const value of ["Part-time", "Pay · Tax basis unspecified", "24 mo.", "EN B2", "senior", "Edited description", "AI analysis", "Remote development role",
      original, "https://example.org/jobs/1", "Skill 12"]) assert.ok(copy.includes(value), value);
    assert.equal(nodes.filter(node => node.className === "tag").length, 12);
    assert.ok(!copy.includes("+2"));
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
