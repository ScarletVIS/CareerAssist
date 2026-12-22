import assert from "node:assert/strict";
import test from "node:test";
import {catalogExchange} from "../../desktop/components/catalog-exchange.mjs";
import {catalogV3Exchange} from "../../desktop/components/catalog-v3-exchange.mjs";

const fiveMinutes = 300_000;
const result = {imported:1,published:1,skipped:0,more:false};

async function fixture(t, respond) {
  const calls = [];
  const invoke = async (command, args) => {
    calls.push([command,args]);
    if (command === "catalog_v3_status") return {available:true,connected:true,enabled:false,automatic:false};
    if (command === "catalog_v3_logout") return;
    if (command === "catalog_open_login") return {sessionId:"v2"};
    return respond(command,args);
  };
  const exchange = catalogV3Exchange(invoke);
  t.after(exchange.prepareRestore);
  await exchange.refresh();
  return {calls, invoke, exchange, v2: catalogExchange(invoke)};
}

test("one action grants both permissions once, and stopping revokes them while keeping sign-in", async t => {
  t.mock.timers.enable({apis:["setTimeout","Date"]});
  const {calls, exchange} = await fixture(t, command => {
    if (command === "catalog_v3_sync") return result;
  });
  const start = exchange.setExchange(true);
  assert.equal(exchange.setExchange(true), start);
  await start;
  assert.deepEqual(calls.slice(1), [
    ["catalog_v3_enable", {consent:true}],
    ["catalog_v3_automatic", {enabled:true, consent:true}],
    ["catalog_v3_sync", undefined],
  ]);
  assert.ok(exchange.enabled && exchange.automatic);
  await exchange.setExchange(false);
  assert.ok(exchange.connected);
  assert.equal(exchange.enabled, false);
  assert.equal(exchange.automatic, false);
  assert.equal(exchange.result, null);
  t.mock.timers.tick(fiveMinutes);
  assert.deepEqual(calls.slice(4), [["catalog_v3_disable", undefined]]);
});

test("failed v3 activation revokes the publishing grant before retrying", async t => {
  let fail = true;
  const {calls, exchange} = await fixture(t, command => {
    if (command === "catalog_v3_automatic" && fail) throw "connection";
    if (command === "catalog_v3_sync") return result;
  });
  await exchange.setExchange(true);
  assert.deepEqual(calls.map(([name]) => name), [
    "catalog_v3_status", "catalog_v3_enable", "catalog_v3_automatic", "catalog_v3_disable",
  ]);
  assert.equal(exchange.error, "connection");
  assert.ok(exchange.connected);
  assert.equal(exchange.enabled, false);
  assert.equal(exchange.automatic, false);
  fail = false;
  await exchange.setExchange(true);
  assert.equal(exchange.error, null);
  assert.deepEqual(exchange.result, result);
});

test("failed v3 rollback closes the session instead of leaving publication enabled", async t => {
  const {calls, exchange} = await fixture(t, command => {
    if (command !== "catalog_v3_enable") throw "connection";
  });
  await exchange.setExchange(true);
  assert.equal(exchange.error, "stop_failed");
  assert.equal(exchange.connected, false);
  assert.equal(exchange.enabled, false);
  assert.equal(calls.at(-1)[0], "catalog_v3_logout");
});

test("a restored publishing-only grant is revoked without starting an exchange", async () => {
  const calls = [];
  const exchange = catalogV3Exchange(async command => {
    calls.push(command);
    if (command === "catalog_v3_status") return {available:true,connected:true,enabled:true,automatic:false};
  });
  await exchange.refresh();
  assert.deepEqual(calls, ["catalog_v3_status","catalog_v3_disable"]);
  assert.ok(exchange.connected);
  assert.equal(exchange.enabled, false);
  assert.equal(exchange.automatic, false);
});

test("a late status from before a backup restore cannot start exchange in the new collection", async t => {
  let finish;
  const calls = [];
  const exchange = catalogV3Exchange(async command => {
    calls.push(command);
    if (command === "catalog_v3_status") return new Promise(resolve => { finish = resolve; });
  });
  t.after(exchange.prepareRestore);
  const checking = exchange.refresh();
  await exchange.prepareRestore();
  finish({available:true,connected:true,enabled:true,automatic:true});
  await checking;
  assert.deepEqual(calls, ["catalog_v3_status"]);
  assert.equal(exchange.connected, false);
});

