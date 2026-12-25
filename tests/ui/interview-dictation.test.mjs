import assert from "node:assert/strict";
import test from "node:test";
import {createDictation} from "../../desktop/components/interview-dictation.mjs";

function setup(respond, options = {}) {
  const calls = [], pending = [], texts = [], links = [], takes = [];
  const element = (tag, textContent = "", className) => ({
    tag, className, textContent,
    append(...children) { this.children = children; },
    setAttribute(name, value) { this[name] = value; },
  });
  const action = (label, onclick, cls) => ({...element("button", label, cls), onclick});
  const control = createDictation({
    id: 17, lang: "en", element, action, tr: (_, en) => en,
    isCurrent: () => true, transcriberReady: () => true, supported: () => true,
    openRecordingSettings: () => links.push("audio"), openTranscriptionSettings: () => links.push("whisper"),
    saveTake: async take => takes.push(take), onPending: value => pending.push(value), onText: value => texts.push(value),
    async invoke(command, args) {
      assert.ok(command.startsWith("rehearsal_voice_"));
      const name = command.slice("rehearsal_voice_".length);
      calls.push([name, args]);
      return respond?.(name, args);
    }, ...options,
  });
  const find = label => control.root.children.find(item => item.textContent === label);
  const click = label => {
    const button = find(label);
    assert.ok(button && !button.hidden && !button.disabled, "Missing action: " + label);
    return button.onclick();
  };
  return {...control, find, click, calls, pending, texts, links, takes,
    error: () => control.root.children.find(item => item.role === "alert").textContent};
}

test("one toggle starts and stops recording and saves the original transcript and WAV once", async () => {
  const ui = setup(command => command === "finish" ? {audio: "pcm", text: "  My answer  "} : null);
  const toggle = ui.find("Record answer");
  const running = ui.click("Record answer");
  assert.ok(ui.find("Record answer").disabled);
  assert.deepEqual(ui.pending, [true]);
  await running;
  assert.equal(ui.find("Stop recording answer"), toggle);
  assert.deepEqual(ui.root.children.filter(item => item.tag === "button" && !item.hidden), [toggle]);
  await ui.click("Stop recording answer");
  assert.deepEqual(ui.calls, ["start", "finish"].map(name => [name, {id: 17}]));
  assert.deepEqual(ui.pending, [true, false]);
  assert.deepEqual(ui.texts, ["My answer"]);
  assert.deepEqual(ui.takes, [{audio: "pcm", transcript: "My answer"}]);
  assert.equal(ui.find("Record answer"), toggle);
  assert.ok(ui.find("Recording saved"));
  ui.reset();
  assert.ok(!ui.find("Recording saved"));
  ui.sync(true);
  assert.ok(ui.find("Record answer").disabled);
  await ui.find("Record answer").onclick();
  assert.equal(ui.calls.length, 2);
});

test("missing Whisper and microphone access failures keep typing available", async () => {
  const unsupported = setup(null, {supported: () => false});
  assert.equal(unsupported.root.hidden, true);
  const absent = setup(null, {transcriberReady: () => false});
  await absent.click("Record answer");
  await absent.click("Set up Whisper");
  assert.deepEqual(absent.links, ["whisper"]);
  assert.deepEqual(absent.pending, []);
  assert.deepEqual(absent.calls, []);
  const denied = setup(() => { throw new Error("Проверьте доступ. / Check access."); });
  await denied.click("Record answer");
  assert.equal(denied.error(), "Check access.");
  await denied.click("Set up microphone");
  assert.deepEqual(denied.links, ["audio"]);
  assert.deepEqual(denied.pending, [true, false]);
  assert.deepEqual(denied.texts, []);
});

test("keeps audio after transcription errors and retries without recapturing", async () => {
  let retry = 0;
  const ui = setup(name => {
    if (name === "finish") return {audio: "wav", text: "", interrupted: true, error: "Try again"};
    if (name === "transcribe") {
      if (!retry++) throw new Error("Busy");
      return "Recovered";
    }
  });
  await ui.click("Record answer");
  await ui.click("Stop recording answer");
  assert.equal(ui.error(), "Try again");
  await ui.click("Retry dictation");
  assert.equal(ui.error(), "Busy");
  assert.deepEqual(ui.pending, [true]);
  assert.deepEqual(ui.texts, []);
  await ui.click("Retry dictation");
  assert.deepEqual(ui.calls.slice(2), Array(2).fill(["transcribe", {audio: "wav"}]));
  assert.deepEqual(ui.texts, ["Recovered"]);
  assert.ok(ui.find("Recording interrupted. The clip was saved."));
  assert.deepEqual(ui.pending, [true, false]);
});

