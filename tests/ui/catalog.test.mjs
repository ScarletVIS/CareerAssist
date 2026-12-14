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
async function screen(respond, chat = false) {
  const content = new Element("div"), toolbar = new Element("div");
  let current = true;
  const calls = [], imported = [], replies = [], batchResults = [];
  const ctx = {lang:"en", content, toolbar, isCurrent:() => current, back() {},
    async invoke(command, args) {
      calls.push([command, args]);
      if (command === "catalog_request_code") return;
      if (command === "catalog_verify_code") return "sample-token";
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
  return {input,click,submit,login,calls,imported,replies,batchResults,content,find,leave:() => { current = false; }};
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
  assert.equal(address.value, "");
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
      return args.item.id + 100;
    }
  });
  find("Select all eligible").onclick();
  await find("Publish selected (2)").onclick();
  assert.deepEqual(calls.map(c=>c.item.id), [1,2]);
  assert.ok(find("The site rejected the vacancy fields."));
  assert.ok(find("Already in catalog #102"));
  reject = false;
  await find("Publish selected (1)").onclick();
  assert.deepEqual(calls.map(c=>c.item.id), [1,2,1]);
  assert.ok(calls.every(c=>!c.retry));
});
