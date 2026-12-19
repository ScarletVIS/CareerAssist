import test from "node:test";
import assert from "node:assert/strict";
import {restoreInterest, vacancyInterest} from "../../desktop/components/application-interest.mjs";
import {composeDocument} from "../../desktop/components/documents.mjs";

const job = {title: "Backend Tech Lead (PHP / Laravel)", company: "Example",
  description: "Задачи:\n• Развивать микросервисную архитектуру.\n• Обрабатывать большие объёмы данных.\nТребования:\nЗнать PHP."};
const reason = "Мне особенно интересно развивать микросервисную архитектуру и обрабатывать большие объёмы данных.";
const cases = [
  {title: "API", action: "Добавил кеширование.", result: "Время ответа снизилось на 20%."},
  {title: "Поставка", action: "Настроил два раннера в GitLab."},
  {title: "База данных", result: "Расход ресурсов снизился с 80% до 30%."},
];

test("specific duties precede all three facts in a short letter", () => {
  const letter = composeDocument("letter", job, {name: "Вадим"}, cases, "ru");
  assert.ok(letter.includes("Example.\n\n" + reason + "\n\nИз моего опыта\n• "), letter);
  for (const story of cases) assert.ok(letter.includes(story.result || story.action));
  assert.ok(letter.length <= 600);
  const long = composeDocument("letter", job, {}, [{...cases[0], action: "Подробности ".repeat(40)}, ...cases.slice(1)], "ru");
  assert.ok(long.includes(reason) && long.includes("20%") && long.includes("30%") && long.length <= 600);
});

test("different postings with the same title and cases give different reasons", () => {
  const other = {...job, description: "Обязанности: Проектирование API; оптимизация запросов к PostgreSQL."};
  const letter = composeDocument("letter", other, {}, cases, "ru");
  assert.match(letter, /Меня интересуют проектирование API и оптимизация запросов к PostgreSQL\./);
  assert.doesNotMatch(letter, /микросервис|объёмы/);
  assert.equal(vacancyInterest({description: "Вам предстоит развивать биллинг."}, "ru"),
    "Мне особенно интересно развивать биллинг.");
  assert.equal(vacancyInterest({description: "What you'll do:\n- Design APIs\n- Improve search latency"}, "en"),
    "I'm especially interested in the opportunity to design APIs and improve search latency.");
});

test("no invented responsibilities from contact details, benefits or the applicant's cases", () => {
  const sparse = {...job, description: "Задачи:\nРаботать с @team\nУсловия:\nРазрабатывать личные проекты."};
  const letter = composeDocument("letter", sparse, {}, cases, "ru");
  assert.match(letter, /Мне особенно интересно работать с PHP и Laravel\./);
  assert.doesNotMatch(letter, /личные проекты|@team|микросервис/);
  assert.match(composeDocument("letter", {title: "Аналитик"}, {}, cases, "ru"), /Меня заинтересовала вакансия Аналитик/);
});

test("restore an omitted task before the facts, without duplicating an existing reason", () => {
  const old = "Здравствуйте!\n\nОткликаюсь на вакансию разработчика.\n\n• Ускорил API.";
  const revised = "Здравствуйте! Откликаюсь на вакансию разработчика.\n• Ускорил API.";
  const result = restoreInterest(old, revised, job, "ru");
  assert.ok(result.includes("разработчика.\n\n" + reason + "\n\n• Ускорил API."), result);
  assert.equal(restoreInterest(result, result, job, "ru"), result);
  const custom = "Мне интересны задачи по миграции биллинга.";
  assert.ok(restoreInterest(result.replace(reason, custom), revised, job, "ru").includes(custom));
  assert.throws(() => restoreInterest(old, revised + "x".repeat(508), job, "ru"), /600/);
});

test("generic application language is not a reason to drop specific responsibilities", () => {
  const source = "Здравствуйте!\n\nМеня заинтересовала вакансия разработчика.\n\n• Ускорил API.";
  for (const opening of ["Меня заинтересовала вакансия разработчика.", "Хочу откликнуться на вакансию разработчика."]) {
    const reply = "Здравствуйте!\n\n" + opening + "\n\n• Ускорил API.";
    assert.equal(restoreInterest(source, reply, job, "en"), reply.replace("•", reason + "\n\n•"));
  }
});

test("a lead can express interest in team responsibilities without copying the employer's voice", () => {
  const listing = {description: "Задачи:\n- Развивать нашу платформу\n- Проводить код-ревью\n- Работать в офисе"};
  assert.equal(vacancyInterest(listing, "ru"), "Мне особенно интересно развивать платформу и проводить код-ревью.");
  const english = {description: "Responsibilities: Lead our backend team."};
  const old = "Hello,\n\nI'm applying for the Backend Lead position.\n\n• Built an API.";
  assert.match(restoreInterest(old, old, english, "ru"), /I'm especially interested in the opportunity to lead the backend team/);
});
