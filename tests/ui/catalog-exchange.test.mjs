import test from "node:test";
import assert from "node:assert/strict";
import {catalogExchange, catalogStatus, startCatalogExchange} from "../../desktop/components/catalog-exchange.mjs";

const account = {sessionId:"sample", lastSync:null, email:"user@example.test"};
const first = {id:4,title:"Analyst",company:"Example",skills:["SQL"],description:"Test"};
const local = {id:21,title:"Engineer",company:"Demo",description:"Local job",url:null};

test("exchange continues between views and publishes only the new outbox after importing the shared pages", async t => {
  const imports = [], posts = [];
  let updates = 0, cursor = null;
  const invoke = async (command, args) => {
    if (command === "catalog_open_login") return {...account};
    if (command === "catalog_synced") return 1730000000000;
    if (command === "catalog_outbox") {
      cursor = args.after;
      return args.after === null ? {cursor:20,items:[]} : {cursor:21,items:args.after===20?[local]:[]};
    }
    if (command === "catalog_list") return {lastPage:2,page:args.page,items:args.page === 1
      ? [first,{...first,id:5,skills:[]},{...first,id:6,linked:true,localId:11}]
      : [first,{...first,id:7,skills:[],localId:10}]};
    if (command === "catalog_import") { imports.push(args); return {existing:args.remoteId===7}; }
    if (command === "publish_vacancy") { posts.push(args); return {remoteId:100, existing:false}; }
    throw Error(command);
  };
  const stop = startCatalogExchange({invoke, onImported: () => updates++});
  t.after(stop);
  const state = catalogExchange(invoke);
  await state.signInViaWebsite("en");
  await state.sync();
  assert.equal(imports.length, 0);
  await state.enable();
  assert.equal(cursor,20);
  assert.deepEqual(imports.map(args => args.remoteId),[4,7]);
  assert.ok(imports.every(args => args.sessionId === account.sessionId && !("site" in args)));
  assert.equal(updates,1);
  assert.deepEqual(posts,[{sessionId:account.sessionId,item:local,retry:false}]);
  assert.deepEqual(state.result,{published:1,added:1,skipped:1,failed:0});
  await catalogExchange(invoke).sync();
  assert.equal(posts.length,1);
  assert.equal(cursor,21);
  await stop();
  assert.deepEqual(catalogStatus(invoke),{connected:true,enabled:false,email:account.email});
});

test("a stop waits for the active request and prevents further imports and publications", async () => {
  let finish;
  const calls = [];
  const invoke = async command => {
    if (command === "catalog_open_login") return {...account};
    calls.push(command);
    if (command === "catalog_outbox") return {cursor:0,items:[]};
    if (command === "catalog_list") return {page:1,lastPage:1,items:[first,{...first,id:5}]};
    if (command === "catalog_import") return new Promise(resolve => { finish = resolve; });
    throw Error(command);
  };
  const state = catalogExchange(invoke);
  await state.signInViaWebsite("en");
  const sync = state.enable();
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(state.sync(),sync);
  const stopped = state.disconnect();
  finish({existing:false});
  await stopped;
  assert.equal(state.lastSync,null);
  assert.deepEqual(calls,["catalog_outbox","catalog_list","catalog_import"]);
  assert.deepEqual(catalogStatus(invoke),{connected:false,enabled:false,email:""});
});

test("ambiguous publication is never retried by a later automatic pass", async t => {
  let posts = 0;
  const invoke = async (command,args) => {
    if (command === "catalog_open_login") return {...account};
    if (command === "catalog_synced") return 1730000000000;
    if (command === "catalog_outbox") return args.after === null ? {cursor:20, items:[]}
      : {cursor:21, items:args.after === 20 ? [local] : []};
    if (command === "catalog_list") return {items:[],page:1,lastPage:1};
    if (command === "publish_vacancy") { posts++; throw Error("Check the catalog"); }
    throw Error(command);
  };
  const state = catalogExchange(invoke);
  t.after(state.stop);
  await state.signInViaWebsite("en");
  await state.enable();
  assert.equal(state.result.failed,1);
  assert.equal(state.lastSync,null);
  await state.sync();
  assert.equal(posts,1);
  assert.equal(state.lastSync,1730000000000);
});

test("a later page continues on the next pass, while idle checks do not notify", async t => {
  const pages = [], notices = [];
  const invoke = async (command,args) => {
    if (command === "catalog_open_login") return {...account};
    if (command === "catalog_synced") return 1730000000000;
    if (command === "catalog_outbox") return {cursor:10,items:[]};
    if (command === "catalog_list") {
      pages.push(args.page);
      return {page:args.page,lastPage:7,items:args.page === 7 ? [first] : []};
    }
    if (command === "catalog_import") return {existing:false};
    throw Error(command);
  };
  const stop = startCatalogExchange({invoke, onComplete: result => notices.push(result)});
  t.after(stop);
  const state = catalogExchange(invoke);
  await state.signInViaWebsite("en");
  await state.enable();
  assert.deepEqual(pages,[1,2,3,4,5]);
  assert.equal(notices.length,0);
  await state.sync();
  assert.deepEqual(pages,[1,2,3,4,5,1,6,7]);
  assert.equal(notices[0].added,1);
});

