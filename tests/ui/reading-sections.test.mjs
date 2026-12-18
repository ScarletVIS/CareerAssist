import test from "node:test";
import assert from "node:assert/strict";
import {composeDocument} from "../../desktop/components/documents.mjs";
import {readingSections} from "../../desktop/components/reading-sections.mjs";

const job = {title: "Backend", company: "Example", skills: ["Rust", "SQL"]};
const profile = {
  name: "Sam", location: "Berlin", workFormat: "Remote",
  summary: "I build services.", skills: ["Rust", "SQL"],
};
const sources = [
  {title: "Search", action: "Built indexing.\n\nTuned queries.", result: "Saved one hour."},
  {title: "Billing", action: "Added retries.", result: "Reduced errors."},
];

function assertContent(text, sections) {
  const visible = sections.map(s => (s.heading ? s.title + " " : "") + s.body).join(" ");
  const normalize = s => s.trim().replace(/\s+/g, " ");
  assert.equal(normalize(visible), normalize(text));
}

for (const lang of ["ru", "en"]) {
  test(lang + " résumé groups header lines and preserves source paragraphs under project headings", () => {
    const text = composeDocument("resume", job, profile, sources, lang);
    const result = readingSections(text, {kind: "resume", lang, sources});
    assertContent(text, result);
    assert.equal(result[0].body, "Sam\nBackend · Example\nBerlin\nRemote");
    assert.equal(result[0].heading, false);
    assert.equal(result[1].body, profile.summary);
    assert.deepEqual(result[2], {
      title: lang === "ru" ? "Навыки:" : "Skills:", body: "Rust, SQL", heading: true, level: 1,
    });
    assert.equal(result[3].title, lang === "ru" ? "Примеры из опыта" : "Selected experience");
    assert.equal(result[3].body, "");
    assert.deepEqual(result.filter(s => s.level === 2).map(s => s.title), ["Search", "Billing"]);
    assert.equal(result[4].body, "Built indexing.\n\nTuned queries.\nSaved one hour.");
  });

  test(lang + " application message keeps the greeting, case and signature separate", () => {
    const text = composeDocument("letter", job, profile, sources, lang);
    const result = readingSections(text, {kind: "letter", lang, sources});
    assertContent(text, result);
    assert.equal(result[0].body, lang === "ru" ? "Здравствуйте!" : "Hello,");
    assert.equal(result.at(-1).body, profile.name);
    assert.match(result.at(-3).body, /Built indexing\. Saved one hour\./);
    assert.doesNotMatch(text, /Billing|Added retries|Tuned queries/);
    assert.ok(result.every(section => !section.heading));
    assert.ok(!result.at(-1).heading);
  });
}

test("vacancy headings can be inline or on their own line in either language", () => {
  const text = "Backend\r\nТребования:\r\n• Rust\r\n• SQL\r\n\r\nБудет плюсом: Docker\r\nBenefits\r\nRemote\r\n\r\nFlexible hours";
  const result = readingSections(text, {kind: "vacancy", lang: "en"});
  assertContent(text, result);
  assert.deepEqual(result.map(s => s.title), ["Paragraph 1", "Требования:", "Будет плюсом:", "Benefits"]);
  assert.equal(result[1].body, "• Rust\n• SQL");
  assert.equal(result[3].body, "Remote\n\nFlexible hours");
});

test("a copied résumé without source metadata can still link to individual projects", () => {
  const text = "Примеры из опыта\n\nПоиск\nПереписал запрос.\n\nОтчёты\nСобрал данные.";
  const result = readingSections(text, {kind: "resume"});
  assertContent(text, result);
  assert.deepEqual(result.map(s => s.level), [1, 2, 2]);
});

test("plain paragraphs preserve line breaks, punctuation and literal markup without inferred headings", () => {
  const text = "Раздел: вводная\nhttps://example.org/path\n\n<em>текст</em>\n  отступ\n\nКонец";
  const result = readingSections(text, {kind: "text"});
  assertContent(text, result);
  assert.equal(result.length, 3);
  assert.ok(result.every(section => !section.heading));
  assert.equal(result[1].body, "<em>текст</em>\n  отступ");
  assert.equal(result[2].title, "Абзац 3");
  assert.deepEqual(readingSections("  \n\r\n"), []);
});

test("repeated blank lines inside a section and repeated headings keep their original order", () => {
  const text = "Задачи\nПроект A\n\n\nПроект B\nЗадачи\nПроект C";
  const result = readingSections(text, {kind: "vacancy"});
  assert.equal(result.length, 2);
  assert.equal(result[0].body, "Проект A\n\n\nПроект B");
  assert.equal(result[1].body, "Проект C");
  assertContent(text, result);
});

test("a contact appended after the last skill list stays outside of the skill tags", () => {
  const text = "Sam\n\nSkills: Rust, SQL\n\nsam@example.test";
  const result = readingSections(text, {kind: "resume", lang: "en"});
  assert.equal(result[1].body, "Rust, SQL");
  assert.equal(result[2].body, "sam@example.test");
  assertContent(text, result);
});
