import test from "node:test";
import assert from "node:assert/strict";
import {catalogExchange} from "../../desktop/components/catalog-exchange.mjs";
import {catalogV3Exchange} from "../../desktop/components/catalog-v3-exchange.mjs";
import {renderCatalogV3} from "../../desktop/components/catalog-v3.mjs";
import {renderCatalog} from "../../desktop/components/catalog.mjs";
import {renderPublication} from "../../desktop/components/publication.mjs";
import {renderChat} from "../../desktop/components/vacancy-chat.mjs";

class Element {
  constructor(tag) { this.tag = tag; this.children = []; this.value = ""; this.textContent = ""; }
  append(...children) { this.children.push(...children); }
  replaceChildren(...children) { this.children = children; }
  setAttribute(key, value) { this[key] = value; }
  get isConnected() { return true; }
  focus() { this.focused = true; }
  addEventListener() {}
  add(option) { if (!this.children.length) this.value = option.value; this.append(option); }
  get style() { return this.styles ??= {}; }
}
globalThis.document = {createElement: tag => new Element(tag), createTextNode: text => Object.assign(new Element("#text"),{textContent:text})};
globalThis.Option = class { constructor(text, value) { this.textContent = text; this.value = value; this.children = []; } };

function tree(element) {
  return [element, ...element.children.flatMap(tree)];
}

const row = {id:17, title:"Database engineer", company:"Example", skills:["SQL"], description:"Fixture", url:""};
const site = "https://api.homeassistjob.com/api/v2";
async function screen(respond, chat = false) {
  const content = new Element("div"), toolbar = new Element("div");
  let current = true, returns = 0;
  const calls = [], imported = [], replies = [], batchResults = [];
  const ctx = {lang:"en", content, toolbar, isCurrent:() => current, back() { returns++; current = false; content.replaceChildren(); toolbar.replaceChildren(); },
    async invoke(command, args) {
      calls.push([command, args]);
      if (command === "catalog_open_login") return {email:"user@example.test", sessionId:"sample-session", lastSync:null};
      return respond(command, args);
    },
    afterImport: result => imported.push(result), afterBatchImport: () => imported.push("batch"),
    onBatchComplete: result => batchResults.push(result), onReply: result => replies.push(result),
  };
  if (chat) await renderChat({...ctx,id:17,library:{vacancies:[row]}});
  const exchange = catalogExchange(ctx.invoke);
  const find = (predicate, root = content) => {
    const element = tree(root).find(predicate);
    assert.ok(element, "Expected matching element");
    return element;
  };
  const input = text => find(node => node.tag === "label" && node.textContent === text).children[0];
  const click = text => find(node => node.tag === "button" && node.textContent === text).onclick();
  const submit = () => find(node => node.tag === "form").onsubmit({preventDefault() {}});
  function reopen() {
    current = true;
    return renderCatalog(ctx);
  }
  async function login() {
    await exchange.signInViaWebsite("en");
    await reopen();
  }
  return {input,click,submit,login,calls,imported,replies,batchResults,content,toolbar,find,exchange,reopen,
    get returns() { return returns; }, leave:() => { current = false; }};
}

test("a signed-out catalog link returns to Connections without rendering a login screen or contacting the site", async () => {
  const ui = await screen(command => { throw Error(command); });
  await ui.reopen();
  assert.equal(ui.returns, 1);
  assert.deepEqual(ui.calls, []);
  assert.deepEqual(ui.content.children, []);
  assert.deepEqual(ui.toolbar.children, []);
});

test("browser login opens the fixed catalog with exchange off and imports manually entered skills once", async () => {
  let resolve;
  const ui = await screen(command => {
    if (command === "catalog_list") return {page:1,lastPage:1,items:[row]};
    if (command === "catalog_detail") return {...row,skills:[]};
    if (command === "catalog_import") return new Promise(done => {resolve = done;});
    throw Error(command);
  });
  await ui.login();
  assert.deepEqual(ui.calls.map(([name]) => name), ["catalog_open_login", "catalog_list"]);
  assert.deepEqual(ui.calls[1][1], {sessionId:"sample-session",page:1});
  assert.equal(ui.find(node => node.role === "switch")["aria-checked"], "false");
  assert.ok(!tree(ui.content).some(node => node.tag === "form"));
  await ui.click("View vacancy");
  assert.deepEqual(ui.calls.at(-1), ["catalog_detail", {sessionId:"sample-session",id:17}]);
  const skills = ui.input("Required skills, one per line");
  await ui.submit();
  assert.equal(ui.calls.filter(([cmd]) => cmd === "catalog_import").length, 0);
  skills.value = " Rust\nSQL ";
  const saving = ui.submit();
  await ui.submit();
  assert.deepEqual(ui.calls.at(-1), ["catalog_import",{sessionId:"sample-session",remoteId:17,
    item:{id:null,title:row.title,company:row.company,skills:["Rust","SQL"]},description:"Fixture",url:""}]);
  resolve({id:4,existing:false});
  await saving;
  assert.deepEqual(ui.imported, [{id:4,existing:false}]);
});

