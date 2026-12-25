import assert from "node:assert/strict";
import test from "node:test";
import {createAutoApplyHistory} from "../../desktop/components/auto-apply-history.mjs";

function setup(t, lang = "en", open) {
  class Element {
    children = [];
    attributes = {};
    constructor(tag) { this.tag = tag; }
    append(...children) { this.children.push(...children); }
    replaceChildren(...children) { this.children = children; }
    setAttribute(key, value) { this.attributes[key] = value; }
    tree() { return [this, ...this.children.flatMap(child => child.tree())]; }
  }
  const previous = globalThis.document;
  globalThis.document = {createElement: tag => new Element(tag)};
  t.after(() => { globalThis.document = previous; });
  const commands = [];
  const {element, update} = createAutoApplyHistory({lang, isCurrent: () => true,
    invoke(command, args) { commands.push([command, args]); return open?.(); }});
  const find = check => element.tree().find(check);
  const filter = name => find(node => node.tag === "button" && node.textContent === name);
  const rows = () => find(node => node.tag === "ul").children;
  return {commands, update, find, filter, rows};
}

const site = {title: "Developer", company: "Studio", attemptedAt: 1740000000,
  hhUrl: "https://hh.ru/vacancy/42", status: "hhOnly", message: "No external form"};
const post = {title: "Engineer", status: "uncertain", recipient: "@hiringexample", attemptedAt: 1700000000,
  message: "Доставка не подтверждена. / Verify delivery.", postUrl: "https://t.me/demo_jobs/14"};

test("merged activity shows newest first and keeps the chosen filter on refresh", t => {
  const ui = setup(t, "ru");
  ui.update("telegram", [post, {...post, attemptedAt: 1750000000}]);
  ui.update("external", [site]);
  const channels = () => ui.rows().map(row => row.tree().find(n => n.className === "auto-apply-channel").textContent);
  assert.deepEqual(channels(), ["Telegram", "Сайты", "Telegram"]);
  assert.equal(ui.filter("Все").attributes["aria-pressed"], "true");
  ui.filter("Сайты").onclick();
  assert.equal(ui.filter("Сайты").attributes["aria-pressed"], "true");
  assert.equal(ui.filter("Все").attributes["aria-pressed"], "false");
  assert.deepEqual(channels(), ["Сайты"]);
  const originalRow = ui.rows()[0];
  ui.update("telegram", []);
  ui.update("external", [{...site}]);
  assert.equal(ui.rows()[0], originalRow);
  ui.filter("Telegram").onclick();
  assert.equal(ui.rows()[0].textContent, "В журнале пока нет записей.");
  ui.update("telegram", [post]);
  assert.deepEqual(channels(), ["Telegram"]);
  assert(ui.find(n => n.textContent === "Доставка не подтверждена."));
  ui.filter("Все").onclick();
  assert.deepEqual(channels(), ["Сайты", "Telegram"]);
  assert.deepEqual(ui.commands, []);
});

test("only hh-only vacancies can open the official response page", async t => {
  const ui = setup(t);
  ui.update("external", [site]);
  const response = ui.find(item => item.textContent === "Open application on hh.ru");
  assert.equal(response.href, "https://hh.ru/applicant/vacancy_response?vacancyId=42");
  let prevented = false;
  await response.onclick({preventDefault() { prevented = true; }});
  assert.equal(prevented, true);
  assert.deepEqual(ui.commands.at(-1), ["external_apply_open_hh", {vacancyId: "42", response: true}]);
  await ui.find(n => n.textContent === "Developer · Studio").onclick({preventDefault() {}});
  assert.deepEqual(ui.commands.at(-1), ["external_apply_open_hh", {vacancyId: "42", response: false}]);
  for (const item of [{...site, hhUrl: "https://hh.ru.fake.example/vacancy/42"},
    {...site, status: "uncertain"}, {...site, status: "skipped"}]) {
    ui.update("external", [item]);
    assert.equal(ui.find(node => node.textContent === "Open application on hh.ru"), undefined);
    if (item.hhUrl !== site.hhUrl) assert.equal(ui.find(node => node.tag === "a"), undefined);
  }
});

test("Telegram shows recipient and delivery state, restricts links and reports open errors", async t => {
  const ui = setup(t, "en", () => { throw Error("Нет доступа. / Access denied."); });
  ui.update("telegram", [post, {...post, postUrl: "https://t.me.evil.example/demo_jobs/1", title: "Invalid link"}]);
  assert(ui.find(n => n.textContent?.includes("Submission unconfirmed · @hiringexample")));
  assert(ui.find(n => n.textContent === "Verify delivery."));
  assert.equal(ui.find(n => n.tag === "a" && n.textContent === "Invalid link"), undefined);
  await ui.find(n => n.tag === "a" && n.textContent === "Engineer").onclick({preventDefault() {}});
  assert.deepEqual(ui.commands.at(-1), ["telegram_apply_open_post", {url: post.postUrl}]);
  assert.equal(ui.find(n => n.attributes.role === "alert").textContent, "Access denied.");
});

test("unified activity distinguishes manual links and test outcomes from delivery", async t => {
  const ui = setup(t);
  const entry = {title: "QA", attemptedAt: 1740000000, status: "manual", provider: "geekjob",
    url: "https://geekjob.ru/vacancy/5", recipient: "https://jobs.example.org/5"};
  ui.update("unified", [entry, {...entry, status: "tested", recipient: "jobs@example.org"}]);
  ui.filter("Gmail and websites").onclick();
  assert.equal(ui.rows().length, 2);
  assert.ok(ui.find(n => n.textContent?.includes("GeekJob · Tested without sending · jobs@example.org")));
  await ui.find(n => n.textContent === "Open application website").onclick({preventDefault() {}});
  assert.deepEqual(ui.commands, [["unified_apply_open", {url: entry.recipient}]]);
  for (const recipient of ["javascript:alert(1)", "https://a@b.example/", "http://jobs.example.org"]) {
    ui.update("unified", [{...entry, recipient}]);
    assert.equal(ui.find(n => n.textContent === "Open application website"), undefined);
  }
});
