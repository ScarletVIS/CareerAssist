import test from "node:test";
import assert from "node:assert/strict";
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
async function screen(respond, chat = false, verify = () => "sample-token") {
  const content = new Element("div"), toolbar = new Element("div");
  let current = true;
  const calls = [], imported = [], replies = [], batchResults = [];
  const ctx = {lang:"en", content, toolbar, isCurrent:() => current, back() {},
    async invoke(command, args) {
      calls.push([command, args]);
      if (command === "catalog_request_code") return;
      if (command === "catalog_verify_code") return verify(args);
      return respond(command, args);
    },
    afterImport: result => imported.push(result), afterBatchImport: () => imported.push("batch"),
    onBatchComplete: result => batchResults.push(result), onReply: result => replies.push(result),
  };
  if (chat) await renderChat({...ctx,id:17,library:{vacancies:[row]}});
  else await renderCatalog(ctx);
  const find = (predicate, root = content) => {
    const element = tree(root).find(predicate);
    assert.ok(element, "Expected matching element");
    return element;
  };
  const input = text => find(node => node.tag === "label" && node.textContent === text).children[0];
  const click = text => find(node => node.tag === "button" && node.textContent === text).onclick();
  const submit = () => find(node => node.tag === "form").onsubmit({preventDefault() {}});
  async function login() {
    input("jobAssist API address").value = "https://example.test";
    input("Email address").value = "user@example.test";
    await submit();
    input("Code from your email").value = "123456";
    await submit();
  }
  return {input,click,submit,login,calls,imported,replies,batchResults,content,find,leave:() => { current = false; },
    reopen:() => renderCatalog({...ctx, isCurrent:() => true})};
}

test("opening a catalog is local; import previews details and commits manually entered skills once", async () => {
  let resolve;
  const ui = await screen((command) => {
    if (command === "catalog_list") return {page:1,lastPage:1,items:[row]};
    if (command === "catalog_detail") return {...row,skills:[]};
    if (command === "catalog_import") return new Promise(done => {resolve = done;});
    throw Error(command);
  });
  assert.equal(ui.calls.length, 0);
  const address = ui.input("jobAssist API address");
  assert.equal(address.value, "https://api.homeassistjob.com/api/v2");
  assert.equal(address.placeholder, "https://api.homeassistjob.com/api/v2");
  await ui.login();
  await ui.click("View vacancy");
  const skills = ui.input("Required skills, one per line");
  await ui.submit();
  assert.equal(ui.calls.filter(([cmd]) => cmd === "catalog_import").length, 0);
  skills.value = " Rust\nSQL ";
  const saving = ui.submit();
  await ui.submit();
  assert.deepEqual(ui.calls.at(-1), ["catalog_import",{site:"https://example.test",remoteId:17,
    item:{id:null,title:row.title,company:row.company,skills:["Rust","SQL"]},description:"Fixture",url:""}]);
  resolve({id:4,existing:false});
  await saving;
  assert.deepEqual(ui.imported, [{id:4,existing:false}]);
});

test("a window keeps the authenticated account until logout and never reuses the token for a different site", async () => {
  const ui = await screen(command => {
    if (command === "catalog_list") return {page:1,lastPage:1,items:[row]};
    if (command === "catalog_logout") throw Error("offline");
    throw Error(command);
  }, false, ({site}) => site.endsWith("other.test") ? "another-token" : "sample-token");
  await ui.login();
  ui.leave();
  await ui.reopen();
  assert.ok(ui.find(node => node.textContent === "user@example.test · https://example.test"));
  assert.deepEqual(ui.calls.map(([name]) => name), ["catalog_request_code", "catalog_verify_code", "catalog_list", "catalog_list"]);
  assert.ok(!tree(ui.content).some(node => node.textContent.includes("sample-token")));
  await ui.click("Sign out of jobAssist");
  assert.deepEqual(ui.calls.at(-1), ["catalog_logout", {site:"https://example.test", token:"sample-token"}]);
  assert.ok(ui.find(node => node.textContent.includes("Signed out locally")));
  await ui.reopen();
  assert.equal(ui.calls.at(-1)[0], "catalog_logout");
  assert.equal(ui.input("Email address").value, "");
  ui.input("jobAssist API address").value = "https://other.test";
  ui.input("Email address").value = "another@example.test";
  await ui.submit();
  ui.input("Code from your email").value = "654321";
  await ui.submit();
  assert.deepEqual(ui.calls.at(-1), ["catalog_list", {site:"https://other.test", token:"another-token", page:1}]);
});

test("leaving during verification discards a late sign-in response", async () => {
  let finish;
  const ui = await screen(command => {throw Error(command);}, false, () => new Promise(done => { finish = done; }));
  ui.input("Email address").value = "user@example.test";
  await ui.submit();
  ui.input("Code from your email").value = "123456";
  const pending = ui.submit();
  ui.leave();
  finish("old-token");
  await pending;
  await ui.reopen();
  assert.equal(ui.input("Email address").value, "");
  assert.deepEqual(ui.calls.map(([name]) => name), ["catalog_request_code", "catalog_verify_code"]);
});

test("an expired token is forgotten and the account can request another code", async () => {
  const ui = await screen(() => { throw "Войдите в jobAssist повторно. / Sign in to jobAssist again."; });
  await ui.login();
  assert.ok(ui.find(node => node.role === "alert" && node.textContent === "Sign in to jobAssist again."));
  assert.equal(ui.input("Email address").value, "user@example.test");
  await ui.reopen();
  assert.equal(ui.calls.filter(([cmd]) => cmd === "catalog_list").length, 1);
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
  await renderPublication({site:"https://example.test",token:"sample-token",lang:"en",content,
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
  assert.ok(calls.every(c=>!c.retry));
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

test("expired publication stops the queue and retains edited text for the same account without resending", async () => {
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
  assert.ok(ui.find(node => node.role === "alert" && node.textContent === "Sign in to the site again."));
  await ui.login();
  await ui.click("Share vacancies");
  assert.equal(ui.find(node => node.tag === "textarea").value, description.value);
  assert.equal(ui.calls.filter(([cmd]) => cmd === "publish_vacancy").length, 1);
  assert.ok(ui.find(node => node.textContent === "Publish selected (0)" && node.disabled));
});
