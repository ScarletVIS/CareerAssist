import assert from "node:assert/strict";
import test from "node:test";
import {parseVacancies} from "../../desktop/components/vacancy-parser.mjs";

test("free text keeps its original description and only extracts explicitly named skills", () => {
  const description = [
    "Разработчик, платформа", "Компания: Пример", "", "Желательно знать Go.",
    "Навыки: C++; PostgreSQL,  c++", "URL: https://jobs.example/role?ref=a%2Fb",
  ].join("\r\n");
  assert.deepEqual(parseVacancies(description), [{
    title: "Разработчик, платформа", company: "Пример", description,
    skills: ["C++", "PostgreSQL"], url: "https://jobs.example/role?ref=a%2Fb",
  }]);
});

test("only a separator on its own line creates another vacancy", () => {
  const input = "# Engineer\n\nBuild --- test.\n\nShip.\r\n --- \r\nCompany: Sample\nTitle: Analyst\nhttps://jobs.example/2";
  const [first, second] = parseVacancies(input);
  assert.equal(first.title, "Engineer");
  assert.deepEqual(first.skills, []);
  assert.equal(first.description, "# Engineer\n\nBuild --- test.\n\nShip.");
  assert.equal(second.title, "Analyst");
  assert.equal(second.company, "Sample");
  assert.equal(second.url, "https://jobs.example/2");
});

test("JobSpy CSV handles BOM, quoted headers, commas, doubled quotes and multiline descriptions", () => {
  const csv = '\uFEFF"id","site","job_url","job_url_direct","title","company","description","skills"\r\n'
    + '1,board,https://jobs.example/1,https://apply.example/1,"Engineer, Systems","Co ""X""","First line\r\n---\r\n<p>Use ""quotes"".</p>","Rust, SQL"\r\n'
    + '2,board,,https://apply.example/2,Analyst,,,\r\n';
  assert.deepEqual(parseVacancies(csv), [
    {title: "Engineer, Systems", company: 'Co "X"', description: 'First line\r\n---\r\n<p>Use "quotes".</p>',
      skills: ["Rust", "SQL"], url: "https://jobs.example/1"},
    {title: "Analyst", company: "", description: "", skills: [], url: "https://apply.example/2"},
  ]);
});

test("malformed CSV fails as a batch and identifies the field or record", () => {
  for (const [csv, expected] of [
    ["title,company\nDev,Example\nBad", /CSV record 3/],
    ['title,description\nDev,"missing end', /CSV record 2/],
    ['title,company\n"Dev"extra,Example', /CSV record 2/],
    ['title,company\nD"ev,Example', /CSV record 2/],
    ["title,company\n,Example", /Missing title/],
    ["company,job_url\nExample,", /title column/],
    ["title,title\nDev,Other", /must be unique/],
    ["title,company\n", /no vacancies/],
  ]) assert.throws(() => parseVacancies(csv), expected);
});

test("career-ops annotated pipeline keeps one editable draft per entry", () => {
  const input = "- [ ] https://jobs.example/dev | Example Co | Developer\n- [ ] https://jobs.example/ops | Another | Operations";
  assert.deepEqual(parseVacancies(input), [
    {title: "Developer", company: "Example Co", description: "", skills: [], url: "https://jobs.example/dev"},
    {title: "Operations", company: "Another", description: "", skills: [], url: "https://jobs.example/ops"},
  ]);
});

test("unsafe source URL is reported before any drafts are returned", () => {
  for (const value of ["javascript:alert(1)", "https://user:pass@jobs.example/", "https://jobs.example/a b", "file:///tmp/x"]) {
    assert.throws(() => parseVacancies("Developer\nURL: " + value), /Vacancy 1: enter an HTTP\(S\) URL/);
  }
});

test("limits apply to UTF-8 input and total vacancies in each format", () => {
  assert.throws(() => parseVacancies("Я".repeat(524289)), /1 MiB/);
  for (const input of ["Dev\n---\n".repeat(101), "title,company\n" + "Dev,Example\n".repeat(101),
    "- [ ] https://jobs.example/dev | Example | Developer\n".repeat(101)]) {
    assert.throws(() => parseVacancies(input), /100 vacancies/);
  }
  assert.equal(parseVacancies("title,description\n" + "Dev,Description\n".repeat(100)).length, 100);
  assert.throws(() => parseVacancies("\uFEFF\r\n\t"), /Paste vacancy text/);
});
