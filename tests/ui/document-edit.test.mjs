import test from "node:test";
import assert from "node:assert/strict";
import {documentEdit} from "../../desktop/components/document-edit.mjs";
import {composeDocument} from "../../desktop/components/documents.mjs";
import {documentCase} from "../../desktop/components/document-facts.mjs";
import {resumePdfBlocks} from "../../desktop/components/reading-sections.mjs";

const job = {title: "Backend Lead", company: "Sample Studio", description: "Задачи: Развитие архитектуры приложений"};
const profile = {name: "Ирина", workFormat: "remote", details: {contacts: [
  {kind: "github", value: "https://github.com/example"},
  {kind: "phone", value: " +000 ", primary: true},
  {kind: "linkedin", value: "https://linkedin.com/in/example"},
  {kind: "telegram", value: "@example"}, {kind: "email", value: "example@example.org"},
  {kind: "website", value: "https://example.org"}, {kind: "other", value: "Другой канал"},
  {kind: "phone", value: "+000"}, {kind: "other", value: "  "},
]}};
const cases = [
  {id: 1, title: "Настройка AI-агентов", action: "Подключила Sentry и Grafana. Выявила повторные запросы. Добавила кеширование.\nУбила процессы.",
    result: "Снизила нагрузку с 80% до 30%.\nТесты: 1102 зелёных\n**Открыто:**\n- Миграции на прод ещё не накатывали."},
  {id: 2, title: "Kafka для Telegram-ботов", action: "Настроила Kafka.\nPROJ-349: проверить",
    result: "События получают три сервиса.\nНужно обновить приложение."},
];

test("new résumés include all profile contacts once, with the primary first, and implementation details without work logs", () => {
  const draft = composeDocument("resume", job, profile, cases, "ru");
  assert.ok(draft.startsWith("Ирина\n\nBackend Lead\n\nУдалённо\n\nКонтакты\nТелефон: +000\nGitHub:"));
  for (const {value} of profile.details.contacts) {
    if (value.trim()) assert.equal(draft.split("\n").filter(line => line.endsWith(": " + value.trim())).length, 1);
  }
  assert.doesNotMatch(draft, /Sample Studio|процессы|Тесты|1102|Открыто|Миграции|PROJ|Нужно/);
  assert.match(draft, /Выявила повторные запросы\. Добавила кеширование\.\nСнизила нагрузку с 80% до 30%/);
  assert.match(cases[0].result, /Открыто/);
});

test("a résumé edit keeps the header, contact details and exact project titles local", () => {
  const draft = composeDocument("resume", job, profile, cases, "ru");
  const edit = documentEdit(draft, "resume", cases);
  assert.doesNotMatch(edit.text, /Ирина|Backend Lead|github|example|000|Telegram|AI-агентов|PROJ|Открыто/);
  assert.match(edit.text, /^\[\[1\]\]\nПодключила/);
  assert.deepEqual(edit.review(edit.text), {text: draft, issues: [], changed: false});
  const proposal = edit.review(edit.text.replace("Настроила Kafka", "Внедрила Kafka")).text;
  assert.match(proposal, /Контакты\nТелефон: \+000/);
  const pdf = resumePdfBlocks(proposal, cases);
  assert.deepEqual(pdf.filter(item => item.style === "project").map(item => item.text), cases.map(item => item.title));
  assert.equal(pdf.at(-2).text, "Внедрила Kafka.");
  for (const answer of [edit.text.replace("[[2]]", ""), edit.text.replace("[[2]]", "[[1]]"),
    edit.text.replace("Sentry", "Kafka"), edit.text.replace("80%", "93%"), edit.text + "\nОткрыто:\n- Прод",
    edit.text + "\nWEB-123", edit.text.replace("[[2]]", "[[2]]\nKafka для Telegram-ботов")]) {
    const result = edit.review(answer);
    assert.ok(result.issues.length);
    assert.equal(result.changed, false);
    assert.equal(result.text, draft);
  }
});

test("a profile-only résumé can be edited without sharing the contacts", () => {
  const draft = composeDocument("resume", null, {...profile, summary: "Разрабатываю API."}, [], "en");
  const edit = documentEdit(draft, "resume");
  assert.doesNotMatch(edit.text, /example|000/);
  assert.match(edit.review(edit.text).text, /Contact\nPhone: \+000/);
});

test("old work logs require review before AI and notes cannot pass as accomplishments", () => {
  for (const note of ["Открыто:\nМиграции", "Пока не проверено", "PROJ-23", "TODO: deploy",
    "Tests: 103 passed", "Next steps:\nShip", "Результат на деве не подтверждён."]) {
    assert.equal(documentCase({title: "Тест", result: note}, "ru"), null, note);
    assert.throws(() => documentEdit(note, "resume"), /заметки/);
  }
  assert.equal(documentCase({title: "PROJ-23", action: "Deployed"}, "en"), null);
  assert.equal(documentCase({action: "42.5% faster."}, "en").action, "42.5% faster.");
});

