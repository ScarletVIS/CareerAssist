import test from "node:test";
import assert from "node:assert/strict";
import {composeDocument} from "../../desktop/components/documents.mjs";
import {readingSections, resumePdfBlocks} from "../../desktop/components/reading-sections.mjs";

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
  test(lang + " résumé groups header lines and keeps selected facts under project headings", () => {
    const text = composeDocument("resume", job, profile, sources, lang);
    const result = readingSections(text, {kind: "resume", lang, sources});
    assertContent(text, result);
    assert.equal(result[0].body, "Sam\nBackend\nBerlin\nRemote");
    assert.equal(result[0].heading, false);
    assert.equal(result[1].body, profile.summary);
    assert.deepEqual(result[2], {
      title: lang === "ru" ? "Навыки:" : "Skills:", body: "Rust, SQL", heading: true, level: 1,
    });
    assert.equal(result[3].title, lang === "ru" ? "Примеры из опыта" : "Selected experience");
    assert.equal(result[3].body, "");
    assert.deepEqual(result.filter(s => s.level === 2).map(s => s.title), ["Search", "Billing"]);
    assert.equal(result[4].body, "Built indexing. Tuned queries.\nSaved one hour.");
  });

  test(lang + " résumé keeps profile contacts together and the summary separate", () => {
    const label = lang === "ru" ? "Контакты" : "Contact";
    const contacts = [
      {kind: "github", value: "https://github.com/example"},
      {kind: "linkedin", value: "https://linkedin.com/in/example"},
    ];
    const text = composeDocument("resume", job, {
      name: profile.name, summary: profile.summary, details: {contacts},
    }, [], lang);
    const parts = readingSections(text, {kind: "resume", lang});
    assertContent(text, parts);
    assert.equal(parts[1].title, label);
    assert.equal(parts[1].body, "GitHub: https://github.com/example\nLinkedIn: https://linkedin.com/in/example");
    assert.equal(parts[2].body, profile.summary);
    assert.deepEqual(resumePdfBlocks(text).map(block => block.style),
      ["title", "subtitle", "section", "body", "body", "body"]);
  });

  test(lang + " application message keeps the greeting, cases and signature separate", () => {
    const text = composeDocument("letter", job, profile, sources, lang);
    const result = readingSections(text, {kind: "letter", lang, sources});
    assertContent(text, result);
    assert.equal(result[0].body, lang === "ru" ? "Здравствуйте!" : "Hello,");
    assert.equal(result.at(-1).body, profile.name);
    assert.match(result.at(-3).body, /Built indexing\. Saved one hour\./);
    assert.match(result.at(-3).body, /Added retries\. Reduced errors\./);
    assert.doesNotMatch(text, /Billing|Tuned queries/);
    assert.ok(result.every(section => !section.heading));
    assert.ok(!result.at(-1).heading);
  });
}

test("adjacent cases keep distinct reader and PDF headings after typographic edits", () => {
  const stories = [{title: "Настройка AI-агентов"}, {title: "Kafka для Telegram-ботов"}];
  const text = [
    "Примеры из опыта", "Настройка AI-агентов", "Подключил мониторинг.",
    "«KAFKA» для  Telegram‑ботов:", "Настроил доставку сообщений.",
  ].join("\n");
  const parts = readingSections(text, {kind: "resume", sources: stories});
  assertContent(text, parts);
  assert.deepEqual(parts.map(s => s.level), [1, 2, 2]);
  assert.equal(parts[1].body, "Подключил мониторинг.");
  assert.equal(parts[2].body, "Настроил доставку сообщений.");
  assert.deepEqual(resumePdfBlocks(text, stories).slice(-2), [
    {style: "project", text: "«KAFKA» для  Telegram‑ботов:"},
    {style: "body", text: "Настроил доставку сообщений."},
  ]);
});

test("explicit Markdown headings separate renamed cases without inventing missing text", () => {
  const text = "## Selected experience\n**Search**\nBuilt indexing.\n\n### Payment retries\nAdded retries.\n\n## Education\nCollege";
  assert.deepEqual(resumePdfBlocks(text, sources), [
    {style: "section", text: "Selected experience"},
    {style: "project", text: "Search"},
    {style: "body", text: "Built indexing."},
    {style: "project", text: "Payment retries"},
    {style: "body", text: "Added retries."},
    {style: "section", text: "Education"},
    {style: "body", text: "College"},
  ]);
});

