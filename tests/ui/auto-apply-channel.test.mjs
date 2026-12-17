import assert from "node:assert/strict";
import test from "node:test";
import {telegramChannelPicker} from "../../desktop/components/auto-apply-channel.mjs";
import {telegramDirectory} from "../../desktop/components/telegram-directory-data.mjs";

class Element {
  children = [];
  value = "";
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
  globalThis.document = {createElement: () => new Element()};
  t.after(() => { delete globalThis.document; });
  const form = new Element();
  const events = [];
  const picker = telegramChannelPicker({
    tr: (_, en) => en, lang: "en", invoke, isCurrent: () => true,
    settings: {setTelegramAnalysis: (...args) => events.push(args)},
    onSourceAdded: () => events.push("sync"),
  }, form, sources, 41, () => events.push(picker.value));
  const find = text => form.find(node => node.textContent === text);
  function choose(name) {
    const input = form.find(node => node.type === "radio" && node.value === name);
    assert.ok(input && !input.disabled);
    input.checked = true;
    input.onchange();
  }
  return {picker, events, choose, find, form, search: find("Job channel").children[0],
    category: find("Category").children[0], connect: find("Connect channel"),
    filter: find("Phrases in post text").children[0], interval: find("Interval, min").children[0]};
}

test("active schedules and directory entries share one choice, with search, categories and preview", async t => {
  const calls = [];
  const existing = channel(42, second.channel);
  const {picker, form, search, category, choose, find} = setup(t, (...args) => calls.push(args),
    [selected, {provider: "hh", id: 41, mode: "active"}, existing, channel(43, first.channel, "paused")]);
  assert.equal(picker.value, "41");
  assert.match(picker.label, /@custom_jobs · Go \| QA · every 60 min/);
  assert.deepEqual(picker.activeSources, [selected, existing]);
  assert.equal(form.find(node => node.value === first.channel).disabled, true);
  search.value = "@" + second.channel.toUpperCase();
  search.oninput();
  assert.equal(form.find(node => node.role === "radiogroup").children.length, 1);
  choose(second.channel);
  assert.equal(picker.value, "42");
  category.value = "backend";
  category.onchange();
  assert.ok(find("No channels found."));
  assert.equal(picker.value, "42");
  assert.deepEqual(calls, []);
  await find("Preview channel").onclick();
  assert.deepEqual(calls, [["open_telegram_directory_channel", {channel: second.channel}]]);
});

test("connecting a new channel requires an explicit action, then allows switching back", async t => {
  const calls = [];
  const created = channel(50, first.channel);
  const {picker, choose, events, connect, interval, filter} = setup(t, async (...args) => {
    calls.push(args);
    return [created];
  });
  choose(first.channel);
  assert.equal(picker.value, "");
  filter.value = " PHP | Go ";
  interval.value = "2";
  await connect.onclick();
  assert.deepEqual(calls, []);
  interval.value = "90";
  await Promise.all([connect.onclick(), connect.onclick()]);
  assert.deepEqual(calls, [["add_telegram_sources", {channels: [{channel: first.channel, name: first.name}],
    filter: "PHP | Go", interval: 90, limit: 20}]]);
  assert.equal(picker.value, "50");
  assert.deepEqual(picker.activeSources, [selected, created]);
  assert.deepEqual(events, ["", [50, false], "sync", "50"]);
  choose("custom_jobs");
  assert.equal(picker.value, "41");
  choose(first.channel);
  assert.equal(picker.value, "50");
  assert.equal(calls.length, 1);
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
  assert.equal(picker.value, "");
  await connect.onclick();
  assert.deepEqual(calls, ["add_telegram_sources", "add_telegram_sources", "scheduled_sources"]);
  assert.ok(find("Enable the channel in your schedule settings."));
  assert.equal(form.find(node => node.value === first.channel).disabled, true);
  assert.equal(picker.value, "");
  assert.deepEqual(picker.activeSources, [selected]);
  assert.ok(!events.includes("sync"));
});

test("an existing schedule wins a concurrent add without overwriting its filter or AI settings", async t => {
  const existing = channel(77, first.channel);
  const {picker, choose, filter, connect, events} = setup(t,
    async command => command === "scheduled_sources" ? [existing] : [], []);
  assert.equal(picker.value, "");
  choose(first.channel);
  filter.value = "Rust";
  await connect.onclick();
  assert.equal(picker.value, "77");
  assert.match(picker.label, /Go \| QA/);
  assert.deepEqual(events, ["", "77"]);
});