test("letters have motivation, selected achievements and no private notes or invented attachment", () => {
  const letter = composeDocument("letter", job, profile, cases, "ru");
  assert.match(letter, /Backend Lead в Sample Studio/);
  assert.match(letter, /Меня интересует развитие архитектуры приложений/);
  assert.match(letter, /Мои достижения\n• Добавила кеширование\. Снизила нагрузку с 80% до 30%\.\n• Настроила Kafka/);
  assert.doesNotMatch(letter, /Контакты|example|PROJ|Открыто|последние|Прикрепляю/);
  const edit = documentEdit(letter, "letter", cases);
  assert.equal(edit.review(letter).text, letter);
  assert.throws(() => edit.review(letter + "\nПрикрепляю резюме."), /изменил/);
});

test("later caveats qualify earlier metrics, technical standards are not tracker IDs", () => {
  for (const result of ["Снизила нагрузку на 30%.\nРезультат пока не подтверждён.", "30% faster.\nNot yet verified."]) {
    const item = documentCase({title: "API", action: "Поддержала UTF-8 и SHA-256.", result}, "ru");
    assert.equal(item.action, "Поддержала UTF-8 и SHA-256.");
    assert.equal(item.result, "");
  }
});

test("AI cannot merge examples or swap measured results in a letter", () => {
  const original = "Мои достижения\n• Снизила задержку на 30%.\n• Сократила число ошибок на 70%.";
  const edit = documentEdit(original, "letter");
  assert.throws(() => edit.review(original.split("\n• Сократила")[0]), /структуру/);
  assert.throws(() => edit.review(original.replace("30%", "70%").replace("ошибок на 70%", "ошибок на 30%")), /структуру/);
  assert.equal(edit.review(original.replaceAll("•", "-")).text, original.replaceAll("•", "-"));
});

test("linked project labels stay local through AI editing and keep their position in the PDF", () => {
  for (const [lang, label] of [["ru", "Проект «Портал №5»"], ["en", "Project “Портал №5”"]]) {
    const stories = [{...cases[0], projectName: "Портал №5"}, cases[1]];
    const source = composeDocument("resume", null, profile, stories, lang);
    assert.ok(source.includes(stories[0].title + "\n" + label + "\n"));
    const edit = documentEdit(source, "resume", stories);
    assert.doesNotMatch(edit.text, /Портал|№5/);
    const reviewed = edit.review(edit.text.replace("Подключила", "Настроила"));
    assert.equal(reviewed.text, source.replace("Подключила", "Настроила"));
    assert.deepEqual(reviewed.issues, []);
    const blocks = resumePdfBlocks(reviewed.text, stories);
    const first = blocks.findIndex(item => item.style === "project");
    assert.deepEqual(blocks[first + 1], {style: "body", text: label});
    assert.equal(edit.review(edit.text.replace("Подключила", "Проект «Другой»\nПодключила")).changed, false);
  }
});

test("a local project code is not a work note but ticket references in the body are still blocked", () => {
  const stories = [{title: "Оплата"}];
  const source = "Примеры из опыта:\nОплата\nПроект «CRM-2026»\nНастроил интеграцию.";
  const edit = documentEdit(source, "resume", stories);
  assert.doesNotMatch(edit.text, /CRM-2026/);
  assert.equal(edit.review(edit.text.replace("Настроил", "Подключил")).text, source.replace("Настроил", "Подключил"));
  assert.throws(() => documentEdit(source + "\nИсправил BUG-123", "resume", stories), /рабочие заметки/);
  assert.throws(() => documentEdit(source + "\nПроект «BUG-123»", "resume", stories), /рабочие заметки/);
});

test("a project already named by the case title is not repeated or added to a letter", () => {
  for (const title of ["Проект «Клен»", "Проект Клен", "Project “Клен”", "Клен"]) {
    const stories = [{...cases[1], title, projectName: "Клен"}];
    const text = composeDocument("resume", job, profile, stories, "ru");
    assert.equal(text.split("Клен").length, 2);
    assert.equal(resumePdfBlocks(text, stories).filter(block => block.style === "project").length, 1);
  }
  const story = {...cases[1], projectName: cases[1].title};
  assert.doesNotMatch(composeDocument("resume", job, profile, [story], "ru"), /Проект «/);
  story.projectName = "Название проекта";
  assert.doesNotMatch(composeDocument("letter", job, profile, [story], "ru"), /Название проекта/);
});