test("a pending login survives navigation without a second browser request", async () => {
  let finish, opened = 0;
  const invoke = async command => {
    assert.equal(command, "catalog_open_login");
    opened++;
    return new Promise(resolve => { finish = resolve; });
  };
  const state = catalogExchange(invoke);
  const first = state.signInViaWebsite("en");
  state.changed = undefined;
  const reopened = catalogExchange(invoke);
  await reopened.signInViaWebsite("en");
  assert.equal(opened, 1);
  finish({...account});
  await first;
  assert.deepEqual(reopened.account, account);
  assert.equal(reopened.enabled, false);
});

test("a cancelled browser attempt revokes its late session without touching a later account", async () => {
  let finish;
  const calls = [];
  const state = catalogExchange(async (name, args) => {
    calls.push([name, args]);
    if (name === "catalog_open_login") {
      if (!finish) return new Promise(resolve => { finish = resolve; });
      return {...account};
    }
  });
  const first = state.signInViaWebsite("en");
  await state.cancelLogin();
  assert.deepEqual(calls[1], ["catalog_cancel_login", {attempt:calls[0][1].attempt}]);
  assert.ok(Number.isSafeInteger(calls[0][1].attempt) && calls[0][1].attempt > 0xffffffff);
  await state.signInViaWebsite("en");
  assert.ok(calls[2][1].attempt > calls[0][1].attempt);
  finish({email:"late@example.test", sessionId:"late", lastSync:null});
  await first;
  assert.deepEqual(calls.at(-1), ["catalog_logout",{sessionId:"late"}]);
  assert.deepEqual(state.account, account);
});

test("restart restores local account and sync time without granting publication consent", async t => {
  const calls = [];
  let saved = null;
  const invoke = async (command, args) => {
    calls.push([command,args]);
    if (command === "catalog_state") return saved && {...saved};
    if (command === "catalog_open_login") return saved = {...account};
    if (command === "catalog_outbox") return {cursor:1,items:[]};
    if (command === "catalog_list") return {page:1,lastPage:1,items:[]};
    if (command === "catalog_synced") return saved.lastSync = 1730000000123;
    throw Error(command);
  };
  const initial = catalogExchange(invoke);
  t.after(initial.stop);
  await initial.restore();
  assert.equal(initial.account, null);
  await initial.signInViaWebsite("en");
  await initial.enable();
  assert.equal(initial.lastSync, 1730000000123);
  assert.deepEqual(calls.at(-1), ["catalog_synced", {sessionId:account.sessionId}]);
  await initial.prepareRestore();
  calls.length = 0;
  const restarted = catalogExchange(invoke.bind(null));
  await restarted.restore();
  await restarted.sync();
  assert.deepEqual(calls, [["catalog_state", undefined]]);
  assert.equal(restarted.enabled, false);
  assert.equal(restarted.account.email, account.email);
  assert.equal(restarted.lastSync, 1730000000123);
  saved = null;
  await restarted.prepareRestore();
  await restarted.restore();
  assert.equal(restarted.account, null);
  assert.equal(restarted.lastSync, null);
});

test("a delayed account read or failure cannot replace a newer session", async () => {
  for (const outcome of ["success", "error"]) {
    let finish;
    const state = catalogExchange(async command => {
      if (command === "catalog_open_login") return {...account};
      return new Promise((resolve, reject) => {
        finish = () => outcome === "success" ? resolve({...account,sessionId:"old",lastSync:123}) : reject(Error("stale"));
      });
    });
    const read = state.restore();
    await state.signInViaWebsite("en");
    finish();
    await read;
    assert.deepEqual(state.account, account);
    assert.equal(state.restoreError, null);
    assert.equal(state.restoring, false);
    assert.equal(state.lastSync, null);
  }
});

test("restoring a backup waits for a late login to be revoked before reloading the account", async () => {
  let finish, revoke;
  const calls = [];
  const state = catalogExchange(async command => {
    calls.push(command);
    if (command === "catalog_open_login") return new Promise(resolve => { finish = resolve; });
    if (command === "catalog_logout") return new Promise(resolve => { revoke = resolve; });
    if (command === "catalog_state") return null;
    if (command !== "catalog_cancel_login") throw Error(command);
  });
  const login = state.signInViaWebsite("en");
  const restore = state.prepareRestore().then(state.restore);
  finish({...account});
  await new Promise(resolve => setImmediate(resolve));
  assert.deepEqual(calls, ["catalog_open_login","catalog_cancel_login","catalog_logout"]);
  revoke(true);
  await Promise.all([login, restore]);
  assert.equal(calls.at(-1), "catalog_state");
  assert.equal(state.account, null);
});