test("navigation keeps the account and even an offline logout returns to Connections without reusing the session", async () => {
  const ui = await screen(command => {
    if (command === "catalog_list") return {page:1,lastPage:1,items:[row]};
    if (command === "catalog_logout") return false;
    throw Error(command);
  });
  await ui.login();
  ui.leave();
  await ui.reopen();
  assert.ok(ui.find(node => node.textContent === "user@example.test · " + site));
  assert.deepEqual(ui.calls.map(([name]) => name), ["catalog_open_login", "catalog_list", "catalog_list"]);
  assert.ok(!tree(ui.content).some(node => node.textContent.includes("sample-session")));
  await ui.click("Sign out of jobAssist");
  assert.deepEqual(ui.calls.at(-1), ["catalog_logout", {sessionId:"sample-session"}]);
  assert.equal(ui.returns, 1);
  assert.match(ui.exchange.error, /Signed out locally/);
  await ui.reopen();
  assert.equal(ui.returns, 2);
  assert.equal(ui.calls.at(-1)[0], "catalog_logout");
});

test("a late detail rejection during logout preserves the actual logout result", async () => {
  for (const confirmed of [true, false]) {
    let reject, finish;
    const ui = await screen(command => {
      if (command === "catalog_list") return {page:1, lastPage:1, items:[row]};
      if (command === "catalog_detail") return new Promise((_, fail) => { reject = fail; });
      if (command === "catalog_logout") return new Promise(done => { finish = done; });
      throw Error(command);
    });
    await ui.login();
    const detail = ui.click("View vacancy");
    ui.leave();
    ui.exchange.changed = null;
    const logout = ui.exchange.signOut();
    reject(Error("Sign in to jobAssist again."));
    await detail;
    finish(confirmed);
    await logout;
    assert.equal(ui.exchange.account, null);
    if (confirmed) assert.equal(ui.exchange.error, null);
    else assert.match(ui.exchange.error, /Signed out locally/);
  }
});

test("an expired session returns to Connections and is forgotten", async () => {
  const ui = await screen(() => { throw "Войдите в jobAssist повторно. / Sign in to jobAssist again."; });
  await ui.login();
  assert.equal(ui.returns, 1);
  assert.match(ui.exchange.error, /Sign in to jobAssist again/);
  assert.equal(ui.exchange.account, null);
  await ui.reopen();
  assert.equal(ui.calls.filter(([cmd]) => cmd === "catalog_list").length, 1);
});

test("late authorization errors invalidate only the session that issued the request", async () => {
  for (const reconnect of [false, true]) {
    let reject;
    const ui = await screen(command => {
      if (command === "catalog_list") return {page:1, lastPage:1, items:[row]};
      if (command === "catalog_detail") return new Promise((_, fail) => { reject = fail; });
      throw Error(command);
    });
    await ui.login();
    const detail = ui.click("View vacancy");
    ui.leave();
    ui.exchange.changed = null;
    if (reconnect) {
      await ui.exchange.disconnect();
      await ui.exchange.signInViaWebsite("en");
    }
    const current = ui.exchange.account;
    reject(Error("Sign in to jobAssist again."));
    await detail;
    assert.equal(ui.exchange.account, reconnect ? current : null);
    assert.equal(ui.returns, 0);
  }
});

test("an already linked job opens directly, while a match is linked only after preview and confirmation", async () => {
  const match = {...row,id:21,localId:54,linked:false,skills:[]};
  const ui = await screen(command => {
    if (command === "catalog_list") return {page:1,lastPage:1,items:[{...row,localId:77,linked:true},match]};
    if (command === "catalog_detail") return match;
    if (command === "catalog_import") return {id:54,existing:true};
    throw Error(command);
  });
  await ui.login();
  await ui.click("Open in collection");
  assert.deepEqual(ui.imported, [{id:77,existing:true}]);
  assert.equal(ui.calls.at(-1)[0], "catalog_list");
  await ui.click("View vacancy");
  assert.equal(ui.calls.at(-1)[0], "catalog_detail");
  assert.ok(ui.find(node => node.textContent === "Link and open"));
  await ui.submit();
  assert.equal(ui.calls.at(-1)[1].remoteId, 21);
  assert.deepEqual(ui.imported.at(-1), {id:54,existing:true});
});