test("a shortened heading is recovered only for a uniquely matching missing case", () => {
  const stories = [{title: "AI-агенты"}, {title: "Подключение Kafka для Telegram-ботов"}];
  const text = "Примеры из опыта\n\nAI-агенты\nНастроил агентов.\n\nKafka для Telegram-ботов\nРазвернул брокер.";
  const parts = readingSections(text, {kind: "resume", sources: stories});
  assertContent(text, parts);
  assert.deepEqual(parts.map(s => s.title), ["Примеры из опыта", "AI-агенты", "Kafka для Telegram-ботов"]);
  assert.equal(resumePdfBlocks(text, stories).at(-2).style, "project");
  const ambiguous = [...stories, {title: "Обновление Kafka для Telegram-ботов"}];
  assert.equal(readingSections(text, {kind: "resume", sources: ambiguous}).length, 2);
});

test("ordinary paragraphs, bullets and partial matches are not project headings", () => {
  const text = "Selected experience\nSearch\nBuilt indexing.\n\nBilling metrics\nAdded billing support.\n• Billing\nC++";
  const stories = [...sources, {title: "C"}];
  const parts = readingSections(text, {kind: "resume", sources: stories});
  assertContent(text, parts);
  assert.deepEqual(parts.map(s => s.title), ["Selected experience", "Search"]);
  assert.equal(resumePdfBlocks(text, stories).filter(b => b.style === "project").length, 1);
});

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

test("inline stack and task labels stay in their case in the reader and PDF", () => {
  for (const [section, project, stack, task] of [
    ["Примеры из опыта", "Проект «Сигнал»", "Стек: Node.js, Telegram API, Kafka.", "Задачи: Доставка событий."],
    ["Selected experience", "Project “Relay”", "Tech stack: Node.js, Telegram API, Kafka.", "Responsibilities: Event delivery."],
  ]) {
    const body = [project, stack, task, "Kafka → Telegram API"].join("\n");
    const text = [section, "Notifications\n" + body, "Billing\nStack: SQL\nRetry failed payments."].join("\n\n");
    for (const metadata of [undefined, [{title: "Notifications"}, {title: "Billing"}]]) {
      const parts = readingSections(text, {kind: "resume", sources: metadata});
      assertContent(text, parts);
      assert.deepEqual(parts.map(p => p.title), [section, "Notifications", "Billing"]);
      assert.equal(parts[1].body, body);
      assert.deepEqual(resumePdfBlocks(text, metadata), [
        {style: "section", text: section}, {style: "project", text: "Notifications"},
        ...body.split("\n").map(text => ({style: "body", text})),
        {style: "project", text: "Billing"}, {style: "body", text: "Stack: SQL"},
        {style: "body", text: "Retry failed payments."},
      ]);
    }
  }
});

test("saved cases without a project line keep their stack attached even across blank lines", () => {
  const text = "Примеры из опыта\n\nУведомления\nСтек: Node.js, Telegram API, Kafka. События получают три бота.\n\nСтек технологий:\nDocker\n\nОбразование\nКолледж";
  for (const metadata of [[], [{title: "Уведомления"}]]) {
    const parts = readingSections(text, {kind: "resume", sources: metadata});
    assertContent(text, parts);
    assert.deepEqual(parts.map(s => s.title), ["Примеры из опыта", "Уведомления", "Образование"]);
    assert.equal(parts[1].body, "Стек: Node.js, Telegram API, Kafka. События получают три бота.\n\nСтек технологий:\nDocker");
  }
});

test("standalone stack sections and vacancy sections keep their own headings", () => {
  const text = "Стек: Node.js, Kafka\n\nЗадачи: Интеграции";
  for (const kind of ["resume", "vacancy"]) {
    const parts = readingSections(text, {kind, sources});
    assert.deepEqual(parts.map(s => s.title), ["Стек:", "Задачи:"]);
    assertContent(text, parts);
  }
  const saved = "Search\nStack: Rust\nEducation\nCollege\nStack: SQL";
  assert.deepEqual(resumePdfBlocks(saved, sources).map(b => b.style),
    ["project", "body", "section", "body", "section", "body"]);
  const pasted = "Selected experience\nSearch\nStack: Rust\nBuilt indexing.\n\nTech stack\nSQL";
  assert.deepEqual(resumePdfBlocks(pasted).map(b => b.style),
    ["section", "project", "body", "body", "section", "body"]);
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