test("the v3 timer follows the window, coalesces requests and waits for inflight work on restore", async t => {
  t.mock.timers.enable({apis:["setTimeout","Date"]});
  let count = 0, imported = 0, finish;
  const {exchange,invoke,calls} = await fixture(t, command => {
    if (command !== "catalog_v3_sync") return;
    if (++count === 1) return result;
    return new Promise(resolve => { finish = resolve; });
  });
  exchange.onImported = () => imported++;
  await exchange.setExchange(true);
  assert.equal(imported, 1);
  assert.equal(catalogV3Exchange(invoke),exchange);
  t.mock.timers.tick(fiveMinutes-1);
  assert.equal(count, 1);
  t.mock.timers.tick(1);
  assert.equal(count, 2);
  assert.equal(exchange.sync(), exchange.sync());
  assert.equal(count, 2);
  const restore = exchange.prepareRestore();
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(calls.at(-1)[0], "catalog_v3_logout");
  finish(result);
  await restore;
  assert.equal(exchange.connected, false);
  assert.equal(exchange.automatic, false);
  assert.equal(exchange.result, null);
  t.mock.timers.tick(fiveMinutes);
  assert.equal(count, 2);
});

test("v3 pauses on 429, retries a connection failure, then stops for a stale cursor", async t => {
  t.mock.timers.enable({apis:["setTimeout","Date"]});
  const errors = ["rate_limited","connection","cursor_expired"];
  const {exchange} = await fixture(t, command => {
    if (command === "catalog_v3_sync") throw errors.shift();
  });
  await exchange.setExchange(true);
  assert.equal(exchange.error, "rate_limited");
  await exchange.sync();
  t.mock.timers.tick(fiveMinutes-1);
  assert.equal(errors.length,2);
  t.mock.timers.tick(1);
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(exchange.error, "connection");
  assert.ok(exchange.automatic);
  t.mock.timers.tick(fiveMinutes);
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(exchange.error, "cursor_expired");
  assert.equal(exchange.automatic, false);
  assert.equal(exchange.enabled, false);
  assert.equal(exchange.connected, true);
});

test("v2 and v3 cannot start competing exchanges, even while consent is pending", async t => {
  let enable;
  const {exchange,v2,calls} = await fixture(t, command => {
    if (command === "catalog_v3_automatic") return new Promise(resolve => {enable = resolve;});
    if (command === "catalog_v3_sync") return result;
    if (command === "catalog_list") return {page:1,lastPage:1,items:[]};
    if (command === "catalog_outbox") return {cursor:0,items:[]};
  });
  t.after(v2.stop);
  await v2.signInViaWebsite("en");
  const starting = exchange.setExchange(true);
  await v2.enable();
  assert.equal(v2.enabled,false);
  enable();
  await starting;
  await v2.enable();
  assert.equal(v2.enabled,false);
  await exchange.setExchange(false);
  await v2.enable();
  assert.ok(v2.enabled);
  await exchange.setExchange(true);
  assert.equal(exchange.error,"v2_active");
  assert.equal(calls.filter(([name]) => name === "catalog_v3_enable").length, 1);
  assert.equal(calls.filter(([name,args]) => name==="catalog_v3_automatic" && args.enabled).length,1);
});

test("v3 cancellation survives navigation and a late browser answer", async () => {
  let finish;
  const calls = [];
  const invoke = async name => {
    calls.push(name);
    if (name === "catalog_v3_login") return new Promise(resolve => {finish = resolve;});
    if (name === "catalog_v3_logout") finish();
  };
  const exchange = catalogV3Exchange(invoke);
  const login = exchange.login("ru");
  assert.equal(exchange.login("ru"),login);
  await exchange.prepareRestore();
  assert.deepEqual(calls, ["catalog_v3_login","catalog_v3_logout"]);
  assert.equal(exchange.connected,false);
  assert.equal(exchange.signingIn,false);
});
