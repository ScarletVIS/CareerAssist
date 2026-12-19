import test from "node:test";
import assert from "node:assert/strict";
import {applicationMessage} from "../../desktop/components/application-message.mjs";

const job = {title: "Backend", company: "Example"};

test("each selected case gets a separate fact without skill prefixes", () => {
  const stories = [
    {action: "Ускорил поиск. Подробности.", result: "Время ответа снизилось до 0,4 с.", skills: ["Linux", "PostgreSQL"]},
    {action: "• Добавил повторную отправку событий через Kafka.\nДетали.", skills: ["Kafka"]},
    {result: "Деплой занимает 5 минут", skills: ["Docker"]},
  ];
  const text = applicationMessage(job, "Вадим", stories, ["postgresql", "Kafka", "Rust"], "ru");
  assert.deepEqual(text.split("\n").filter(line => line.startsWith("• ")), [
    "• Ускорил поиск. Время ответа снизилось до 0,4 с.",
    "• Добавил повторную отправку событий через Kafka.",
    "• Деплой занимает 5 минут.",
  ]);
  assert.match(text, /Здравствуйте!.*Backend.*Вадим$/s);
  assert.doesNotMatch(text, /PostgreSQL|Linux|Docker|Rust|Подробности|Детали|последние|Прикрепляю/);
  assert.ok(text.length <= 600);
});

test("all outcomes fit before longer actions and title-only fallbacks", () => {
  const stories = ["12.5%", "42%", "75%"].map((value, index) => ({
    title: "Project " + index, action: "Reworked " + "a long pipeline ".repeat(20) + "in production.",
    result: "Reduced latency for API " + index + " by " + value + ".",
  }));
  const text = applicationMessage(job, "Sam", stories, [], "en");
  for (const story of stories) assert.ok(text.includes(story.result));
  assert.doesNotMatch(text, /Project|…/);
  assert.ok(text.length <= 600);
});

test("use a short case title when its only sentence is too long, never drop a source silently", () => {
  const lengthy = "Overlong ".repeat(100) + "42.5%.";
  const story = {title: "Deployments", result: lengthy};
  const other = {action: "Built a .NET service.", result: "Built a .NET service."};
  const text = applicationMessage(job, "", [story, other], [], "en");
  assert.match(text, /• Deployments\n• Built a \.NET service\./);
  assert.equal(text.match(/Built/g).length, 1);
  assert.doesNotMatch(text, /Overlong/);
  assert.equal(applicationMessage(job, "", [{result: lengthy}, other], [], "en"), "");
  assert.equal(applicationMessage(job, "", [], [], "en"), "");
});

test("a single case retains the short prose format", () => {
  const story = {action: "Built a .NET service.", result: "Cut costs by 42.5%.", skills: ["C#"]};
  const text = applicationMessage(job, "Sam", [story], ["C#"], "en");
  assert.match(text, /I have experience with C#\. Built a \.NET service\. Cut costs by 42\.5%\./);
  assert.doesNotMatch(text, /•/);
});

test("actions without outcomes stay factual and are not labeled as achievements", () => {
  const stories = [
    {action: "Migrated SQL queries.", skills: ["SQL"]},
    {action: "Replaced the cache.", skills: ["sql", "Redis"]},
    {action: "Added retries.", skills: ["SQL", "Kafka"]},
  ];
  const text = applicationMessage(job, "", stories, ["SQL", "Redis", "Kafka"], "en");
  assert.match(text, /Examples of my work\n• Migrated SQL queries\.\n• Replaced the cache\.\n• Added retries\./);
  assert.doesNotMatch(text, /achievements|attached|Redis|Kafka/i);
});

test("short letter connects the role and three actual duties to two concrete achievements", () => {
  const vacancy = {title: "Backend Lead", company: "Example", description:
    "Обязанности: Разработка новых функций; развитие архитектуры приложений; рефакторинг критичных частей системы; тестирование API"};
  const cases = [
    {action: "Разделил монолит на модули.", result: "Команды смогли выпускать изменения независимо.", skills: ["DDD"]},
    {action: "Оптимизировал запросы.", result: "Нагрузка снизилась с 80% до 30%.", skills: ["SQL"]},
  ];
  const text = applicationMessage(vacancy, "Иван", cases, ["DDD", "SQL"], "ru");
  assert.ok(text.startsWith("Здравствуйте!\n\nОткликаюсь на вакансию Backend Lead в Example.\n\n" +
    "Меня интересуют разработка новых функций, развитие архитектуры приложений и рефакторинг критичных частей системы.\n\n" +
    "Мои достижения\n• Разделил монолит на модули. Команды смогли выпускать изменения независимо.\n" +
    "• Оптимизировал запросы. Нагрузка снизилась с 80% до 30%."), text);
  assert.doesNotMatch(text, /DDD|SQL|тестирование|последние|резюме/i);
  assert.ok(text.length <= 600);
});