test("batch review skips linked jobs, links matches without skills and counts each remote ID once", async () => {
  const ui = await screen((command, args) => {
    if (command === "catalog_list") return {page:1,lastPage:1,items:[
      {...row,localId:5,linked:true,skills:[]}, {...row,id:18,localId:6,linked:false,skills:[]}, {...row,id:19}
    ]};
    if (command === "catalog_import") return {id:args.remoteId, existing:args.remoteId === 18};
    throw Error(command);
  });
  await ui.login();
  await ui.click("Import from all pages");
  assert.ok(ui.find(node => node.textContent === "Already in collection · 2"));
  assert.ok(ui.find(node => node.textContent === "To add · 1"));
  await ui.click("Confirm import");
  assert.deepEqual(ui.calls.filter(([cmd]) => cmd === "catalog_import").map(([,args]) => args.remoteId), [18,19]);
  assert.deepEqual(ui.batchResults, [{added:1,existing:2,failed:0,remaining:0}]);
});

test("bulk import previews every page, skips missing skills and reports existing records", async () => {
  const ui = await screen((command, args) => {
    if (command === "catalog_list") return args.page === 1
      ? {page:1,lastPage:2,items:[row,{...row,id:90,skills:[]}]}
      : {page:2,lastPage:2,items:[row,{...row,id:91}]};
    if (command === "catalog_import") return {id:args.remoteId,existing:args.remoteId === row.id};
    throw Error(command);
  });
  await ui.login();
  await ui.click("Import from all pages");
  assert.equal(ui.calls.filter(([cmd]) => cmd === "catalog_import").length, 0);
  assert.ok(ui.find(node => node.textContent === "Skipped without skills · 1"));
  await ui.click("Confirm import");
  assert.deepEqual(ui.calls.filter(([cmd]) => cmd === "catalog_import").map(([,args]) => args.remoteId), [17,91]);
  assert.ok(ui.find(node => node.textContent === "Already in collection · 1"));
  assert.deepEqual(ui.imported, ["batch"]);
  assert.deepEqual(ui.batchResults, [{added:1, existing:1, failed:0, remaining:0}]);
});

test("bulk import reports completed records when leaving the catalog before the batch ends", async () => {
  let finish;
  const ui = await screen(command => {
    if (command === "catalog_list") return {page:1, lastPage:1, items:[row,{...row,id:90}]};
    if (command === "catalog_import") return new Promise(done => { finish = done; });
    throw Error(command);
  });
  await ui.login();
  await ui.click("Import from all pages");
  const pending = ui.click("Confirm import");
  ui.leave();
  finish({id:17, existing:false});
  await pending;
  assert.deepEqual(ui.batchResults, [{added:1, existing:0, failed:0, remaining:1}]);
  assert.equal(ui.calls.filter(([command]) => command === "catalog_import").length, 1);
});

test("stale details cannot reopen a closed catalog", async () => {
  let finish;
  const ui = await screen(command => command === "catalog_list"
    ? {page:1,lastPage:1,items:[row]} : new Promise(done => {finish=done;}));
  await ui.login();
  const pending = ui.click("View vacancy");
  ui.leave();
  finish(row);
  await pending;
  assert.equal(tree(ui.content).some(el => el.tag === "textarea"), false);
});

test("chat sends only on request, keeps text during a failed turn and confirms clearing history", async () => {
  let fail = true;
  const ui = await screen(command => {
    if (command === "chat_history") return [];
    if (command === "vacancy_sources") return [{description:"Fixture requirements"}];
    if (command === "chat_clear") return;
    if (fail) throw Error("Offline");
    return [{role:"user",content:"Question"},{role:"assistant",content:"Example answer"}];
  }, true);
  assert.deepEqual(ui.calls.map(([command]) => command), ["chat_history","vacancy_sources"]);
  assert.ok(ui.find(node => node.textContent === "Fixture requirements"));
  ui.input("Message").value = "Question";
  ui.input("Model name").value = "local-test";
  await ui.click("Send to local model");
  assert.equal(ui.input("Message").value, "Question");
  assert.deepEqual(ui.replies, [{id:17, title:row.title, company:row.company, failed:true, error:"Offline"}]);
  fail = false;
  await ui.click("Send to local model");
  assert.deepEqual(ui.calls.at(-1), ["chat_send",{question:{id:17,text:"Question",language:"en",provider:"ollama",model:"local-test",apiKey:null}}]);
  assert.ok(ui.find(node => node.textContent === "Example answer"));
  await ui.click("Clear history");
  await ui.click("Cancel");
  assert.ok(!ui.calls.some(([command]) => command === "chat_clear"));
  await ui.click("Clear history");
  await ui.click("Delete history");
  assert.deepEqual(ui.calls.at(-1), ["chat_clear",{id:17}]);
  assert.equal(tree(ui.content).some(el => el.textContent === "Example answer"), false);
});

