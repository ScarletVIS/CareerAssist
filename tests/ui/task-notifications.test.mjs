import assert from "node:assert/strict";
import test from "node:test";
import {readFileSync} from "node:fs";
import {bindTaskNotifications, siteNotification} from "../../desktop/components/task-notifications.mjs";

class Element extends EventTarget {
  children = [];
  attributes = {};
  open = false;
  style = {};
  offsetWidth = 352;
  bounds = {left: 13, top: 475, bottom: 515};

  constructor(tag) { super(); this.tag = tag; }
  append(...children) { this.children.push(...children); }
  prepend(child) { this.children.unshift(child); }
  replaceChildren(...children) { this.children = children; }
  setAttribute(name, value) { this.attributes[name] = value; }
  show() { this.open = true; }
  close() { this.open = false; }
  getBoundingClientRect() { return this.bounds; }
  closest() { return this.parentElement; }
  contains(target) { return target === this || this.children.some(child => child.contains(target)); }
  focus() { this.focused = true; }
}

function setup() {
  const nodes = new Map();
  const byId = id => {
    if (!nodes.has(id)) nodes.set(id, new Element(id));
    return nodes.get(id);
  };
  const trigger = byId("task-notifications");
  const dialog = byId("task-notifications-dialog");
  trigger.parentElement = new Element("sidebar");
  const view = Object.assign(new EventTarget(), {innerWidth: 900, innerHeight: 650});
  const doc = Object.assign(new EventTarget(), {defaultView: view, getElementById: byId, createElement: tag => new Element(tag)});
  dialog.ownerDocument = doc;
  const badge = byId("task-notifications-count");
  const list = byId("task-notifications-list");
  const empty = byId("task-notifications-empty");
  const close = byId("task-notifications-close");
  const update = byId("update-notification");
  const announcement = byId("update-announcement");
  const viewUpdate = byId("view-update");
  update.append(announcement, viewUpdate);
  dialog.append(close, update, empty, list);
  empty.hidden = false;
  list.hidden = true;
  let language = "en";
  const notifications = bindTaskNotifications({trigger, dialog, getLanguage: () => language});
  return {trigger, dialog, badge, list, empty, close, doc, view, notifications, update, announcement, viewUpdate, setLanguage(value) {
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
  trigger.onclick();
  assert.equal(dialog.open, false);
  notifications.push({title: ready});
  notifications.push({title: ["Whisper готов", "Whisper is ready"], collection: false});
  assert.equal(badge.textContent, "2");
  notifications.clear({keepGlobal: true});
  assert.equal(badge.textContent, "1");
  assert.deepEqual(list.children.map(row => row.children[0].children[0].textContent),
    ["Whisper is ready", "Update available"]);
});

test("notifications stay anchored above the bell and adapt to a short or narrow viewport", () => {
  const {trigger, dialog, list, view} = setup();
  list.scrollTop = 140;
  trigger.onclick();
  assert.equal(list.scrollTop, 0);
  assert.equal(trigger.attributes["aria-expanded"], "true");
  assert.deepEqual(dialog.style, {left: "13px", bottom: "181px", top: "auto", maxHeight: "461px"});
  trigger.bounds = {left: 13, top: 90, bottom: 130};
  trigger.parentElement.dispatchEvent(new Event("scroll"));
  assert.equal(dialog.style.top, "136px");
  assert.equal(dialog.style.bottom, "auto");
  view.innerWidth = 368;
  view.innerHeight = 350;
  view.dispatchEvent(new Event("resize"));
  assert.equal(dialog.style.left, "8px");
  assert.equal(dialog.style.maxHeight, "206px");
});

test("Escape and the close button return focus, outside clicks and tabbing away leave focus alone", () => {
  const {trigger, dialog, close, doc, setLanguage} = setup();
  trigger.onclick();
  const escape = Object.assign(new Event("keydown", {cancelable: true}), {key: "Escape"});
  doc.dispatchEvent(escape);
  assert.equal(escape.defaultPrevented, true);
  assert.equal(dialog.open, false);
  assert.equal(trigger.attributes["aria-expanded"], "false");
  assert.equal(trigger.focused, true);
  trigger.onclick();
  setLanguage("ru");
  assert.equal(close.attributes["aria-label"], "Закрыть уведомления");
  close.onclick();
  assert.equal(dialog.open, false);
  assert.equal(trigger.focused, true);
  for (const event of ["click", "focusin"]) {
    trigger.focused = false;
    trigger.onclick();
    doc.dispatchEvent(new Event(event));
    assert.equal(dialog.open, false);
    assert.equal(trigger.focused, false);
  }
});

test("the update is pinned above the scrollable list and the sidebar only has the bell and onboarding tools", () => {
  const html = readFileSync(new URL("../../desktop/index.html", import.meta.url), "utf8");
  const tools = html.split('class="sidebar-tools"')[1].split('class="sidebar-account"')[0];
  assert.deepEqual([...tools.matchAll(/<button [^>]*id="([^"]+)"/g)].map(match => match[1]),
    ["onboarding", "task-notifications"]);
  const dialog = html.split('<dialog id="task-notifications-dialog"')[1].split("</dialog>")[0];
  assert.match(dialog, /id="update-notification"[\s\S]*id="view-update"[\s\S]*id="task-notifications-list"/);
});

test("the pinned release survives new tasks and collection restores and is replaced or removed in place", () => {
  const {trigger, dialog, badge, list, empty, notifications, update, announcement, viewUpdate, setLanguage} = setup();
  let viewed = "";
  notifications.setUpdate({version: "1.2.3", open: () => { viewed = "old"; }});
  assert.equal(badge.textContent, "1");
  assert.equal(update.hidden, false);
  assert.equal(empty.hidden, true);
  assert.equal(list.hidden, true);
  trigger.onclick();
  assert.equal(badge.hidden, true);
  assert.match(announcement.textContent, /CareerAssist update available 1\.2\.3/);
  trigger.onclick();
  notifications.push({title: ready});
  notifications.setUpdate({version: "1.2.4", open: () => { viewed = "new"; }});
  notifications.push({title: failed});
  assert.equal(badge.textContent, "3");
  assert.equal(list.children.length, 2);
  notifications.clear({keepGlobal: true});
  assert.equal(badge.textContent, "1");
  assert.equal(empty.hidden, true);
  setLanguage("ru");
  assert.match(announcement.textContent, /Доступно обновление CareerAssist 1\.2\.4/);
  trigger.onclick();
  viewUpdate.onclick();
  assert.equal(viewed, "new");
  assert.equal(dialog.open, false);
  assert.equal(update.hidden, false);
  notifications.setUpdate(null);
  assert.equal(update.hidden, true);
  assert.equal(empty.hidden, false);
  assert.equal(badge.hidden, true);
});

test("CAPTCHA alerts distinguish account, public search and unsaved import actions", () => {
  const {notifications, badge, list, setLanguage} = setup();
  const opened = [];
  const notify = (provider, action) => notifications.push(siteNotification(
    {provider, action, event: "captcha"}, (...args) => opened.push(args)));
  for (const [provider, action] of [["hh", "sync"], ["linkedin", "browse"], ["hh", "search"], ["linkedin", "description"]]) {
    notify(provider, action);
    const [row] = list.children;
    assert.match(row.children[0].children[0].textContent, /CAPTCHA/);
    row.children.find(child => child.tag === "button").onclick();
  }
  assert.deepEqual(opened, [["settings", "hh"], ["settings", "linkedin"], ["scheduled-search"], ["scheduled-search"]]);
  assert.equal(badge.textContent, "4");
  setLanguage("ru");
  assert.match(list.children[0].children[0].children[1].textContent, /приостановлен/);
  notify("hh", "import");
  assert.ok(!list.children[0].children.some(child => child.tag === "button"));
  notify("linkedin", "connect");
  assert.match(list.children[0].children[0].children[1].textContent, /окне входа/);
  assert.equal(siteNotification({event: "429", provider: "hh"}), undefined);
});
