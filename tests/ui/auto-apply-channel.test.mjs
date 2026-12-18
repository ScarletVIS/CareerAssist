import assert from "node:assert/strict";
import test from "node:test";
import {telegramChannelPicker} from "../../desktop/components/auto-apply-channel.mjs";
import {telegramDirectory} from "../../desktop/components/telegram-directory-data.mjs";

class Element {
  children = [];
  value = "";
  focus() { document.activeElement = this; }
  get lastElementChild() { return this.children.at(-1); }
  setAttribute(name, value) { this[name] = value; }
  append(...children) { this.children.push(...children); }
  replaceChildren(...children) { this.children = children; }
  reportValidity() { return Number(this.value) >= this.min && Number(this.value) <= this.max; }
  find(match) {
    if (match(this)) return this;
    for (const child of this.children) {
      const found = child.find(match);
      if (found) return found;
    }
  }
}

const channel = (id, name, mode = "active") =>
  ({id, name, provider: "telegram", query: "https://t.me/" + name, mode, interval: 60, filter: "Go\u001fQA"});
const [first, second] = telegramDirectory;
const selected = channel(41, "custom_jobs");

function setup(t, invoke, sources = [selected]) {
  globalThis.document = {createElement: () => new Element(), createElementNS: () => new Element()};
  t.after(() => { delete globalThis.document; });
  const form = new Element();
  const events = [];
  const picker = telegramChannelPicker({
    tr: (_, en) => en, lang: "en", invoke, isCurrent: () => true,
    settings: {setTelegramAnalysis: (...args) => events.push(args)},
    onSourceAdded: () => events.push("sync"),
  }, form, sources, [41], () => events.push(picker.ready ? picker.channelIds : null));
  const find = text => form.find(node => node.textContent === text);
  function choose(name) {
    const input = form.find(node => node.type === "checkbox" && node.value === name);
    assert.ok(input && !input.disabled);
    input.checked = !input.checked;
    input.onchange();
  }
  return {picker, events, choose, find, form, search: form.find(n => n.type === "search"),
    category: form.find(n => n["aria-label"] === "Category"), connect: find("Connect channels · 0"),
    filter: find("Phrases in post text").children[0], interval: find("Interval, min").children[0]};
}

test("multiple schedules stay selected across search, categories and previews", async t => {
  const calls = [];
  const existing = channel(42, second.channel);
  const {picker, form, search, category, choose, find} = setup(t, (...args) => calls.push(args),
    [selected, {provider: "hh", id: 41, mode: "active"}, existing, channel(43, first.channel, "paused")]);
  assert.deepEqual(picker.channelIds, [41]);
  assert.match(picker.label, /@custom_jobs · Go \| QA · every 60 min/);
  assert.deepEqual(picker.activeSources, [selected, existing]);
  assert.equal(form.find(node => node.value === first.channel).disabled, true);
  search.value = "@" + second.channel.toUpperCase();
  search.oninput();
  assert.equal(form.find(node => node.role === "group").children.length, 1);
  choose(second.channel);
  assert.deepEqual(picker.channelIds, [41, 42]);
  await form.find(n => n.href?.endsWith("/" + second.channel)).onclick({preventDefault() {}});
  assert.deepEqual(calls, [["open_telegram_directory_channel", {channel: second.channel}]]);
  category.value = "backend";
  category.onchange();
  assert.ok(find("No channels found."));
  assert.deepEqual(picker.channelIds, [41, 42]);
  form.find(n => n["aria-label"] === "Remove @custom_jobs").onclick();
  assert.deepEqual(picker.channelIds, [42]);
  find("Clear selection").onclick();
  assert.equal(picker.ready, false);
  assert.equal(document.activeElement, search);
});

test("bulk selection skips paused sources and connects only new matches in one batch", async t => {
  const calls = [];
  const matches = telegramDirectory.filter(item => item.category === first.category).slice(1);
  const created = matches.map(({channel: name}, i) => channel(50 + i, name));
  const {picker, events, category, find, connect, interval, filter} = setup(t, async (...args) => {
    calls.push(args);
    return created;
  }, [selected, channel(42, first.channel, "paused")]);
  category.value = first.category;
  category.onchange();
  find("Select results").onclick();
  assert.ok(matches.length > 1);
  assert.equal(picker.ready, false);
  filter.value = " PHP | Go ";
  interval.value = "2";
  await connect.onclick();
  assert.deepEqual(calls, []);
  interval.value = "90";
  await Promise.all([connect.onclick(), connect.onclick()]);
  assert.deepEqual(calls, [["add_telegram_sources", {channels: matches.map(({channel, name}) => ({channel, name})),
    filter: "PHP | Go", interval: 90, limit: 20}]]);
  assert.equal(picker.ready, true);
  assert.deepEqual(picker.channelIds, [41, ...created.map(s => s.id)]);
  assert.deepEqual(picker.activeSources, [selected, ...created]);
  assert.deepEqual(events, [null, ...created.map(s => [s.id, false]), "sync", picker.channelIds]);
});

test("failed connections keep inputs, and a concurrent stopped schedule stays stopped", async t => {
  const calls = [];
  const {picker, choose, events, connect, filter, form, find} = setup(t, async command => {
    calls.push(command);
    if (calls.length === 1) throw Error("Ошибка / Connection failed");
    return command === "scheduled_sources" ? [selected, channel(55, first.channel, "stopped")] : [];
  });
  choose(first.channel);
  filter.value = "Test";
  await connect.onclick();
  assert.ok(find("Connection failed"));
  assert.equal(filter.value, "Test");
  assert.equal(picker.ready, false);
  await connect.onclick();
  assert.deepEqual(calls, ["add_telegram_sources", "add_telegram_sources", "scheduled_sources"]);
  assert.ok(find("@" + first.channel + " · Schedule inactive"));
  assert.equal(form.find(node => node.value === first.channel).disabled, true);
  assert.equal(picker.ready, false);
  assert.deepEqual(picker.activeSources, [selected]);
  assert.ok(!events.includes("sync"));
});

test("an inactive selection does not hide the reason a new connection failed", async t => {
  const {choose, connect, find} = setup(t, async () => { throw Error("Connection failed"); },
    [channel(41, "custom_jobs", "paused")]);
  choose(first.channel);
  await connect.onclick();
  assert.ok(find("Connection failed"));
  assert.ok(find("@custom_jobs · Schedule inactive"));
});

test("partial add keeps the concurrent schedule and its AI settings", async t => {
  const existing = channel(77, first.channel), created = channel(80, second.channel);
  const {picker, choose, filter, connect, events} = setup(t,
    async command => command === "scheduled_sources" ? [existing, created] : [created], []);
  assert.equal(picker.ready, false);
  choose(first.channel);
  choose(second.channel);
  filter.value = "Rust";
  await connect.onclick();
  assert.deepEqual(picker.channelIds, [77, 80]);
  assert.match(picker.label, /Go \| QA/);
  assert.deepEqual(events, [null, null, [80, false], "sync", [77, 80]]);
});