test("vacancy chat reports a saved reply after leaving without exposing its content", async () => {
  let finish;
  const ui = await screen(command => {
    if (command === "chat_history" || command === "vacancy_sources") return [];
    if (command === "chat_send") return new Promise(done => { finish = done; });
    throw Error(command);
  }, true);
  ui.input("Message").value = "A private question";
  ui.input("Model name").value = "local-test";
  const pending = ui.click("Send to local model");
  assert.deepEqual(ui.replies, []);
  ui.leave();
  finish([{role:"assistant", content:"A private answer"}]);
  await pending;
  assert.deepEqual(ui.replies, [{id:17, title:row.title, company:row.company, failed:false}]);
  assert.ok(!tree(ui.content).some(node => node.textContent === "A private answer"));
});

test("publishing continues after a definitive rejection and retry skips successful records", async () => {
  const content = new Element("div");
  const calls = [];
  let reject = true;
  const find = text => {
    const result = tree(content).find(n => n.textContent === text);
    assert.ok(result, text);
    return result;
  };
  await renderPublication({site,sessionId:"sample-session",lang:"en",content,
    back() {},isCurrent:()=>true,invoke: async (cmd,args) => {
      if (cmd === "publication_preview") return [1,2].map(id => ({id,title:"Vacancy "+id,
        company:"Example",description:"Description",url:null,remoteId:null,pending:false}));
      calls.push(args);
      if (args.item.id === 1 && reject) throw "Сайт отклонил поля вакансии. / The site rejected the vacancy fields.";
      return {remoteId:args.item.id + 100,existing:false};
    }
  });
  find("Select all eligible").onclick();
  await find("Publish selected (2)").onclick();
  assert.deepEqual(calls.map(c=>c.item.id), [1,2]);
  assert.ok(find("The site rejected the vacancy fields."));
  assert.ok(find("Published #102"));
  reject = false;
  await find("Publish selected (1)").onclick();
  assert.deepEqual(calls.map(c=>c.item.id), [1,2,1]);
  assert.ok(calls.every(c=>!c.retry && c.sessionId === "sample-session" && !("token" in c) && !("site" in c)));
});

test("publication separates verified duplicates from similar jobs, without forcing a repeat POST", async () => {
  const ui = await screen((command,args) => {
    if (command === "catalog_list") return {page:1,lastPage:1,items:[]};
    if (command === "publication_preview") return [1,2,3].map(id => ({...row,id,remoteId:id === 3 ? 143 : null}));
    if (command === "publish_vacancy") {
      if (args.item.id === 1) return {remoteId:101,existing:true};
      throw "Сайт обнаружил дубликат. / The site found a duplicate.";
    }
    throw Error(command);
  });
  await ui.login();
  await ui.click("Share vacancies");
  await ui.click("Select all eligible");
  await ui.click("Publish selected (2)");
  assert.ok(ui.find(node => node.textContent === "Already in catalog #101"));
  assert.ok(ui.find(node => node.textContent === "The site found a duplicate."));
  assert.ok(ui.find(node => node.role === "status" && node.textContent.includes("Already in catalog · 1")
    && node.textContent.includes("Possible duplicates · 1") && node.textContent.includes("Failed · 0")));
  await ui.click("Select all eligible");
  assert.ok(ui.find(node => node.textContent === "Publish selected (0)" && node.disabled));
  assert.deepEqual(ui.calls.filter(([cmd]) => cmd === "publish_vacancy").map(([,args]) => args.item.id), [1,2]);
});

test("manual recovery previews the fixed site and resolves through the active session", async () => {
  const ui = await screen(command => {
    if (command === "catalog_list") return {page:1,lastPage:1,items:[]};
    if (command === "publication_preview") return [{...row,pending:true}];
    if (command === "resolve_publication") return 101;
    throw Error(command);
  });
  await ui.login();
  await ui.click("Share vacancies");
  assert.deepEqual(ui.calls.at(-1), ["publication_preview", {site}]);
  ui.find(node => node.type === "number").value = "101";
  await ui.click("Link to existing vacancy");
  assert.deepEqual(ui.calls.at(-1), ["resolve_publication", {sessionId:"sample-session",remoteId:101,
    item:{id:row.id,title:row.title,company:row.company,description:row.description,url:row.url}}]);
});

test("after publishing the catalog refreshes once and shows the newly linked card", async () => {
  let published = false;
  const ui = await screen(command => {
    if (command === "catalog_list") return {page:1,lastPage:1,items:published ? [{...row,localId:31,linked:true}] : []};
    if (command === "publication_preview") return [{...row,id:31}];
    if (command === "publish_vacancy") {
      published = true;
      return {remoteId:row.id,existing:false};
    }
    throw Error(command);
  });
  await ui.login();
  await ui.click("Share vacancies");
  await ui.click("Back to catalog");
  assert.equal(ui.calls.filter(([cmd]) => cmd === "catalog_list").length, 1);
  await ui.click("Share vacancies");
  await ui.click("Select all eligible");
  await ui.click("Publish selected (1)");
  await ui.click("Back to catalog");
  assert.equal(ui.calls.filter(([cmd]) => cmd === "catalog_list").length, 2);
  await ui.click("Open in collection");
  assert.deepEqual(ui.imported, [{id:31,existing:true}]);
});

