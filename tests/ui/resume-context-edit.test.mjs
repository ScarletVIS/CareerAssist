import test from "node:test";
import assert from "node:assert/strict";
import {documentEdit} from "../../desktop/components/document-edit.mjs";

const monitoring = "Метрики сервиса";
const deploy = "Доставка сборок";
const issue = "Пиковая нагрузка мешала обрабатывать заказы.";
const action = "Настроил мониторинг в Grafana. Нашёл повторные запросы и добавил кеширование.";
const outcome = "Потребление ресурсов снизилось с 80% до 30%.";
const details = [issue, action, outcome].join("\n");
const runners = "Настроил два раннера GitLab. После слияния изменений сборки автоматически попадают на тестовый стенд.";

function prepare(first = details) {
  const original = ["Примеры из опыта", monitoring, first, deploy, runners].join("\n\n");
  const edit = documentEdit(original, "resume", [{title: monitoring}, {title: deploy}]);
  return {original, ...edit, restore: reply => edit.review(reply).text};
}

test("an incomplete edit preserves just the affected case and keeps the other improvements", () => {
  const {original, text, restore} = prepare();
  const other = runners.replace("Настроил", "Подключил");
  for (const shortened of [
    details.replace(issue + "\n", ""),
    details.replace(action, "Настроил мониторинг в Grafana."),
    details.replace(outcome, "Потребление ресурсов снизилось."),
    details.replace(outcome, "Потребление ресурсов снизилось с 30% до 80%."),
    details.replace(action, "Настроил мониторинг. Изучил отчёт."),
    outcome,
  ]) {
    assert.equal(restore(text.replace(details, shortened).replace(runners, other)), original.replace(runners, other));
  }
  assert.equal(restore(text.replace(runners, "Настроил два раннера GitLab.")), original);
});

test("keep an observation distinct from causation, retaining supported edits", () => {
  const observation = "Подключил мониторинг в Grafana.\n" + outcome;
  const {original, text, restore, review} = prepare(observation);
  const invented = "Благодаря мониторингу потребление ресурсов снизилось с 80% до 30%.";
  assert.equal(restore(text.replace(outcome, invented)), original);
  const revised = "По данным Grafana, потребление ресурсов снизилось с 80% до 30%.";
  assert.equal(restore(text.replace(outcome, revised)), original.replace(outcome, revised));
  assert.deepEqual(review(text.replace("30%", "20%")), {
    text: original, changed: false, issues: [{title: monitoring, reason: "number"}],
  });
});

test("a rewrite may combine related sentences if it keeps the mechanism and result", () => {
  const {original, text, restore} = prepare();
  const concise = "Настроил мониторинг в Grafana, нашёл повторные запросы и добавил кеширование.";
  assert.equal(restore(text.replace(action, concise)), original.replace(action, concise));
});

test("keep a short technical explanation when it vanishes between setup and measurement", () => {
  const story = "Added service monitoring. Cached search results. Server load fell from 80% to 30%.";
  const {original, text, restore} = prepare(story);
  assert.equal(restore(text.replace("Cached search results. ", "")), original);
});

test("rewriting a fix as an investigation does not leave a metric without its explanation", () => {
  const line = "Настроил Grafana. Исправил запрос к БД.";
  const {original, text, restore} = prepare(line + "\n" + outcome);
  assert.equal(restore(text.replace("Исправил запрос к БД.", "Анализировал графики.")), original);
});

test("UI accepts ordinary copy edits, word counts and decorated markers without reformatting the rest", () => {
  const sources = [{title: "Деплой"}, {title: "Интеграции"}];
  const source = "Контакты\nEmail: user@example.org\n\nПримеры из опыта\n\nДеплой\nНастроил два раннера GitLab.\n\nИнтеграции\nДля telegram выбрал kafka.\nСообщения получают три потребителя.\n";
  const edit = documentEdit(source, "resume", sources);
  const answer = "Готово!\n**[[1]]**\r\nНастроил 2 раннера GitLab.\r\n\r\n[2]: Для Telegram выбрал Kafka. Сообщения получают 3 потребителя.";
  assert.deepEqual(edit.review(answer), {
    text: source.replace("два", "2").replace("telegram выбрал kafka.\n", "Telegram выбрал Kafka. ").replace("три", "3"),
    changed: true, issues: [],
  });
  assert.deepEqual(edit.review("```text\n" + edit.text + "\n```"), {text: source, changed: false, issues: []});
});

test("an altered number or unit leaves the original case and still offers other edits", () => {
  const details = "Сократил время ответа с 30 мс до 20 мс.";
  const {original, text, review} = prepare(details);
  for (const changed of ["30 с", "300 мс", "30%"]) {
    assert.deepEqual(review(text.replace("30 мс", changed).replace("Настроил", "Подключил")), {
      text: original.replace("Настроил", "Подключил"), changed: true,
      issues: [{title: monitoring, reason: "number"}],
    });
  }
  assert.equal(review(text.replaceAll("мс", "миллисекунд")).changed, true);
});

test("a missing marker cannot merge sections or discard a later independent improvement", () => {
  const source = "Примеры из опыта\n\nСборки\nСобрал образ.\n\nСеть\nНастроил маршруты.\n\nОтчёты\nДобавил экспорт.";
  const edit = documentEdit(source, "resume", ["Сборки", "Сеть", "Отчёты"].map(title => ({title})));
  const result = edit.review(edit.text.replace("[[2]]", "").replace("Добавил", "Реализовал"));
  assert.equal(result.text, source.replace("Добавил", "Реализовал"));
  assert.deepEqual(result.issues.map(i => i.title), ["Сборки", "Сеть"]);
  assert.equal(edit.review("Без маркеров").changed, false);
  assert.equal(edit.review(edit.text.replace("[[2]]", "[[1]]")).changed, false);
});

test("technology names match whole tokens across cases irrespective of case", () => {
  const source = "Примеры из опыта\n\nСобытия\nНастроил kafka.\n\nМетрики\nНастроил Grafana.";
  const edit = documentEdit(source, "resume", [{title: "События"}, {title: "Метрики"}]);
  const swapped = edit.review(edit.text.replace("kafka", "grafana").replace("Grafana", "Kafka"));
  assert.deepEqual(swapped.issues.map(i => i.reason), ["technology", "technology"]);
  assert.equal(swapped.text, source);
  assert.equal(edit.review(edit.text.replace("kafka", "Kafka")).changed, true);
});

test("an inflected noun keeps its context when the model rewrites the surrounding sentence", () => {
  const {text, review} = prepare("Контекст: node js, telegram api, kafka. Задача: есть три бота.");
  const wording = "Использовал Kafka в Node.js и Telegram API для трёх ботов.";
  const result = review(text.replace(/Контекст:.*бота\./, wording));
  assert.deepEqual(result.issues, []);
  assert.ok(result.text.includes(wording));
});

test("English sentence-initial verbs are not technologies", () => {
  const source = "Selected experience\n\nSearch\nBuilt a cache for orders.\n\nData\nDeveloped SQL queries.";
  const edit = documentEdit(source, "resume", [{title: "Search"}, {title: "Data"}]);
  assert.deepEqual(edit.review(edit.text.replace("Built", "Developed")).issues, []);
});