test("a failed sync timestamp write preserves the previous time and reports the local failure", async t => {
  const state = catalogExchange(async command => {
    if (command === "catalog_state") return {...account,lastSync:123};
    if (command === "catalog_outbox") return {cursor:42,items:[]};
    if (command === "catalog_list") return {lastPage:1,items:[]};
    if (command === "catalog_synced") throw Error("Cannot write local state");
    throw Error(command);
  });
  t.after(state.stop);
  await state.restore();
  await state.enable();
  assert.equal(state.lastSync, 123);
  assert.equal(state.error.message, "Cannot write local state");
});

test("a session that expires while stopping exchange is no longer shown as connected", async () => {
  let fail;
  const state = catalogExchange(async command => {
    if (command === "catalog_state") return {...account};
    if (command === "catalog_outbox") return {cursor:0,items:[]};
    if (command === "catalog_list") return new Promise((_, reject) => { fail = reject; });
    throw Error(command);
  });
  await state.restore();
  const sync = state.enable();
  await new Promise(resolve => setImmediate(resolve));
  const stop = state.stop();
  fail(Error("Sign in to jobAssist again."));
  await Promise.all([sync,stop]);
  assert.equal(state.account, null);
  assert.equal(state.error.message, "Sign in to jobAssist again.");
});

test("a failed local logout after cancellation restores the saved account for retry, never a later session", async () => {
  for (const reconnect of [false, true]) {
    let finish, fail;
    const calls = [];
    const late = {...account,sessionId:"late"};
    const state = catalogExchange(async (command, args) => {
      calls.push([command,args]);
      if (command === "catalog_open_login") return finish ? {...account} : new Promise(resolve => { finish = resolve; });
      if (command === "catalog_cancel_login") return;
      if (command === "catalog_logout") return fail ? true : new Promise((_,reject) => { fail = reject; });
      if (command === "catalog_state") return late;
      throw Error(command);
    });
    const login = state.signInViaWebsite("en");
    await state.cancelLogin();
    finish(late);
    await new Promise(resolve => setImmediate(resolve));
    assert.deepEqual(calls.at(-1), ["catalog_logout", {sessionId:"late"}]);
    if (reconnect) await state.signInViaWebsite("en");
    fail(Error("Local removal failed"));
    await login;
    assert.equal(calls.filter(([cmd]) => cmd === "catalog_state").length, reconnect ? 0 : 1);
    assert.deepEqual(state.account, reconnect ? account : late);
    assert.equal(state.error?.message, reconnect ? undefined : "Local removal failed");
    assert.equal(state.enabled, false);
    if (!reconnect) {
      await state.signOut();
      assert.deepEqual(calls.at(-1), ["catalog_logout", {sessionId:"late"}]);
      assert.equal(state.account, null);
    }
  }
});

test("an expired session stops background imports before the next vacancy", async t => {
  const calls = [];
  const state = catalogExchange(async command => {
    calls.push(command);
    if (command === "catalog_state") return {...account};
    if (command === "catalog_outbox") return {cursor:0,items:[]};
    if (command === "catalog_list") return {lastPage:1,items:[first,{...first,id:5}]};
    if (command === "catalog_import") throw Error("Sign in to jobAssist again.");
    throw Error(command);
  });
  t.after(state.stop);
  await state.restore();
  await state.enable();
  assert.equal(state.account, null);
  assert.deepEqual(calls, ["catalog_state","catalog_outbox","catalog_list","catalog_import"]);
});

test("logout starts before the active sync returns and a local failure remains retryable", async () => {
  for (const localError of [false, true]) {
    let finish, logouts = 0;
    const calls = [];
    const state = catalogExchange(async (command,args) => {
      calls.push([command,args]);
      if (command === "catalog_state") return {...account};
      if (command === "catalog_outbox") return {cursor:0,items:[]};
      if (command === "catalog_list") return new Promise(resolve => { finish = resolve; });
      if (command === "catalog_logout") {
        if (localError && !logouts++) throw Error("Local removal failed");
        return true;
      }
      throw Error(command);
    });
    await state.restore();
    const sync = state.enable();
    await new Promise(resolve => setImmediate(resolve));
    const logout = state.signOut();
    assert.deepEqual(calls.at(-1), ["catalog_logout",{sessionId:account.sessionId}]);
    assert.equal(state.enabled, false);
    finish({lastPage:1,items:[first]});
    await Promise.all([logout,sync]);
    assert.deepEqual(calls.map(([cmd]) => cmd), ["catalog_state","catalog_outbox","catalog_list","catalog_logout"]);
    if (localError) {
      assert.deepEqual(state.account, account);
      assert.equal(state.error.message, "Local removal failed");
      await state.signOut();
    }
    assert.equal(state.account, null);
    assert.equal(state.signingOut, false);
  }
});