test("discarding audio after empty recognition does not issue a second native stop", async () => {
  const ui = setup(name => name === "finish" ? {text: " ", audio: "wav"} : null);
  await ui.click("Record answer");
  await ui.click("Stop recording answer");
  assert.match(ui.error(), /No speech/);
  await ui.click("Discard clip");
  assert.deepEqual(ui.calls.map(([name]) => name), ["start", "finish"]);
  assert.deepEqual(ui.pending, [true, false]);
  assert.deepEqual(ui.texts, []);
});

test("suppresses a late transcript after navigation", async () => {
  const ui = setup(name => name === "finish" ? {text: "Late transcript", audio: "wav"} : null);
  await ui.click("Record answer");
  const finished = ui.click("Stop recording answer");
  ui.close();
  await finished;
  assert.deepEqual(ui.texts, []);
});

test("a microphone that opens after the page closes is released", async () => {
  const ui = setup();
  const connecting = ui.click("Record answer");
  ui.close();
  await connecting;
  assert.deepEqual(ui.calls.map(([name]) => name), ["start", "cancel"]);
});

test("stops at ten minutes of active recording and ignores a stale microphone check", async t => {
  let now = 0, tick, resolveCheck;
  t.mock.method(Date, "now", () => now);
  t.mock.method(globalThis, "setInterval", fn => { tick = fn; return 1; });
  t.mock.method(globalThis, "clearInterval", () => {});
  const ui = setup(command => {
    if (command === "running") return new Promise(resolve => { resolveCheck = resolve; });
    if (command === "finish") return {text: "Time limit"};
  });
  await ui.click("Record answer");
  now = 2000;
  tick();
  await ui.click("Stop recording answer");
  await ui.click("Record answer");
  resolveCheck(false);
  await new Promise(resolve => setImmediate(resolve));
  assert.ok(ui.find("0:00 / 10:00"));
  assert.deepEqual(ui.pending, [true, false, true]);
  now += 600000;
  tick();
  await new Promise(resolve => setImmediate(resolve));
  assert.deepEqual(ui.texts, ["Time limit", "Time limit"]);
  assert.deepEqual(ui.pending, [true, false, true, false]);
});

test("cancelling Whisper ignores late text both on finish and on retry", async () => {
  for (const retry of [false, true]) {
    let finish;
    const ui = setup(name => {
      if (retry && name === "finish") return {error: "Offline", audio: "pcm"};
      if (name === "finish" || name === "transcribe") return new Promise(resolve => { finish = resolve; });
    });
    await ui.click("Record answer");
    if (retry) await ui.click("Stop recording answer");
    const waiting = ui.click(retry ? "Retry dictation" : "Stop recording answer");
    await ui.click("Cancel transcription");
    assert.deepEqual(ui.calls.at(-1), ["cancel", {id: retry ? 0 : 17}]);
    finish(retry ? "Late" : {text: "Late"});
    await waiting;
    assert.deepEqual(ui.texts, []);
    assert.deepEqual(ui.pending, [true, false]);
    assert.ok(!ui.find("Record answer").disabled);
  }
});

test("retry cancellation also covers slow WAV decoding before the session opens", async t => {
  let tick, finish, count = 0;
  t.mock.method(globalThis, "setTimeout", fn => { tick = fn; return 1; });
  t.mock.method(globalThis, "clearTimeout", () => { tick = null; });
  const ui = setup(name => {
    if (name === "finish") return {error: "Offline", audio: "pcm"};
    if (name === "transcribe") return new Promise(resolve => { finish = resolve; });
    if (name === "cancel" && ++count === 2) finish("Discard me");
  });
  await ui.click("Record answer");
  await ui.click("Stop recording answer");
  const transcription = ui.click("Retry dictation");
  await ui.click("Cancel transcription");
  tick();
  await transcription;
  assert.equal(count, 2);
  assert.equal(tick, null);
  assert.deepEqual(ui.texts, []);
  assert.deepEqual(ui.pending, [true, false]);
});

test("saving a clip can be retried without another capture, transcription or insert", async () => {
  let attempts = 0;
  const ui = setup(() => ({audio: "pcm", text: "Original"}), {
    saveTake: async take => {
      assert.deepEqual(take, {audio: "pcm", transcript: "Original"});
      if (!attempts++) throw Error("Disk full");
    },
  });
  await ui.click("Record answer");
  await ui.click("Stop recording answer");
  assert.match(ui.error(), /Disk full/);
  assert.deepEqual(ui.pending, [true]);
  await ui.click("Retry saving");
  assert.deepEqual(ui.texts, ["Original"]);
  assert.deepEqual(ui.calls.map(call => call[0]), ["start", "finish"]);
  assert.equal(attempts, 2);
  assert.deepEqual(ui.pending, [true, false]);
});
