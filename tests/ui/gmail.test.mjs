import assert from "node:assert/strict";
import test from "node:test";
import {gmailSync, renderGmail} from "../../desktop/components/gmail.mjs";

test("Gmail timer and user check share one request and notify once, including after a failure", async () => {
  let calls = 0;
  const replies = [];
  const sync = gmailSync(async command => {
    assert.equal(command, "gmail_sync");
    if (++calls === 1) throw new Error("Disconnected");
    return {matched: 2};
  }, count => replies.push(count));
  await assert.rejects(sync(), /Disconnected/);
  await Promise.all([sync(), sync()]);
  assert.equal(calls, 2);
  assert.deepEqual(replies, [2]);
});

async function view(t, invoke, lang = "en") {
  class Element {
    children = [];
    append(...nodes) { this.children.push(...nodes); }
    setAttribute(name, value) { this[name] = value; }
  }
  const previous = globalThis.document;
  globalThis.document = {createElement: () => new Element()};
  t.after(() => { globalThis.document = previous; });
  const content = new Element();
  const refresh = await renderGmail({content, lang, toolbar: new Element(), invoke, isCurrent: () => true,
    sync: gmailSync(invoke, () => {})});
  const [account, , setup, actions, status, error] = content.children[0].children;
  const [connect, check, tracker, disconnect] = actions.children;
  return {account, setup, status, error, connect, check, tracker, disconnect, refresh};
}

test("Google sign-in opens the browser without file selection and starts one mailbox check", async t => {
  const calls = [];
  const invoke = async (command, ...args) => {
    assert.deepEqual(args, []);
    calls.push(command);
    if (command === "gmail_state" || command === "gmail_disconnect") return {connected: false, signInAvailable: true};
    return {connected: true, signInAvailable: true, email: "test@example.org", matched: 0, hasMore: true};
  };
  const {account, setup, status, connect, check, disconnect} = await view(t, invoke);
  assert.equal(connect.textContent, "Sign in with Google");
  assert.equal(connect.disabled, false);
  assert.doesNotMatch(setup.textContent, /JSON|Google Cloud/);
  assert.deepEqual(calls, ["gmail_state"]);
  assert.equal(check.hidden, true);
  await Promise.all([connect.onclick(), connect.onclick()]);
  assert.equal(account.textContent, "test@example.org");
  assert.equal(setup.hidden, true);
  assert.equal(connect.textContent, "Reconnect");
  assert.match(status.textContent, /partially checked/);
  await disconnect.onclick();
  assert.equal(check.hidden, true);
  assert.equal(setup.hidden, false);
  assert.deepEqual(calls, ["gmail_state", "gmail_connect", "gmail_sync", "gmail_disconnect"]);
});

test("an unconfigured build preserves an existing session and explains unavailable sign-in", async t => {
  const calls = [];
  const ui = await view(t, async command => {
    calls.push(command);
    const connected = command !== "gmail_disconnect";
    return {connected, email: "legacy@example.org", signInAvailable: connected};
  }, "ru");
  assert.equal(ui.connect.textContent, "Подключить заново");
  assert.equal(ui.connect.disabled, false);
  assert.equal(ui.check.disabled, false);
  assert.equal(ui.disconnect.disabled, false);
  await ui.disconnect.onclick();
  assert.equal(ui.connect.textContent, "Войти через Google");
  assert.equal(ui.connect.disabled, true);
  assert.equal(ui.setup.hidden, false);
  assert.match(ui.setup.textContent, /недоступен в этой сборке/);
  await ui.connect.onclick();
  assert.deepEqual(calls, ["gmail_state", "gmail_disconnect"]);
});

test("declining Google consent leaves sign-in available without syncing", async t => {
  const calls = [];
  const ui = await view(t, async command => {
    calls.push(command);
    if (command === "gmail_connect") throw Error("Вход отменён. / Sign-in cancelled.");
    return {connected: false, signInAvailable: true};
  });
  await ui.connect.onclick();
  assert.match(ui.error.textContent, /Sign-in cancelled/);
  assert.equal(ui.connect.disabled, false);
  assert.equal(ui.check.hidden, true);
  assert.deepEqual(calls, ["gmail_state", "gmail_connect"]);
});

test("a failed first mailbox check keeps the signed-in account and allows a retry", async t => {
  let checks = 0;
  const ui = await view(t, async command => {
    if (command === "gmail_sync" && ++checks === 1) throw Error("Could not check Gmail.");
    return {connected: command !== "gmail_state", email: "test@example.org", signInAvailable: true};
  });
  await ui.connect.onclick();
  assert.equal(ui.account.textContent, "test@example.org");
  assert.equal(ui.check.hidden, false);
  assert.equal(ui.check.disabled, false);
  assert.match(ui.error.textContent, /Could not check Gmail/);
  await ui.check.onclick();
  assert.equal(checks, 2);
  assert.equal(ui.error.textContent, "");
});
