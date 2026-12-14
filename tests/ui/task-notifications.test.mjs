import assert from "node:assert/strict";
import test from "node:test";
import {bindTaskNotifications} from "../../desktop/components/task-notifications.mjs";

class Element {
  children = [];
  attributes = {};
  open = false;

  constructor(tag) { this.tag = tag; }
  append(...children) { this.children.push(...children); }
  prepend(child) { this.children.unshift(child); }
  replaceChildren(...children) { this.children = children; }
  setAttribute(name, value) { this.attributes[name] = value; }
  showModal() { this.open = true; }
  close() { this.open = false; }
}

function setup() {
  const nodes = new Map();
  const byId = id => {
    if (!nodes.has(id)) nodes.set(id, new Element(id));
    return nodes.get(id);
  };
  const trigger = byId("task-notifications");
  const dialog = byId("task-notifications-dialog");
  dialog.ownerDocument = {getElementById: byId, createElement: tag => new Element(tag)};
  const badge = byId("task-notifications-count");
  const list = byId("task-notifications-list");
  const empty = byId("task-notifications-empty");
  empty.hidden = false;
  list.hidden = true;
  let language = "en";
  const notifications = bindTaskNotifications({trigger, dialog, getLanguage: () => language});
  return {trigger, dialog, badge, list, empty, notifications, setLanguage(value) {
    language = value;
    notifications.refreshLanguage();
  }};
}

const ready = ["Вопросы к собеседованию готовы", "Interview questions are ready"];
const failed = ["Не удалось подобрать вопросы", "Could not generate questions"];

test("bell counts completions, displays the latest first and opens their destination", () => {
  const {trigger, dialog, badge, list, empty, notifications} = setup();
  assert.equal(empty.textContent, "No notifications yet.");
  assert.equal(badge.hidden, true);

  let opened = false;
  notifications.push({title: failed, detail: "QA engineer"});
  notifications.push({title: ready, detail: "Backend developer", open: () => {
    assert.equal(dialog.open, false);
    opened = true;
  }});
  assert.equal(badge.hidden, false);
  assert.equal(badge.textContent, "2");
  assert.equal(trigger.attributes["aria-label"], "Notifications, 2 unread");

  trigger.onclick();
  assert.equal(dialog.open, true);
  assert.equal(badge.hidden, true);
  assert.equal(empty.hidden, true);
  assert.equal(list.hidden, false);
  const [latest, first] = list.children;
  assert.equal(latest.children[0].children[0].textContent, ready[1]);
  assert.equal(latest.children[0].children[1].textContent, "Backend developer");
  assert.equal(first.children[0].children[0].textContent, failed[1]);
  assert.equal(first.children.some(child => child.tag === "button"), false);
  latest.children.find(child => child.tag === "button").onclick();
  assert.equal(opened, true);

  trigger.onclick();
  assert.equal(list.children.length, 2);
  assert.equal(badge.hidden, true);
});

test("updates the open list, localizes previous events and clears stale notifications", () => {
  const {trigger, badge, list, empty, notifications, setLanguage} = setup();
  trigger.onclick();
  notifications.push({title: ready, detail: ["Добавлено — 2", "Added — 2"], open() {}});
  assert.equal(badge.hidden, true);
  const [row] = list.children;
  const action = row.children.find(child => child.tag === "button");
  assert.equal(row.children[0].children[1].textContent, "Added — 2");
  setLanguage("ru");
  assert.equal(trigger.attributes["aria-label"], "Уведомления");
  assert.equal(row.children[0].children[0].textContent, ready[0]);
  assert.equal(row.children[0].children[1].textContent, "Добавлено — 2");
  assert.match(action.attributes["aria-label"], /Добавлено — 2/);
  assert.equal(action.textContent, "Открыть");
  notifications.clear();
  assert.equal(empty.textContent, "Пока нет уведомлений.");
  assert.equal(empty.hidden, false);
  assert.equal(list.hidden, true);
  assert.deepEqual(list.children, []);
});

test("clearing collection notices retains the unread status of global tasks", () => {
  const {trigger, dialog, badge, list, notifications} = setup();
  notifications.push({title: ["Обновление доступно", "Update available"], collection: false});
  trigger.onclick();
  dialog.close();
  notifications.push({title: ready});
  notifications.push({title: ["Whisper готов", "Whisper is ready"], collection: false});
  assert.equal(badge.textContent, "2");
  notifications.clear({keepGlobal: true});
  assert.equal(badge.textContent, "1");
  assert.deepEqual(list.children.map(row => row.children[0].children[0].textContent),
    ["Whisper is ready", "Update available"]);
});
