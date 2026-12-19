import test from "node:test";
import assert from "node:assert/strict";
import {resumeCase} from "../../desktop/components/document-facts.mjs";
import {composeDocument} from "../../desktop/components/documents.mjs";

const monitoring = "Настроил мониторинг в Grafana.";
const load = "Потребление серверных ресурсов снизилось с 80% до 30%.";
const alerts = "Оповещения приходят в чат дежурного.";

test("unexplained resource savings are omitted independently of other monitoring outcomes", () => {
  for (const [action, result] of [[monitoring, load + " " + alerts], [monitoring + " " + load, alerts]]) {
    const item = resumeCase({title: "Мониторинг", action, result}, "ru");
    assert.equal(item.hint, "cause");
    assert.equal(item.action, monitoring);
    assert.equal(item.result, alerts);
  }
});

test("the full résumé preserves the actual fix from the same case without borrowing an explanation", () => {
  const first = {title: "Нагрузка", action: monitoring, result: load};
  const second = {title: "Заказы", action: "Оптимизировал запросы к таблице заказов.", result: "Заказы загружаются быстрее."};
  const build = () => composeDocument("resume", null, {}, [first, second], "ru");
  assert.doesNotMatch(build(), /80%/);
  first.action += " Нашёл повторные обращения к базе. Добавил кеширование.";
  assert.match(build(), /Нашёл повторные обращения к базе\. Добавил кеширование\.\nПотребление серверных ресурсов снизилось с 80% до 30%\./);
});

test("a follow-up note does not hide a completed fix or qualify an unverified measurement as a result", () => {
  const item = resumeCase({
    title: "Модуль избранного", problem: "В разных регионах отличались идентификаторы товаров.",
    action: "Нашёл причину ошибки с регионами.",
    result: "Исправил сопоставление товаров по артикулу. Сократил число ошибок на 70%.\nОткрыто:\n- Результат на деве пока не подтверждён.",
  }, "ru");
  assert.equal(item.result, "Исправил сопоставление товаров по артикулу.");
});

test("only past requirements become context, incomplete cases prompt for detail", () => {
  const item = resumeCase({problem: "Нужно было автоматизировать сборки.\nНужно прогнать тесты.",
    action: "Настроил два раннера в GitLab. После слияния изменения попадают на тестовый стенд."}, "ru");
  assert.equal(item.problem, "Нужно было автоматизировать сборки.");
  assert.match(item.action, /После слияния/);
  assert.equal(resumeCase({action: "Нашёл причину бага с регионами."}, "ru").hint, "outcome");
  assert.equal(resumeCase({action: "Оценил объём памяти для LLM.", result: "Инструмент предназначен для отдела качества."}, "ru").hint, "action");
});

test("a longer integration case keeps implementation, boundaries and a verified result", () => {
  const item = resumeCase({problem: "Сервис заказов ждал ответа CRM.", action:
    "Перевёл интеграцию на события.\nДобавил обработчик создания заказа.\nДобавил обработчик создания заказа.\nОткрыто:\n- Проверить доставку",
    result: "Изменения в CRM больше не требуют доработок сервиса заказов."}, "ru");
  assert.equal(item.action, "Перевёл интеграцию на события. Добавил обработчик создания заказа.");
  assert.match(item.result, /не требуют/);
});

test("a generic fix before an unverified follow-up needs more detail", () => {
  const item = resumeCase({title: "Перенос избранного в модули", action: "Нашёл причину бага с регионами.",
    result: "Исправил оба бага. Удаление работает по productId.\nОткрыто:\nРезультат на стенде не подтверждён."}, "ru");
  assert.equal(item.hint, "action");
  assert.doesNotMatch(item.result, /productId|Открыто/);
});

test("a late fix takes priority over setup details", () => {
  const item = resumeCase({action: monitoring + " Подключил логи. Собрал дашборд. Настроил алерты. Оптимизировал запросы.", result: load}, "ru");
  assert.match(item.action, /Оптимизировал запросы/);
  assert.equal(item.result, load);
});