test("expired publication returns to settings and a new browser session cannot resend the previous draft", async () => {
  const ui = await screen(command => {
    if (command === "catalog_list") return {page:1,lastPage:1,items:[]};
    if (command === "publication_preview") return [row,{...row,id:22}];
    if (command === "publish_vacancy") throw "Нужен повторный вход на сайт. / Sign in to the site again.";
    throw Error(command);
  });
  await ui.login();
  await ui.click("Share vacancies");
  const description = ui.find(node => node.tag === "textarea");
  description.value = "Fixture edited for publication";
  description.oninput();
  await ui.click("Select all eligible");
  await ui.click("Publish selected (2)");
  assert.equal(ui.returns, 1);
  assert.match(ui.exchange.error, /Sign in to the site again/);
  await ui.login();
  await ui.click("Share vacancies");
  assert.equal(ui.find(node => node.tag === "textarea").value, row.description);
  assert.equal(ui.calls.filter(([cmd]) => cmd === "publish_vacancy").length, 1);
  assert.ok(ui.find(node => node.textContent === "Publish selected (0)" && node.disabled));
});

test("automatic exchange requires opt-in and stops when the site session expires", async () => {
  let lists = 0;
  const ui = await screen(command => {
    if (command === "catalog_list" && !lists++) return {items:[],page:1,lastPage:1};
    if (command === "catalog_outbox") return {cursor:4, items:[]};
    throw Error("Sign in to jobAssist again.");
  });
  await ui.login();
  await ui.click("Enable exchange");
  assert.equal(ui.returns, 1);
  assert.equal(ui.exchange.account, null);
  assert.match(ui.exchange.error.message, /Sign in to jobAssist again/);
  assert.equal(ui.calls.filter(([name]) => name === "catalog_outbox").length, 1);
});

test("expired exchange discards a concurrent catalog response and blocks editing during automatic publication", async () => {
  let finish, fail, lists = 0;
  const ui = await screen(command => {
    if (command === "catalog_outbox") return {cursor:0,items:[]};
    if (command === "catalog_list") {
      if (++lists === 1) return {items:[row],page:1,lastPage:1};
      return new Promise((resolve, reject) => { fail = reject; });
    }
    if (command === "catalog_detail") return new Promise(resolve => { finish = resolve; });
    throw Error(command);
  });
  await ui.login();
  const sync = ui.click("Enable exchange");
  await new Promise(resolve => setImmediate(resolve));
  assert.ok(ui.find(node => node.textContent === "Share vacancies").disabled);
  const detail = ui.click("View vacancy");
  fail(Error("Sign in to jobAssist again."));
  await sync;
  finish(row);
  await detail;
  assert.equal(ui.returns, 1);
  assert.equal(ui.exchange.account, null);
  assert.ok(!tree(ui.content).some(node => node.tag === "textarea"));
});

const link = {id:45, source:"hh", url:"https://hh.ru/vacancy/123"};
const fullCard = {source:"hh", url:link.url, title:"Rust engineer", company:"Fictional Labs",
  description:"Build a <safe> search tool", skills:["SQL", "Rust"], publishedAt:"2026-03-12",
  details:{location:"Berlin", workFormat:"remote", employmentType:"fullTime", salaryMin:4500,
    salary:5500, salaryNet:true, salaryBasisUnknown:false, period:"month", currency:"EUR", months:18,
    seniority:"middle", languages:[{code:"de",level:"b1"}],
    remoteScope:{kind:"restricted",countries:["DE"],cities:["Hamburg"],locations:["Bavaria"]}}};
async function v3Screen(respond, lang = "en", status = () => ({available:true,connected:true,enabled:false,automatic:false})) {
  const content = new Element("section"), toolbar = new Element("header");
  const calls = [], imports = [];
  const invoke = async (name, args) => {
    calls.push([name, args]);
    if (name === "catalog_v3_status") return status();
    if (name === "vacancy_choices") return [row, {...row,id:18}];
    return respond(name, args);
  };
  let current = true;
  await renderCatalogV3({content, toolbar, lang, invoke, isCurrent: () => current,
    openIntake: (...args) => imports.push(args), afterImport: result => imports.push(result)});
  const find = text => tree(content).find(node => node.textContent === text);
  const click = text => find(text).onclick();
  function choose(value) {
    const select = tree(content).find(node => node.tag === "select");
    select.value = String(value);
    select.onchange();
  }
  function confirm() {
    const input = tree(content).find(node => node.type === "checkbox" && !node["aria-describedby"]);
    input.checked = true;
    input.onchange();
  }
  function agreeToExchange() {
    const input = tree(content).find(node => node["aria-describedby"] === "catalog-v3-auto-policy");
    input.checked = true;
    input.onchange();
  }
  return {calls, imports, click, find, choose, confirm, agreeToExchange, v3:catalogV3Exchange(invoke), leave: () => { current = false; }, exchange:catalogExchange(invoke)};
}

