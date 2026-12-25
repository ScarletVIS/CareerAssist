import assert from "node:assert/strict";
import test from "node:test";
import {createAnswerTakes} from "../../desktop/components/interview-takes.mjs";

class Element {
  children = [];
  attributes = {};
  constructor(tag) { this.tag = tag; }
  setAttribute(key, value) { this.attributes[key] = value; }
  append(...children) { this.children.push(...children); }
  replaceChildren(...children) { this.children = children; }
  showModal() { this.open = true; }
  close() { this.open = false; }
  focus() { document.activeElement = this; }
}

const take = (recordingId, ...path) => ({
  recordingId, index: 1, path, transcript: "My answer <b>" + recordingId + "</b>", seconds: 12, createdAt: 1712066666,
});
const rows = [take(8, "How?", "What next?"), take(7, "Why?", "What next?"), take(6), take(5)];

function setup(t, respond = () => "AQI=", settings = {}) {
  const players = [], revoked = [], calls = [], busy = [], removed = [];
  globalThis.document = {createElement: tag => new Element(tag)};
  globalThis.Audio = class {
    currentTime = 0;
    duration = 11.9;
    readyState = 1;
    constructor(url) { this.url = url; players.push(this); }
    async play() { this.paused = false; }
    pause() { this.paused = true; }
  };
  t.after(() => {
    delete globalThis.document;
    delete globalThis.Audio;
  });
  t.mock.method(URL, "createObjectURL", () => "blob:" + players.length);
  t.mock.method(URL, "revokeObjectURL", url => revoked.push(url));
  const controller = createAnswerTakes({id: 23, lang: "en", tr: (_, en) => en, isCurrent: () => true,
    onBusy: state => busy.push(state), onDelete: id => removed.push(id), ...settings,
    invoke: async (...args) => { calls.push(args); return respond(...args); }});
  const all = el => [el, ...el.children.flatMap(all)];
  const find = predicate => all(controller.root).find(predicate);
  const click = name => find(el => el.tag === "button"
    && (el.textContent === name || el.attributes["aria-label"] === name)).onclick();
  const select = find(el => el.tag === "select");
  const seek = find(el => el.type === "range");
  const transcript = find(el => el.id === "take-transcript");
  const error = find(el => el.id === "take-error");
  return {...controller, players, revoked, calls, busy, removed, find, click, select, seek, transcript, error};
}

test("root keeps earlier follow-ups visible, nested questions filter by the full path", t => {
  const ui = setup(t);
  ui.bind([], []);
  assert.ok(ui.root.hidden);
  ui.bind(rows, []);
  assert.ok(!ui.root.hidden);
  assert.equal(ui.select.value, "6");
  assert.equal(ui.select.children.length, 4);
  assert.ok(ui.transcript.hidden);
  ui.click("Transcript");
  assert.equal(ui.transcript.textContent, "My answer <b>6</b>");
  assert.ok(!ui.transcript.hidden);
  ui.select.value = "8";
  ui.select.onchange();
  assert.ok(ui.transcript.hidden);
  assert.match(ui.find(el => el.className === "take-question").textContent, /How\? › What next\?/);
  ui.bind(rows, ["Why?", "What next?"]);
  assert.equal(ui.select.children.length, 1);
  assert.equal(ui.select.value, "7");
  assert.ok(ui.select.hidden);
  ui.bind(rows, ["What next?"]);
  assert.ok(ui.root.hidden);
  assert.deepEqual(ui.calls, []);
});

test("playback fetches one local WAV on demand, seeks and resumes without refetching", async t => {
  const ui = setup(t);
  ui.bind(rows, []);
  ui.seek.value = "3";
  ui.seek.oninput();
  await ui.click("Play answer");
  const [player] = ui.players;
  player.onloadedmetadata();
  assert.equal(player.currentTime, 3);
  player.currentTime = 5.4;
  player.ontimeupdate();
  assert.equal(ui.seek.attributes["aria-valuetext"], "0:05 / 0:12");
  ui.click("Pause playback");
  assert.ok(player.paused);
  ui.seek.value = "8";
  ui.seek.oninput();
  await ui.click("Play answer");
  assert.equal(player.currentTime, 8);
  assert.equal(player.paused, false);
  assert.deepEqual(ui.calls, [["interview_take_audio", {id: 23, recordingId: 6}]]);
  player.onended();
  assert.equal(ui.seek.value, "0");
  assert.deepEqual(ui.revoked, [player.url]);
  assert.deepEqual(ui.busy, []);
});

test("changing questions, disabling controls and closing release audio and prevent stale playback", async t => {
  let resolve;
  const ui = setup(t, () => new Promise(done => { resolve = done; }));
  ui.bind(rows, []);
  const late = ui.click("Play answer");
  ui.bind(rows, ["How?", "What next?"]);
  resolve("AQI=");
  await late;
  assert.deepEqual(ui.players, []);
  const started = ui.click("Play answer");
  resolve("AQI=");
  await started;
  ui.sync(true);
  assert.ok(ui.players[0].paused);
  assert.deepEqual(ui.revoked, ["blob:0"]);
  ui.sync(false);
  const closed = ui.click("Play answer");
  ui.close();
  resolve("AQI=");
  await closed;
  assert.equal(ui.players.length, 1);
});

