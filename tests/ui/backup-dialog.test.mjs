import {test} from "node:test";
import assert from "node:assert/strict";
import {bindBackupDialog} from "../../desktop/components/backup-dialog.mjs";
import {text} from "../../desktop/i18n.mjs";

class Control extends EventTarget {
  showModal() { this.open = true; }
  close() { this.open = false; this.dispatchEvent(new Event("close")); }
  focus() { this.focused = true; }
}

function setup(respond) {
  const calls = [], notices = [], exports = [], nodes = new Map();
  const byId = id => {
    if (!nodes.has(id)) nodes.set(id, new Control());
    return nodes.get(id);
  };
  bindBackupDialog({
    byId, t: key => text("en", key),
    invoke: (name, args) => { calls.push([name, args]); return respond(name, args); },
    afterRestore: () => calls.push(["refresh"]),
    afterExport: () => exports.push(true),
    notice: value => notices.push(value)
  });
  const click = id => byId(id).onclick();
  click("open-backup");
  return {byId, click, calls, notices, exports};
}

const preview = {token: "picked-file", vacancies: 4, cases: 7, experience: 3, skills: 9, applications: 6, documents: 2};

test("выбор файла показывает состав копии, отмена удаляет ожидающее подтверждение", async () => {
  const {click, byId, calls} = setup(() => preview);
  await click("choose-backup");
  assert.equal(byId("backup-preview").hidden, false);
  assert.equal(byId("backup-cases").textContent, "7");
  assert.equal(byId("backup-experience").textContent, "3");
  assert.equal(byId("backup-documents").textContent, "2");
  assert.equal(byId("backup-applications").textContent, "6");
  assert.equal(byId("cancel-backup").focused, true);
  click("cancel-backup");
  click("open-backup");
  await click("confirm-backup");
  assert.equal(byId("backup-preview").hidden, true);
  assert.deepEqual(calls, [["choose_backup", undefined]]);
});

test("подтверждение использует проверенную копию ровно один раз и обновляет коллекцию", async () => {
  let finishRestore;
  const {click, byId, calls, notices} = setup(name => {
    if (name === "choose_backup") return preview;
    return new Promise(resolve => { finishRestore = resolve; });
  });
  await click("choose-backup");
  const saving = click("confirm-backup");
  await click("confirm-backup");
  assert.equal(byId("confirm-backup").disabled, true);
  assert.deepEqual(calls, [["choose_backup", undefined], ["restore_backup", {token: preview.token}]]);
  finishRestore({});
  await saving;
  assert.deepEqual(calls.at(-1), ["refresh"]);
  assert.equal(byId("backup-dialog").open, false);
  assert.deepEqual(notices, ["Collection restored"]);
});

test("ошибка восстановления оставляет выбор файла доступным и коллекцию не перезагружает", async () => {
  const {click, byId, calls, notices} = setup(name => {
    if (name === "choose_backup") return preview;
    throw new Error("write failed");
  });
  await click("choose-backup");
  await click("confirm-backup");
  assert.match(byId("backup-error").textContent, /write failed/);
  assert.equal(byId("backup-error").hidden, false);
  assert.equal(byId("choose-backup").disabled, false);
  assert.equal(byId("backup-options").hidden, false);
  assert.equal(calls.length, 2);
  assert.deepEqual(notices, []);
});

test("отмена системного диалога сохраняет коллекцию и не показывает сообщение об успехе", async () => {
  const {click, byId, notices, exports} = setup(name => name === "choose_backup" ? null : false);
  await click("choose-backup");
  await click("export-backup");
  assert.equal(byId("backup-preview").hidden, true);
  assert.equal(byId("backup-dialog").open, true);
  assert.deepEqual(notices, []);
  assert.deepEqual(exports, []);
});

test("успешный экспорт сообщает о сохранении копии", async () => {
  const {click, byId, exports} = setup(name => name === "export_backup");
  await click("export-backup");
  assert.equal(byId("backup-dialog").open, false);
  assert.deepEqual(exports, [true]);
});