test("signed-in v3 pages through empty results and hands off a URL on request", async () => {
  const ui = await v3Screen((name, {cursor}) => {
    assert.equal(name, "catalog_v3_list");
    return cursor ? {data:[{...link,source:"habr",url:"https://career.habr.com/vacancies/42"}], nextCursor:null}
      : {data:[], nextCursor:"opaque"};
  }, "ru");
  assert.deepEqual(ui.calls, [["catalog_v3_status",undefined], ["catalog_v3_list",{cursor:null}]]);
  await ui.click("Дальше");
  assert.equal(ui.find("Дальше").disabled,true);
  assert.deepEqual(ui.calls.at(-1), ["catalog_v3_list",{cursor:"opaque"}]);
  assert.deepEqual(ui.imports, []);
  ui.exchange.enabled = true;
  ui.click("Открыть форму добавления");
  assert.deepEqual(ui.imports, []);
  ui.exchange.enabled = false;
  ui.click("Открыть форму добавления");
  assert.deepEqual(ui.imports, [["company", "https://career.habr.com/vacancies/42"]]);
  await ui.click("Назад");
  assert.deepEqual(ui.calls.at(-1), ["catalog_v3_list",{cursor:null}]);
});

test("v3 requires separate session and card consent, drops stale previews and revokes locally", async () => {
  let attempts = 0;
  const ui = await v3Screen(name => {
    if (name === "catalog_v3_list") return {data:[link], nextCursor:null};
    if (name === "catalog_v3_preview") return fullCard;
    if (name === "catalog_v3_enable") return;
    if (name === "catalog_v3_share") {
      if (!attempts++) throw "stale_preview";
      return {status:"existing", id:link.id};
    }
    if (name === "catalog_v3_disable") return;
    throw Error(name);
  });
  await ui.click("Choose from my vacancies");
  ui.choose(17);
  await ui.click("Preview vacancy");
  assert.deepEqual(ui.calls.at(-1), ["catalog_v3_preview", {vacancyId:17}]);
  assert.equal(ui.find("Publish vacancy").disabled, true);
  await ui.click("Allow for this session");
  assert.deepEqual(ui.calls.at(-1), ["catalog_v3_enable", {consent:true}]);
  assert.equal(ui.find("Publish vacancy").disabled, true);
  await ui.click("Publish vacancy");
  assert.equal(ui.calls.at(-1)[0], "catalog_v3_enable");
  ui.confirm();
  const previous = ui.find("Publish vacancy");
  assert.equal(previous.disabled, false);
  ui.choose(18);
  assert.ok(!ui.find("Publish vacancy"));
  await ui.click("Preview vacancy");
  assert.equal(ui.find("Publish vacancy").disabled, true);
  ui.confirm();
  await previous.onclick();
  assert.equal(ui.calls.at(-1)[0], "catalog_v3_preview");
  await ui.click("Publish vacancy");
  assert.deepEqual(ui.calls.at(-1), ["catalog_v3_share",{vacancyId:18, card:fullCard, confirmed:true}]);
  assert.ok(ui.find("The vacancy changed. Preview it again."));
  assert.ok(!ui.find("Publish vacancy"));
  await ui.click("Preview vacancy");
  assert.equal(ui.find("Publish vacancy").disabled, true);
  ui.confirm();
  await ui.click("Publish vacancy");
  assert.ok(ui.find("The catalog confirmed receipt of the vacancy."));
  await ui.click("Disable publishing");
  assert.deepEqual(ui.calls.at(-1), ["catalog_v3_disable", undefined]);
  assert.ok(ui.find("Allow for this session"));
  assert.ok(ui.find("Allow publishing for this session before enabling automatic exchange."));
});

test("v3 ignores a late preview after leaving the screen", async () => {
  let finish;
  const ui = await v3Screen(name => name === "catalog_v3_list" ? {data:[],nextCursor:null}
    : new Promise(resolve => { finish = resolve; }));
  await ui.click("Choose from my vacancies");
  ui.choose(17);
  const pending = ui.click("Preview vacancy");
  ui.leave();
  finish(fullCard);
  await pending;
  assert.ok(!ui.find("Publish vacancy"));
});

test("v3 directs European Greenhouse links to the single-page reader and US boards to their own adapter", async () => {
  for (const [host, provider] of [["job-boards.eu.greenhouse.io", "company"], ["job-boards.greenhouse.io", "greenhouse"]]) {
    const url = "https://" + host + "/example/jobs/123";
    const ui = await v3Screen(() => ({data:[{source:"greenhouse", url, id:5}], nextCursor:null}));
    ui.click("Open import form");
    assert.deepEqual(ui.imports, [[provider, url]]);
  }
});