test("delete requires confirmation and updates the selected recording only after success", async t => {
  let fail = true;
  const ui = setup(t, () => { if (fail) throw Error("Unable to delete"); });
  ui.bind(rows, []);
  ui.click("Delete answer recording");
  ui.click("Cancel");
  assert.ok(!ui.calls.length);
  ui.click("Delete answer recording");
  await ui.click("Delete recording");
  assert.equal(ui.select.value, "6");
  assert.deepEqual(ui.removed, []);
  assert.match(ui.error.textContent, /Could not delete/);
  fail = false;
  ui.click("Delete answer recording");
  await ui.click("Delete recording");
  assert.deepEqual(ui.removed, [6]);
  assert.equal(ui.select.value, "5");
  assert.equal(ui.select.children.length, 3);
  assert.deepEqual(ui.calls.at(-1), ["interview_take_delete", {id: 23, recordingId: 6}]);
  assert.deepEqual(ui.busy, [true, false, true, false]);
  ui.bind([take(5)], []);
  ui.click("Delete answer recording");
  await ui.click("Delete recording");
  assert.ok(ui.root.hidden);
});

const metrics = {
  durationMs: 12000, words: 23, reliable: true, wordsPerMinute: 138, pauseCount: 1, pauseMs: 1200,
  longestPauses: [{startMs: 5000, durationMs: 1200}], fillers: [{phrase: "um", count: 2}],
};
const feedback = {pace: "Steady.", pauses: "One break.", fillers: "Check the opening.",
  recommendations: ["Try a shorter opening."]};
const settings = {options: () => ({provider: "ollama", model: "local"})};

test("local estimates, playback from a pause, explicit coaching and a failed retry", async t => {
  let fail = false;
  const ui = setup(t, command => {
    if (command === "interview_take_metrics") return metrics;
    if (command === "interview_take_audio") return "AQI=";
    if (fail) throw Error("Сбой / Try again");
    return {metrics, feedback};
  }, settings);
  ui.bind(rows, []);
  await ui.click("Speech delivery");
  assert.deepEqual(ui.calls, [["interview_take_metrics", {id: 23, recordingId: 6}]]);
  assert.ok(ui.find(el => el.textContent === "138 wpm"));
  assert.ok(ui.find(el => el.textContent === "“um” × 2"));
  assert.match(ui.find(el => el.id === "delivery-notice").textContent, /Ollama.*original transcript/);
  await ui.click("Replay pause 0:05 · 1.2 s");
  ui.players[0].onloadedmetadata();
  assert.equal(ui.players[0].currentTime, 4);
  await ui.click("Analyze delivery with AI");
  assert.deepEqual(ui.calls.at(-1), ["interview_take_analyze", {id: 23, recordingId: 6,
    provider: "ollama", model: "local", language: "en"}]);
  fail = true;
  await ui.click("Analyze again");
  assert.equal(ui.find(el => el.id === "delivery-status").textContent, "Try again");
  assert.ok(ui.find(el => el.textContent === feedback.recommendations[0]));
  assert.equal(ui.players[0].paused, false);
});

test("saved coaching opens offline and unreliable timings are not reported as zero pauses", async t => {
  const ui = setup(t, () => ({...metrics, reliable: false, wordsPerMinute: null}));
  ui.bind([{...take(5), delivery: {metrics, feedback}}, take(3)], []);
  await ui.click("Speech delivery");
  assert.ok(ui.find(el => el.textContent === feedback.pauses));
  assert.deepEqual(ui.calls, []);
  ui.select.value = "3";
  ui.select.onchange();
  await ui.click("Speech delivery");
  assert.ok(ui.find(el => String(el.textContent).includes("Too little clear speech")));
  assert.equal(ui.find(el => el.textContent === "Pauses ≥ 0.5 s"), undefined);
  assert.equal(ui.find(el => el.textContent === feedback.pauses), undefined);
  assert.ok(ui.find(el => el.textContent === "Analyze delivery with AI").hidden);
});

test("switching takes during analysis never shows advice for the wrong answer", async t => {
  let finish;
  const ui = setup(t, command => command === "interview_take_metrics" ? metrics :
    new Promise(resolve => { finish = resolve; }), settings);
  ui.bind(rows, []);
  await ui.click("Speech delivery");
  const pending = ui.click("Analyze delivery with AI");
  assert.ok(ui.find(el => el.textContent === "Analyze delivery with AI").disabled);
  ui.select.value = "5";
  ui.select.onchange();
  await ui.click("Speech delivery");
  finish({metrics, feedback});
  await pending;
  assert.equal(ui.find(el => el.textContent === feedback.pace), undefined);
  ui.select.value = "6";
  ui.select.onchange();
  await ui.click("Speech delivery");
  assert.ok(ui.find(el => el.textContent === feedback.pace));
  assert.equal(ui.calls.length, 3);
});

test("reopening during analysis reuses the pending request and hides unreliable timing advice", async t => {
  let finish;
  const uncertain = {...metrics, reliable: false, wordsPerMinute: null};
  const ui = setup(t, command => command === "interview_take_metrics" ? uncertain :
    new Promise(resolve => { finish = resolve; }), settings);
  ui.bind(rows, []);
  await ui.click("Speech delivery");
  const pending = ui.click("Analyze delivery with AI");
  ui.close();
  const reopened = setup(t, () => assert.fail("unexpected request"), settings);
  reopened.bind(rows, []);
  await reopened.click("Speech delivery");
  assert.ok(reopened.find(el => el.textContent === "Analyze delivery with AI").disabled);
  finish({metrics: uncertain, feedback});
  await pending;
  assert.ok(reopened.find(el => el.textContent === feedback.fillers));
  assert.equal(reopened.find(el => el.textContent === feedback.pace), undefined);
  assert.equal(reopened.find(el => el.textContent === feedback.pauses), undefined);
  assert.deepEqual(reopened.calls, []);
});
