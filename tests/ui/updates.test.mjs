import assert from "node:assert/strict";
import test from "node:test";
import {bindUpdateDialog} from "../../desktop/components/updates.mjs";
import {text} from "../../desktop/i18n.mjs";

class Control extends EventTarget {
  showModal() { this.open = true; }
  close() { this.open = false; this.dispatchEvent(new Event("close")); }
  focus() { this.focused = true; }
}

function setup(respond, values = new Map()) {
  const nodes = new Map(), calls = [], notifications = [];
  function byId(id) {
    if (!nodes.has(id)) nodes.set(id, new Control());
    return nodes.get(id);
  }
  let lang = "en";
  const api = bindUpdateDialog({byId, language: () => lang, t: key => text(lang, key),
    storage: {getItem: key => values.get(key), setItem: (key, value) => values.set(key, value)},
    onNoticeChange: update => notifications.push(update),
    invoke: async (command, args) => { calls.push([command, args]); return respond(command, args); }});
  return {byId, calls, notifications, open: api.open, click: id => byId(id).onclick(), background: api.checkInBackground,
    language: value => {lang = value; api.render();}};
}

const available = version => ({currentVersion: "0.6.0", configured: true,
  update: {version, notes: "First line\n<b>Literal release notes</b>"}});

test("a background check announces a new release without opening a dialog or replacing a draft", async () => {
  let version = "0.7.0";
  const stored = new Map();
  const ui = setup(() => available(version), stored);
  const editor = ui.byId("editor");
  editor.showModal();
  editor.value = "Unsaved changes";
  await ui.background();
  assert.equal(editor.value, "Unsaved changes");
  assert.equal(editor.open, true);
  assert.ok(!ui.byId("update-dialog").open);
  assert.equal(ui.notifications[0].version, version);
  await ui.background();
  assert.equal(ui.notifications.length, 1);
  editor.close();
  assert.equal(ui.notifications[0].open(), true);
  assert.equal(ui.byId("update-notes").textContent, "First line\n<b>Literal release notes</b>");
  ui.click("defer-update");
  assert.equal(ui.notifications.at(-1), null);
  assert.equal(ui.notifications[0].open(), false);

  const nextLaunch = setup(() => available(version), stored);
  await nextLaunch.background();
  assert.equal(nextLaunch.notifications.length, 0);
  await nextLaunch.open();
  assert.match(nextLaunch.byId("update-status").textContent, /0\.7\.0/);
  assert.equal(nextLaunch.byId("prepare-update").hidden, false);
  nextLaunch.click("close-update");
  version = "0.7.1";
  await nextLaunch.background();
  assert.deepEqual(nextLaunch.notifications.map(update => update.version), ["0.7.1"]);
  assert.equal(nextLaunch.notifications.at(-1).open(), true);
});

test("opening a pending check reuses it and current and unconfigured states are explicit", async () => {
  let finish;
  const ui = setup(() => new Promise(resolve => {finish = resolve;}));
  const checking = ui.background();
  await ui.open();
  assert.equal(ui.calls.length, 1);
  assert.match(ui.byId("update-status").textContent, /Checking/);
  finish({currentVersion: "0.6.0", configured: false, update: null});
  await checking;
  assert.match(ui.byId("update-current").textContent, /0\.6\.0/);
  assert.match(ui.byId("update-status").textContent, /no update channel/);
  const second = ui.click("retry-update");
  finish({currentVersion: "0.6.0", configured: true, update: null});
  await second;
  assert.match(ui.byId("update-status").textContent, /latest version/);
  assert.equal(ui.notifications.length, 0);
  assert.equal(ui.byId("prepare-update").hidden, true);
});

test("installation requires a second action, keeps the shown version and waits for native restart", async () => {
  let finish;
  const ui = setup(command => command === "check_update" ? available("0.8.0") : new Promise(resolve => {finish = resolve;}));
  await ui.open();
  await ui.click("confirm-update");
  ui.click("prepare-update");
  assert.match(ui.byId("update-status").textContent, /Save your open drafts/);
  assert.equal(ui.byId("close-update").focused, true);
  ui.click("close-update");
  assert.equal(ui.calls.length, 1);
  ui.notifications.at(-1).open();
  ui.click("prepare-update");
  ui.language("ru");
  assert.match(ui.byId("update-status").textContent, /сохраните открытые черновики/);
  await ui.background();
  const installing = ui.click("confirm-update");
  await ui.click("confirm-update");
  ui.click("close-update");
  assert.equal(ui.byId("update-dialog").open, true);
  const escape = new Event("cancel", {cancelable: true});
  ui.byId("update-dialog").dispatchEvent(escape);
  assert.equal(escape.defaultPrevented, true);
  finish();
  await installing;
  await ui.click("confirm-update");
  assert.deepEqual(ui.calls, [["check_update", undefined], ["install_update", {version: "0.8.0"}]]);
});

test("network and installation errors allow a fresh check without installing on retry", async () => {
  let online = false;
  const ui = setup(command => {
    if (!online) throw "Сеть недоступна / Network unavailable";
    if (command === "install_update") throw new Error("Ошибка подписи / Invalid signature");
    return available("0.7.2");
  });
  await ui.background();
  assert.ok(!ui.byId("update-dialog").open);
  assert.equal(ui.notifications.length, 0);
  await ui.open();
  assert.equal(ui.byId("update-error").textContent, "Network unavailable");
  ui.language("ru");
  assert.equal(ui.byId("update-error").textContent, "Сеть недоступна");
  online = true;
  await ui.click("retry-update");
  ui.click("prepare-update");
  await ui.click("confirm-update");
  assert.equal(ui.byId("update-error").textContent, "Ошибка подписи");
  assert.equal(ui.byId("retry-update").hidden, false);
  await ui.click("retry-update");
  assert.equal(ui.byId("prepare-update").hidden, false);
  assert.equal(ui.calls.filter(([name]) => name === "install_update").length, 1);
  assert.deepEqual(ui.notifications.map(update => update?.version ?? null), ["0.7.2", null, "0.7.2"]);
});

test("an older release notification cannot open the dialog for a different version", async () => {
  let version = "0.7.0";
  const ui = setup(() => available(version));
  await ui.background();
  version = "0.7.1";
  await ui.background();
  assert.equal(ui.notifications[0].open(), false);
  assert.ok(!ui.byId("update-dialog").open);
  assert.equal(ui.notifications[1].open(), true);
  assert.match(ui.byId("update-status").textContent, /0\.7\.1/);
});

test("a release that is no longer offered is removed from the bell", async () => {
  let response = available("0.8.0");
  const ui = setup(() => response);
  await ui.background();
  response = {currentVersion: "0.6.0", configured: true, update: null};
  await ui.background();
  assert.equal(ui.notifications.at(-1), null);
  assert.equal(ui.notifications[0].open(), false);
  assert.ok(!ui.byId("update-dialog").open);
});