test("v3 cannot read without the pilot enabled", async () => {
  let returned = false;
  await renderCatalogV3({isCurrent: () => true, back: () => { returned = true; }, invoke: async name => {
    assert.equal(name, "catalog_v3_status");
    return {available:false,enabled:false};
  }});
  assert.ok(returned);
});

test("v3 imports complete cards directly without v2, dispatching an import only once", async () => {
  const entry = {id:495, ...fullCard};
  let finish;
  const ui = await v3Screen(name => {
    if (name === "catalog_v3_list") return {data:[entry],nextCursor:null};
    if (name === "catalog_v3_import") return new Promise(resolve => { finish = resolve; });
    throw Error(name);
  });
  for (const field of [fullCard.title, fullCard.company, fullCard.description, "SQL", "Rust", "Published · 2026-03-12",
    "Berlin", "Remote", "Full-time", "4,500–5,500 EUR / month", "Pay · net", "18 mo.", "middle", "DE B1",
    "Countries — DE · Cities — Hamburg · Regions — Bavaria", "hh.ru", fullCard.url]) assert.ok(ui.find(field), field);
  assert.ok(!ui.find("Open import form"));
  ui.exchange.enabled = true;
  const pending = ui.click("Add to collection");
  await ui.click("Add to collection");
  assert.deepEqual(ui.calls, [["catalog_v3_status",undefined], ["catalog_v3_list",{cursor:null}], ["catalog_v3_import",{entry}]]);
  finish({id:64,existing:true});
  await pending;
  assert.deepEqual(ui.imports, [{id:64,existing:true}]);
});

test("v3 RU previews, rejects personal data and requires fresh confirmation for an update", async () => {
  let rejected = true;
  const ui = await v3Screen(name => {
    if (name === "catalog_v3_list") return {data:[],nextCursor:null};
    if (name === "catalog_v3_preview") return fullCard;
    if (name === "catalog_v3_enable") return;
    if (name === "catalog_v3_share") {
      if (rejected) throw "private_content";
      return {status:"updated", id:link.id};
    }
    throw Error(name);
  }, "ru");
  await ui.click("Разрешить на этот сеанс");
  await ui.click("Выбрать из моих вакансий");
  ui.choose(17);
  await ui.click("Проверить карточку");
  assert.ok(ui.find("У меня есть право делиться этой вакансией, в ней нет личных данных и контактов"));
  assert.ok(ui.find(fullCard.description));
  ui.confirm();
  await ui.click("Опубликовать вакансию");
  assert.ok(ui.find("В карточке обнаружены возможные контакты. Публикация заблокирована."));
  assert.ok(!ui.find("Опубликовать вакансию"));
  rejected = false;
  await ui.click("Проверить карточку");
  assert.equal(ui.find("Опубликовать вакансию").disabled, true);
  ui.confirm();
  await ui.click("Опубликовать вакансию");
  assert.ok(ui.find("Каталог подтвердил приём вакансии."));
});

test("v3 keeps a local preview separate from a failed import and displays partial pay terms", async () => {
  const details = {...fullCard.details, salary:null, salaryMin:null};
  const ui = await v3Screen(name => {
    if (name === "catalog_v3_list") return {data:[{id:72,...fullCard,details}], nextCursor:null};
    if (name === "catalog_v3_preview") return fullCard;
    if (name === "catalog_v3_import") throw "stale_preview";
    throw Error(name);
  });
  assert.ok(ui.find("Pay · EUR · month · net"));
  await ui.click("Choose from my vacancies");
  ui.choose(17);
  await ui.click("Preview vacancy");
  await ui.click("Add to collection");
  assert.ok(ui.find("The listing changed or was withdrawn. Refresh the catalog."));
  assert.ok(ui.find("Publish vacancy"));
  assert.deepEqual(ui.imports, []);
});

test("v3 requires website sign-in before showing anything and removes all data after logout", async () => {
  let connected = false;
  const ui = await v3Screen(name => {
    if (name === "catalog_v3_login") { connected = true; return; }
    if (name === "catalog_v3_list") return {data:[{id:99,...fullCard}],nextCursor:null};
    if (name === "catalog_v3_logout") { connected = false; throw "connection"; }
    throw Error(name);
  }, "ru", () => ({available:true,connected,enabled:false,automatic:false}));
  assert.deepEqual(ui.calls, [["catalog_v3_status",undefined]]);
  assert.ok(!ui.find("Вакансии сообщества"));
  assert.ok(!ui.find("Выбрать из моих вакансий"));
  await ui.click("Войти через сайт");
  assert.deepEqual(ui.calls.slice(1), [["catalog_v3_login",{lang:"ru"}],["catalog_v3_status",undefined],["catalog_v3_list",{cursor:null}]]);
  assert.ok(ui.find(fullCard.title));
  assert.ok(ui.find("Включить автообмен").disabled);
  await ui.click("Выйти из каталога");
  assert.ok(ui.find("Войти через сайт"));
  assert.ok(!ui.find(fullCard.title));
  assert.ok(ui.find("Вы вышли на устройстве. Проверьте подключение в аккаунте на сайте."));
});

