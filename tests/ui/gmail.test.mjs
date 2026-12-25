import assert from "node:assert/strict";
import test from "node:test";
import {gmailSync, renderGmail, renderGmailSettings} from "../../desktop/components/gmail.mjs";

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

async function view(t, invoke, lang = "en", manage = true) {
  class Element {
    children = [];
    append(...nodes) { this.children.push(...nodes); }
    setAttribute(name, value) { this[name] = value; }
  }
  const previous = globalThis.document;
  globalThis.document = {createElement: () => new Element()};
  t.after(() => { globalThis.document = previous; });
  const content = new Element();
  const navigation = [];
  const context = {content, lang, toolbar: new Element(), invoke, isCurrent: () => true,
    sync: gmailSync(invoke, () => {}), openSettings: () => navigation.push("settings"),
    openReplies: () => navigation.push("replies"), openTracker: () => navigation.push("tracker")};
  if (manage) {
    const refresh = await renderGmailSettings(context);
    const [account, , setup, actions, status, error] = content.children;
    const [connect, disconnect, replies, readOnly] = actions.children;
    return {account, setup, status, error, connect, disconnect, replies, readOnly, refresh, navigation,
      policy: content.children[1].children.at(-1)};
  }
  const refresh = await renderGmail(context);
  const [account, , actions, status, error] = content.children[0].children;
  const [check, tracker, settings] = actions.children;
  return {account, status, error, actions, check, tracker, settings, refresh, navigation};
}

test("Gmail replies points to settings when disconnected and only offers checks and navigation when connected", async t => {
  const calls = [];
  const ui = await view(t, async command => {
    calls.push(command);
    return command === "gmail_state" ? {connected: false, signInAvailable: true}
      : {connected: true, email: "test@example.org", lastSync: 100, matched: 2};
  }, "en", false);
  assert.equal(ui.account.textContent, "Mailbox disconnected");
  assert.deepEqual(ui.actions.children.filter(el => !el.hidden).map(el => el.textContent), ["Connect Gmail in Settings"]);
  ui.settings.onclick();
  assert.deepEqual(ui.navigation, ["settings"]);
  assert.deepEqual(calls, ["gmail_state"]);
  ui.refresh({connected: true, email: "test@example.org", signInAvailable: true});
  assert.deepEqual(ui.actions.children.map(el => el.textContent), ["Check now", "Open tracker", "Gmail settings"]);
  assert.equal(ui.check.hidden, false);
  await ui.check.onclick();
  assert.match(ui.status.textContent, /New replies — 2/);
  ui.tracker.onclick();
  ui.settings.onclick();
  assert.deepEqual(ui.navigation, ["settings", "tracker", "settings"]);
  assert.deepEqual(calls, ["gmail_state", "gmail_sync"]);
});

test("Gmail shows the localized privacy policy before Google sign-in", async t => {
  for (const [lang, path] of [["ru", "/privacy/"], ["en", "/en/privacy/"]]) {
    const {policy} = await view(t, async () => ({connected: false, signInAvailable: true}), lang);
    assert.equal(policy.href, "https://homeassistjob.com" + path);
  }
});

test("Google sign-in opens the browser without file selection and starts one mailbox check", async t => {
  const calls = [];
  const invoke = async (command, ...args) => {
    assert.deepEqual(args, []);
    calls.push(command);
    if (command === "gmail_state" || command === "gmail_disconnect") return {connected: false, signInAvailable: true};
    return {connected: true, signInAvailable: true, email: "test@example.org", matched: 0, hasMore: true};
  };
  const {account, setup, status, connect, replies, disconnect} = await view(t, invoke);
  assert.equal(connect.textContent, "Sign in with Google");
  assert.equal(connect.disabled, false);
  assert.doesNotMatch(setup.textContent, /JSON|Google Cloud/);
  assert.deepEqual(calls, ["gmail_state"]);
  assert.equal(replies.hidden, true);
  await Promise.all([connect.onclick(), connect.onclick()]);
  assert.equal(account.textContent, "test@example.org");
  assert.equal(setup.hidden, true);
  assert.equal(connect.textContent, "Reconnect");
  assert.match(status.textContent, /partially checked/);
  await disconnect.onclick();
  assert.equal(replies.hidden, true);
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
  assert.equal(ui.replies.disabled, false);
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
  assert.equal(ui.replies.hidden, true);
  assert.deepEqual(calls, ["gmail_state", "gmail_connect"]);
});

test("Gmail shows send access and allows an explicit return to read-only mode", async t => {
  const connections = [];
  let canSend = true;
  const ui = await view(t, async (command, args) => {
    if (command === "gmail_connect") {
      connections.push(args);
      canSend = args.send;
    }
    return {connected: true, canSend, signInAvailable: true, email: "demo@example.org"};
  });
  assert.equal(ui.setup.hidden, false);
  assert.match(ui.setup.textContent, /sending applications/);
  await ui.connect.onclick();
  assert.equal(ui.readOnly.hidden, false);
  await ui.readOnly.onclick();
  assert.equal(ui.readOnly.hidden, true);
  assert.deepEqual(connections, [{send: true}, {send: false}]);
});

test("a failed first mailbox check keeps the signed-in account and allows a retry", async t => {
  let checks = 0;
  const invoke = async command => {
    if (command === "gmail_sync" && ++checks === 1) throw Error("Could not check Gmail.");
    return {connected: command !== "gmail_state" || checks > 0, email: "test@example.org", signInAvailable: true};
  };
  const ui = await view(t, invoke);
  await ui.connect.onclick();
  assert.equal(ui.account.textContent, "test@example.org");
  assert.equal(ui.replies.hidden, false);
  assert.equal(ui.replies.disabled, false);
  assert.match(ui.error.textContent, /Could not check Gmail/);
  ui.replies.onclick();
  assert.deepEqual(ui.navigation, ["replies"]);
  const replies = await view(t, invoke, "en", false);
  assert.equal(replies.check.hidden, false);
  await replies.check.onclick();
  assert.equal(checks, 2);
  assert.equal(replies.error.textContent, "");
});