test("v3 automatic sharing requires an extra checkbox, syncs immediately and stops on disable", async t => {
  let attempts = 0;
  const ui = await v3Screen(name => {
    if (name === "catalog_v3_list") return {data:[],nextCursor:null};
    if (name === "catalog_v3_sync") return {imported:++attempts, published:0, skipped:1, more:false};
    if (!["catalog_v3_enable","catalog_v3_disable","catalog_v3_logout","catalog_v3_automatic"].includes(name)) throw Error(name);
  });
  t.after(ui.v3.prepareRestore);
  await ui.click("Allow for this session");
  assert.ok(ui.find("Enable automatic exchange").disabled);
  assert.equal(attempts, 0);
  ui.agreeToExchange();
  await ui.click("Enable automatic exchange");
  assert.deepEqual(ui.calls.slice(-3), [["catalog_v3_automatic",{enabled:true,consent:true}],["catalog_v3_sync",undefined],
    ["catalog_v3_list",{cursor:null}]]);
  assert.ok(ui.find("Imported 1 · Published 0 · Skipped 1"));
  await ui.click("Sync now");
  assert.equal(attempts, 2);
  await ui.click("Stop automatic exchange");
  assert.deepEqual(ui.calls.at(-1), ["catalog_v3_automatic",{enabled:false,consent:false}]);
  assert.ok(ui.find("Enable automatic exchange").disabled);
  ui.agreeToExchange();
  await ui.click("Enable automatic exchange");
  await ui.click("Disable publishing");
  assert.equal(ui.v3.automatic, false);
  assert.equal(ui.v3.enabled, false);
});

test("v3 removes displayed vacancies on unauthorized, with no local publication visible", async () => {
  let count = 0;
  const ui = await v3Screen(() => {
    if (count++) throw "unauthorized";
    return {data:[{id:18,...fullCard}],nextCursor:null};
  });
  assert.ok(ui.find(fullCard.title));
  await ui.click("Refresh");
  assert.ok(!ui.find(fullCard.title));
  assert.ok(ui.find("Sign in via website"));
  assert.ok(ui.find("Session expired. Sign in again."));
});

test("v3 blocks parsing a legacy link during automatic exchange, sync and transitions", async () => {
  const ui = await v3Screen(() => ({data:[link],nextCursor:null}));
  for (const flag of ["automatic", "running", "changing"]) {
    ui.v3[flag] = true;
    ui.click("Open import form");
    assert.deepEqual(ui.imports, []);
    assert.ok(ui.find("Stop automatic exchange in v3 and wait for it to finish to avoid sharing this vacancy again."));
    ui.v3[flag] = false;
  }
  ui.click("Open import form");
  assert.deepEqual(ui.imports, [["hh",link.url]]);
});

test("v3 can retry a saved sign-in without launching the browser or enabling publishing", async () => {
  let online = false;
  const ui = await v3Screen(name => {
    assert.equal(name, "catalog_v3_list");
    return {data:[],nextCursor:null};
  }, "en", () => ({available:true,connected:online,remembered:true,enabled:false,automatic:false}));
  assert.ok(ui.find("Retry connection"));
  assert.ok(!ui.find("Community vacancies"));
  online = true;
  await ui.click("Retry connection");
  assert.ok(ui.find("Allow for this session"));
  assert.ok(ui.find("Enable automatic exchange").disabled);
  assert.ok(ui.find("Sign-in is saved on this device. Allow publishing again after restarting."));
  assert.deepEqual(ui.calls.map(([name])=>name), ["catalog_v3_status","catalog_v3_status","catalog_v3_list"]);
});

test("v3 forgets offline sign-in before restoring a backup", async () => {
  const ui = await v3Screen(name => assert.equal(name, "catalog_v3_logout"), "ru",
    () => ({available:true,connected:false,remembered:true,enabled:false,automatic:false}));
  await ui.v3.prepareRestore();
  assert.ok(!ui.v3.remembered);
  assert.ok(ui.find("Войти через сайт"));
  assert.deepEqual(ui.calls.map(([name])=>name), ["catalog_v3_status","catalog_v3_logout"]);
});

test("a local sign-out failure directs the user to device revocation", async () => {
  const ui = await v3Screen(() => { throw "storage"; }, "en",
    () => ({available:true,connected:false,remembered:true}));
  await ui.click("Sign out of catalog");
  assert.ok(ui.find("Could not remove the saved sign-in. Disconnect this app from your account on the website."));
});
