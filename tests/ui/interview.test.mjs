import assert from "node:assert/strict";
import test from "node:test";
import {createInterviewGeneration, renderInterview} from "../../desktop/components/interview.mjs";

class Element {
  children = [];
  attributes = {};
  value = "";
  textContent = "";
  constructor(tag) { this.tag = tag; }
  append(...children) {
    for (const child of children) child.parentElement = this;
    this.children.push(...children);
  }
  replaceChildren(...children) { this.children = []; this.append(...children); }
  setAttribute(key, value) { this.attributes[key] = value; }
  querySelectorAll(tag) { return tree(this).slice(1).filter(node => node.tag === tag); }
  querySelector(tag) { return this.querySelectorAll(tag)[0]; }
  focus() { document.activeElement = this; }
  scrollIntoView() { this.scrolledIntoView = true; }
  showModal() { this.open = true; }
  close() { this.open = false; }
}

const job = {
  vacancyTitle: "Backend developer", company: "Workshop",
  hasApplication: false, revision: null, questions: [],
  cases: [{id: 17, title: "Release automation"}],
};
const pipeline = {
  question: "How did you automate deployments?",
  caseIds: [17], answer: "I set up GitLab runners.", followUp: "How did you measure the impact?", clarifications: [],
};
const monitoring = {
  question: "How do you monitor a service?", caseIds: [], answer: "", followUp: null, clarifications: [],
};
const collaboration = {
  question: "How do you coordinate releases with other teams?", caseIds: [17], answer: "", followUp: null, clarifications: [],
};
const plan = {...job, questions: [pipeline, monitoring, collaboration]};
const ai = {provider: "ollama", models: {ollama: "test-model"}};
const transcript = "HR: Have you shipped a service?\nMe: I released the reporting API.";
const analysis = {
  summary: "The screening focused on releases.",
  questions: ["Have you shipped a service?"],
  agreements: [],
  improvements: ["Explain how you coordinated the release."],
  nextSteps: ["Prepare a release example."],
};

const tree = node => [node, ...node.children.flatMap(tree)];

function deferred() {
  let resolve, reject;
  const promise = new Promise((accept, deny) => { resolve = accept; reject = deny; });
  return {promise, resolve, reject};
}

async function screen(t, respond, preferences = ai, recording, viewOptions = {}) {
  if (!globalThis.document) {
    globalThis.document = {createElement: tag => new Element(tag)};
    t.after(() => { delete globalThis.document; });
  }
  const content = new Element("main");
  const toolbar = new Element("header");
  const calls = [];
  const opened = [];
  let pending = false;
  let writingScreening = false;
  let recordingPending = false;
  let active = true;
  let refreshes = 0;
  const examples = new Element("section");
  const title = new Element("h2");
  title.textContent = "Examples for your interview";
  examples.append(title);
  async function invoke(command, args) {
    if (command.startsWith("interview_recording_") && !recording) return {supported: false, phase: "idle"};
    const {onProgress, ...payload} = args ?? {};
    calls.push([command, args && structuredClone(payload)]);
    return (command.startsWith("interview_recording_") ? recording : respond)(command, args);
  }
  const interviewGeneration = createInterviewGeneration({invoke, makeChannel: () => ({})});
  await renderInterview({content, toolbar, lang: "en", id: 3, isCurrent: () => active,
    loadExamples: async () => examples, interviewGeneration, ...viewOptions,
    back() {}, getAiPreferences: () => preferences, openSettings: () => opened.push("settings"),
    onSaved: () => { refreshes++; }, openApplication: id => opened.push(id),
    setDraftPending: value => { pending = value; },
    setScreeningWritePending: value => { writingScreening = value; },
    setRecordingPending: value => { recordingPending = value; },
    invoke});
  const find = predicate => [...tree(content), ...tree(toolbar)].find(predicate);
  const button = title => find(node => node.tag === "button" && node.textContent === title);
  const label = title => find(node => node.tag === "label" && node.textContent === title)?.children[0];
  const value = title => label(title)?.value;
  function edit(title, text) {
    const input = label(title);
    assert.ok(input, `Expected a field named "${title}"`);
    input.value = text;
    input.oninput();
  }
  return {find, button, value, edit, calls, opened, pending: () => pending, writingScreening: () => writingScreening,
    recordingPending: () => recordingPending,
    refreshes: () => refreshes, leave: () => { active = false; },
    status: () => find(node => node.attributes.role === "status" && !node.id).textContent,
    error: () => find(node => node.attributes.role === "alert" && !node.id).textContent,
    screeningStatus: () => find(node => node.id === "interview-screening-status").textContent,
    screeningError: () => find(node => node.id === "interview-screening-error").textContent,
    screeningResult: () => find(node => node.attributes["aria-labelledby"] === "interview-screening-analysis")};
}

test("opens the linked report example and can jump to the start of the examples", async t => {
  const examples = new Element("section");
  const title = new Element("h2");
  title.textContent = "Examples for your interview";
  const project = new Element("article");
  project.dataset = {exampleKey: "Проект-17"};
  const workplace = new Element("article");
  workplace.dataset = {exampleKey: "Место работы-17"};
  examples.append(title, project, workplace);

  const ui = await screen(t, () => job, ai, undefined, {
    exampleKey: "Место работы-17", loadExamples: async () => examples,
  });
  assert.equal(ui.find(node => node.className === "card interview-examples"), examples);
  assert.equal(document.activeElement, workplace);
  assert.equal(workplace.scrolledIntoView, true);
  ui.button("Go to examples").onclick();
  assert.equal(document.activeElement, title);
  assert.equal(title.scrolledIntoView, true);
});

test("opens locally, prepares questions from the vacancy and saves answers to the same application", async t => {
  let saved;
  const respond = (command, args) => {
    if (command === "interview_get") return saved ?? job;
    if (command === "interview_generate") {
      args.onProgress.onmessage("generating");
      return plan;
    }
    assert.equal(command, "interview_save");
    assert.equal(args.revision, null);
    saved = {...plan, questions: args.questions, hasApplication: true, revision: "revision-1"};
    return saved;
  };
  const ui = await screen(t, respond);
  assert.deepEqual(ui.calls, [["interview_get", {id: 3}]]);
  const vacancyTitle = ui.find(node => node.textContent === "Backend developer · Workshop");
  assert.equal(vacancyTitle.hidden, false);
  assert.ok(ui.button("Open application").hidden);
  assert.equal(ui.pending(), false);

  await ui.button("Generate questions with AI").onclick();
  assert.deepEqual(ui.calls.at(-1), ["interview_generate", {
    id: 3, provider: "ollama", model: "test-model", language: "en",
  }]);
  assert.ok(ui.find(node => node.tag === "li" && node.textContent === "Release automation"));
  assert.equal(ui.pending(), true);
  assert.equal(document.activeElement.textContent, pipeline.question);
  assert.equal(ui.value("Interview answer"), pipeline.answer);
  ui.edit("Interview answer", "I set up two GitLab runners and a deployment pipeline.");

  ui.button(monitoring.question).onclick();
  assert.equal(ui.button("Refine with AI"), undefined);
  ui.edit("Interview answer", "I monitor latency and error rates.");
  ui.button(pipeline.question).onclick();
  assert.equal(ui.value("Interview answer"), "I set up two GitLab runners and a deployment pipeline.");

  await ui.button("Save to application").onclick();
  assert.deepEqual(ui.calls.at(-1), ["interview_save", {id: 3, revision: null, questions: [
    {...pipeline, answer: "I set up two GitLab runners and a deployment pipeline."},
    {...monitoring, answer: "I monitor latency and error rates."}, collaboration,
  ]}]);
  assert.equal(ui.pending(), false);
  assert.equal(ui.refreshes(), 1);
  ui.button("Open application").onclick();
  assert.deepEqual(ui.opened, [3]);

  const reopened = await screen(t, respond);
  assert.deepEqual(reopened.calls, [["interview_get", {id: 3}]]);
  assert.equal(reopened.value("Interview answer"), "I set up two GitLab runners and a deployment pipeline.");
  assert.ok(reopened.button("Save to application").disabled);
  assert.equal(reopened.button("Generate questions with AI").parentElement.hidden, true);
});

test("keeps the edited answer and pending detail through provider and save errors", async t => {
  let offline = true, stale = true;
  const current = {...plan, hasApplication: true, revision: "revision-4"};
  const detail = "Deployments fell from 30 to 10 minutes.";
  const updated = {
    ...pipeline, answer: `${pipeline.answer} ${detail}`, followUp: null,
    clarifications: [{question: pipeline.followUp, answer: detail}],
  };
  const ui = await screen(t, (command, args) => {
    if (command === "interview_get") return current;
    if (command === "interview_refine") {
      assert.equal(args.item.answer, "I configured the build and deploy jobs.");
      assert.equal(args.detail, detail);
      if (offline) throw Error("Нет подключения. / Provider unavailable.");
      return updated;
    }
    assert.equal(command, "interview_save");
    assert.equal(args.revision, "revision-4");
    if (stale) throw Error("SQLite busy");
    return {...current, revision: "revision-5", questions: args.questions};
  });
  ui.edit("Interview answer", "I configured the build and deploy jobs.");
  ui.edit(pipeline.followUp, detail);
  await ui.button("Refine with AI").onclick();
  assert.equal(ui.error(), "Provider unavailable.");
  ui.button(monitoring.question).onclick();
  ui.button(pipeline.question).onclick();
  assert.equal(ui.value("Interview answer"), "I configured the build and deploy jobs.");
  assert.equal(ui.value(pipeline.followUp), detail);

  offline = false;
  await ui.button("Refine with AI").onclick();
  assert.equal(ui.button("Refine with AI"), undefined);
  assert.equal(ui.value("Interview answer"), updated.answer);
  assert.ok(ui.find(node => node.tag === "dd" && node.textContent === detail));
  await ui.button("Save to application").onclick();
  assert.equal(ui.error(), "SQLite busy");
  assert.equal(ui.pending(), true);
  assert.equal(ui.value("Interview answer"), updated.answer);

  stale = false;
  await ui.button("Save to application").onclick();
  assert.equal(ui.pending(), false);
  assert.equal(ui.refreshes(), 1);
  assert.equal(ui.calls.filter(([name]) => name === "interview_refine").length, 2);
});

test("saves manual edits locally without an AI provider and retains any unsubmitted detail", async t => {
  const current = {...plan, hasApplication: true, revision: "revision-3"};
  const ui = await screen(t, (command, args) => command === "interview_get"
    ? current : {...current, revision: "revision-4", questions: args.questions}, {});
  assert.ok(ui.button("Refine with AI").disabled);
  ui.button("Open AI settings").onclick();
  assert.deepEqual(ui.opened, ["settings"]);
  ui.edit("Interview answer", "I built and maintained the CI pipeline.");
  ui.edit(pipeline.followUp, "More context that I want to keep.");
  await ui.button("Save to application").onclick();
  assert.deepEqual(ui.calls.map(([name]) => name), ["interview_get", "interview_save"]);
  assert.match(ui.status(), /detail has not been applied/);
  assert.equal(ui.pending(), true);
  assert.equal(ui.value(pipeline.followUp), "More context that I want to keep.");
});

test("updates queued progress and opens questions completed on another page", async t => {
  const result = deferred();
  const completions = [];
  let sendProgress;
  let requests = 0;
  const interviewGeneration = createInterviewGeneration({
    makeChannel: () => ({}),
    onComplete: completion => completions.push(completion),
    invoke(command, {onProgress}) {
      assert.equal(command, "interview_generate");
      requests++;
      sendProgress = onProgress.onmessage;
      return result.promise;
    },
  });
  const open = () => screen(t, () => job, ai, undefined, {interviewGeneration});
  const first = await open();
  const waiting = first.button("Generate questions with AI").onclick();
  sendProgress("waiting");
  assert.match(first.status(), /will start automatically/);
  assert.equal(first.error(), "");
  assert.ok(first.button("Generate questions with AI").disabled);
  first.leave();

  const reopened = await open();
  assert.match(reopened.status(), /will start automatically/);
  await reopened.button("Generate questions with AI").onclick();
  assert.equal(requests, 1);
  sendProgress("generating");
  assert.match(reopened.status(), /Finding questions/);
  assert.equal(completions.length, 0);
  reopened.leave();

  result.resolve(plan);
  await waiting;
  assert.equal(reopened.button(pipeline.question), undefined);
  assert.equal(reopened.pending(), false);
  assert.deepEqual(completions, [{id: 3, failed: false, vacancyTitle: job.vacancyTitle, company: job.company}]);

  const ready = await open();
  assert.equal(ready.value("Interview answer"), pipeline.answer);
  assert.match(ready.status(), /Review your draft answers/);
  assert.equal(ready.pending(), true);
});

test("clearing an interview generation suppresses late progress, drafts and completion notices", async t => {
  const result = deferred();
  const completions = [];
  let sendProgress;
  const interviewGeneration = createInterviewGeneration({
    makeChannel: () => ({}),
    onComplete: completion => completions.push(completion),
    invoke(_command, {onProgress}) {
      sendProgress = onProgress.onmessage;
      return result.promise;
    },
  });
  const ui = await screen(t, () => job, ai, undefined, {interviewGeneration});
  const waiting = ui.button("Generate questions with AI").onclick();
  sendProgress("waiting");
  interviewGeneration.clear();
  sendProgress("generating");
  assert.match(ui.status(), /will start automatically/);
  result.resolve(plan);
  await waiting;
  assert.equal(ui.button(pipeline.question), undefined);
  assert.equal(ui.status(), "");
  assert.deepEqual(completions, []);
});

test("reports a failed queued generation once and enables retry", async t => {
  const result = deferred();
  const completions = [];
  const interviewGeneration = createInterviewGeneration({
    makeChannel: () => ({}),
    onComplete: completion => completions.push(completion),
    invoke(_command, {onProgress}) {
      onProgress.onmessage("waiting");
      return result.promise;
    },
  });
  const ui = await screen(t, () => job, ai, undefined, {interviewGeneration});
  const waiting = ui.button("Generate questions with AI").onclick();
  result.reject(Error("Нет подключения. / Provider unavailable."));
  await waiting;
  assert.equal(ui.status(), "");
  assert.equal(ui.error(), "Provider unavailable.");
  assert.equal(ui.button("Generate questions with AI").disabled, false);
  assert.deepEqual(completions, [{id: 3, failed: true, vacancyTitle: job.vacancyTitle, company: job.company}]);
});

test("saves a transcript locally without AI and restores it on reopening the interview", async t => {
  let saved;
  const respond = (command, args) => {
    if (command === "interview_get") return {...job, hasApplication: Boolean(saved), screening: saved ?? null};
    assert.equal(command, "interview_screening_save");
    assert.deepEqual(args, {id: 3, revision: null, transcript});
    return saved = {revision: "screening-1", transcript, analysis: null};
  };
  const ui = await screen(t, respond, {});
  assert.ok(ui.button("Save transcript").disabled);
  assert.ok(ui.button("Analyze with AI").disabled);
  ui.edit("HR screening transcript", " \n ");
  assert.equal(ui.pending(), false);
  assert.ok(ui.button("Save transcript").disabled);
  ui.edit("HR screening transcript", "a".repeat(100_001));
  assert.ok(ui.button("Save transcript").disabled);
  assert.match(ui.find(node => node.id === "interview-transcript-limit").textContent, /100,000/);
  ui.edit("HR screening transcript", " \n" + transcript + "\n ");
  assert.ok(ui.pending());
  await ui.button("Save transcript").onclick();
  assert.equal(ui.screeningStatus(), "Transcript saved.");
  assert.ok(!ui.pending());
  assert.equal(ui.refreshes(), 1);
  assert.ok(!ui.button("Open application").hidden);

  const reopened = await screen(t, respond, {});
  assert.deepEqual(reopened.calls, [["interview_get", {id: 3}]]);
  assert.equal(reopened.value("HR screening transcript"), transcript);
  assert.ok(reopened.button("Save transcript").disabled);
});

test("keeps edits when either screening command fails and reopens a successful analysis", async t => {
  let failed = true, saved;
  const outcomes = [];
  const respond = (command, args) => {
    if (command === "interview_get") return {...job, hasApplication: Boolean(saved), screening: saved ?? null};
    if (command === "interview_screening_save") throw Error("SQLite busy");
    assert.equal(command, "interview_screening_analyze");
    assert.deepEqual(args, {id: 3, revision: null, transcript, provider: "ollama", model: "test-model", language: "en"});
    if (failed) throw Error("Нет подключения. / Provider unavailable.");
    return saved = {revision: "screening-2", transcript, analysis};
  };
  const ui = await screen(t, respond, ai, undefined, {onScreeningTaskComplete: outcome => outcomes.push(outcome)});
  assert.match(ui.find(node => node.id === "interview-screening-disclosure").textContent, /Ollama receives the transcript, job title, and company/);
  ui.edit("HR screening transcript", transcript);
  await ui.button("Save transcript").onclick();
  assert.equal(ui.screeningError(), "SQLite busy");
  assert.deepEqual(outcomes, []);
  await ui.button("Analyze with AI").onclick();
  assert.equal(ui.screeningError(), "Provider unavailable.");
  assert.equal(ui.value("HR screening transcript"), transcript);
  assert.ok(ui.pending());
  assert.ok(!ui.button("Save transcript").disabled);

  failed = false;
  await ui.button("Analyze with AI").onclick();
  assert.equal(ui.screeningStatus(), "Transcript and analysis saved.");
  assert.deepEqual(outcomes, [false, true].map(succeeded => ({kind: "analysis", succeeded,
    vacancyTitle: job.vacancyTitle, company: job.company})));
  assert.equal(ui.screeningError(), "");
  assert.ok(!ui.pending());
  assert.ok(!ui.screeningResult().hidden);
  assert.ok(ui.find(node => node.textContent === analysis.summary));
  assert.ok(ui.find(node => node.textContent === analysis.improvements[0]));
  ui.button("Go to preparation").onclick();
  assert.equal(document.activeElement.textContent, "Interview preparation");

  const reopened = await screen(t, respond);
  assert.equal(reopened.value("HR screening transcript"), transcript);
  assert.ok(!reopened.screeningResult().hidden);
  assert.ok(reopened.find(node => node.textContent === analysis.nextSteps[0]));
});

test("hides saved analysis while the text differs and keeps the preparation draft intact", async t => {
  const oldScreening = {revision: "screening-3", transcript, analysis};
  const edited = transcript + "\nHR: Next week works.";
  const ui = await screen(t, (command, args) => {
    if (command === "interview_get") return {...plan, screening: oldScreening};
    assert.equal(command, "interview_screening_save");
    assert.deepEqual(args, {id: 3, revision: "screening-3", transcript: edited});
    return {revision: "screening-4", transcript: edited, analysis: null};
  });
  ui.edit("Interview answer", "I deployed and monitored the reporting API.");
  ui.edit("HR screening transcript", edited);
  assert.ok(ui.screeningResult().hidden);
  ui.edit("HR screening transcript", transcript);
  assert.ok(!ui.screeningResult().hidden);
  ui.edit("HR screening transcript", edited);
  await ui.button("Save transcript").onclick();
  assert.ok(ui.screeningResult().hidden);
  assert.equal(ui.value("Interview answer"), "I deployed and monitored the reporting API.");
  assert.ok(ui.pending());
});

test("ignores a screening response after leaving the interview page", async t => {
  let complete;
  const ui = await screen(t, command => command === "interview_get"
    ? job : new Promise(resolve => { complete = resolve; }));
  ui.edit("HR screening transcript", transcript);
  const waiting = ui.button("Analyze with AI").onclick();
  assert.ok(ui.writingScreening());
  assert.ok(ui.button("Save transcript").disabled);
  assert.ok(ui.find(node => node.tag === "textarea").readOnly);
  ui.leave();
  complete({revision: "screening-5", transcript, analysis});
  await waiting;
  assert.ok(!ui.writingScreening());
  assert.ok(ui.screeningResult().hidden);
  assert.equal(ui.refreshes(), 0);
});

const firstRecording = {id: 18, createdAt: 1760274000, bytes: 645_120, interrupted: false};
const otherRecording = {id: 24, createdAt: 1760360400, bytes: 550_400, interrupted: true};

test("records without Whisper, saves to the application and transcribes after reopening", async t => {
  let records = [], phase = "idle", transcriberReady = false, finishTranscription;
  const loadInterview = command => {
    assert.equal(command, "interview_get");
    return {...job, hasApplication: records.length > 0};
  };
  const respond = (command, args) => {
    switch (command) {
      case "interview_recording_get":
        assert.deepEqual(args, {id: 3});
        return {supported: true, transcriberReady, phase, recordings: records.slice()};
      case "interview_recording_start":
        assert.deepEqual(args, {id: 3});
        phase = "recording";
        return;
      case "interview_recording_stop":
        assert.deepEqual(args, {id: 3});
        records.push(firstRecording);
        phase = "idle";
        return firstRecording;
      case "interview_recording_transcribe":
        assert.deepEqual(args, {id: 3, recordingId: firstRecording.id});
        return new Promise(resolve => {
          finishTranscription = () => resolve(transcript);
        });
      default:
        assert.fail(`Unexpected command ${command}`);
    }
  };
  const ui = await screen(t, loadInterview, ai, respond);
  const recordingStatus = view => view.find(node => node.id === "interview-recording-status").textContent;
  assert.deepEqual(ui.calls.map(([name]) => name), ["interview_get", "interview_recording_get"]);
  assert.ok(!ui.button("Start recording").disabled);
  ui.button("Set up transcription").onclick();
  assert.deepEqual(ui.opened, ["settings"]);

  await ui.button("Start recording").onclick();
  assert.equal(recordingStatus(ui), "Recording in progress");
  assert.ok(ui.recordingPending());
  await ui.button("Stop and save recording").onclick();
  assert.equal(recordingStatus(ui), "Recording saved to the application.");
  assert.equal(ui.value("HR screening transcript"), "");
  assert.ok(ui.button("Transcribe").disabled);
  assert.ok(!ui.button("Save WAV…").disabled);
  assert.ok(!ui.recordingPending());
  assert.ok(!ui.pending());
  assert.ok(!ui.button("Open application").hidden);
  assert.equal(ui.refreshes(), 1);
  assert.ok(ui.calls.every(([name]) => name !== "interview_recording_transcribe"));

  transcriberReady = true;
  const outcomes = [];
  const reopened = await screen(t, loadInterview, ai, respond, {onScreeningTaskComplete: outcome => outcomes.push(outcome)});
  assert.ok(reopened.find(node => node.tag === "time" && node.dateTime === new Date(firstRecording.createdAt * 1000).toISOString()));
  assert.ok(!reopened.recordingPending());
  assert.ok(!reopened.button("Transcribe").disabled);
  const notes = "My notes from the call.";
  reopened.edit("HR screening transcript", notes);
  const waiting = reopened.button("Transcribe").onclick();
  assert.deepEqual(outcomes, []);
  assert.equal(recordingStatus(reopened), "Transcribing the recording…");
  assert.ok(reopened.recordingPending());
  assert.ok(reopened.button("Analyze with AI").disabled);
  finishTranscription();
  await waiting;
  assert.deepEqual(outcomes, [{kind: "transcription", succeeded: true, vacancyTitle: job.vacancyTitle, company: job.company}]);
  assert.equal(reopened.value("HR screening transcript"), `${notes}

${transcript}`);
  assert.equal(recordingStatus(reopened), "The transcription was added to the text field.");
  assert.ok(!reopened.recordingPending());
  assert.ok(reopened.pending());
  assert.ok(!reopened.button("Analyze with AI").disabled);
  assert.ok(!reopened.button("Transcribe").disabled);
  assert.equal(reopened.calls.filter(([name]) => name === "interview_recording_transcribe").length, 1);
  assert.ok(reopened.calls.every(([name]) => !name.startsWith("interview_screening_")));
  assert.equal(records.length, 1);
});

test("keeps a stopped take after a storage failure and saves the interrupted capture on retry", async t => {
  let phase = "idle", failure = true, records = [];
  const ui = await screen(t, () => job, {}, (command, args) => {
    switch (command) {
      case "interview_recording_get":
        return {supported: true, transcriberReady: true, phase, interrupted: phase === "ready", recordings: records};
      case "interview_recording_start":
        phase = "recording";
        return;
      case "interview_recording_stop":
        assert.deepEqual(args, {id: 3});
        if (failure) {
          phase = "ready";
          throw Error("Ошибка сохранения. / Could not save the recording.");
        }
        phase = "idle";
        records = [otherRecording];
        return otherRecording;
      default:
        assert.fail(`Unexpected command ${command}`);
    }
  });

  await ui.button("Start recording").onclick();
  await ui.button("Stop and save recording").onclick();
  assert.equal(ui.find(node => node.id === "interview-recording-error").textContent, "Could not save the recording.");
  assert.match(ui.find(node => node.id === "interview-recording-status").textContent, /Recording was interrupted/);
  assert.ok(ui.recordingPending());
  assert.equal(ui.value("HR screening transcript"), "");

  failure = false;
  await ui.button("Save recording").onclick();
  assert.ok(!ui.recordingPending());
  assert.ok(!ui.button("Transcribe").disabled);
  assert.ok(ui.find(node => node.textContent === "Recording interrupted"));
});

test("exports a saved recording and removes it only after confirmation", async t => {
  let records = [otherRecording, firstRecording];
  const ui = await screen(t, () => ({...job, hasApplication: true}), {}, (command, args) => {
    switch (command) {
      case "interview_recording_get":
        return {supported: true, transcriberReady: true, phase: "idle", recordings: records.slice()};
      case "interview_recording_export":
        assert.deepEqual(args, {id: 3, recordingId: otherRecording.id});
        return true;
      case "interview_recording_delete":
        assert.deepEqual(args, {id: 3, recordingId: otherRecording.id});
        records = records.filter(recording => recording.id !== args.recordingId);
        return;
      default:
        assert.fail(`Unexpected command ${command}`);
    }
  });

  await ui.button("Save WAV…").onclick();
  assert.equal(ui.find(node => node.id === "interview-recording-status").textContent, "WAV file saved.");
  ui.button("Delete").onclick();
  ui.button("Keep recording").onclick();
  assert.equal(records.length, 2);
  ui.button("Delete").onclick();
  await ui.button("Delete audio recording").onclick();
  assert.deepEqual(records, [firstRecording]);
  assert.equal(ui.find(node => node.textContent === "Recording interrupted"), undefined);
  assert.ok(!ui.button("Transcribe").disabled);
  assert.ok(!ui.recordingPending());
});

test("keeps existing recordings on a transcription error", async t => {
  let attempts = 0;
  const ui = await screen(t, () => ({...job, hasApplication: true}), {}, (command, args) => {
    switch (command) {
      case "interview_recording_get":
        return {supported: true, transcriberReady: true, phase: "idle", recordings: [firstRecording]};
      case "interview_recording_transcribe":
        assert.deepEqual(args, {id: 3, recordingId: firstRecording.id});
        if (++attempts === 1) throw Error("Модель не прочитана. / Model could not be read.");
        return transcript;
      default:
        assert.fail(`Unexpected command ${command}`);
    }
  });
  await ui.button("Transcribe").onclick();
  assert.equal(ui.find(node => node.id === "interview-recording-error").textContent, "Model could not be read.");
  assert.ok(!ui.recordingPending());
  assert.ok(!ui.button("Transcribe").disabled);
  assert.equal(ui.value("HR screening transcript"), "");
  await ui.button("Transcribe").onclick();
  assert.equal(ui.value("HR screening transcript"), transcript);
  assert.ok(!ui.button("Save WAV…").disabled);
});

test("offers to discard the active take with confirmation", async t => {
  let phase = "idle";
  const ui = await screen(t, () => job, {}, (command, args) => {
    switch (command) {
      case "interview_recording_get":
        return {supported: true, transcriberReady: false, phase, recordings: []};
      case "interview_recording_start":
        phase = "recording";
        return;
      case "interview_recording_discard":
        assert.deepEqual(args, {id: 3});
        phase = "idle";
        return;
      default:
        assert.fail(`Unexpected command ${command}`);
    }
  });
  await ui.button("Start recording").onclick();
  ui.button("Discard current recording").onclick();
  ui.button("Keep recording").onclick();
  assert.ok(ui.recordingPending());
  ui.button("Discard current recording").onclick();
  await ui.button("Delete audio recording").onclick();
  assert.ok(!ui.recordingPending());
  assert.ok(!ui.button("Start recording").hidden);
});

test("shows recording setup errors without blocking manual screening notes", async t => {
  const ui = await screen(t, () => job, {}, () => { throw Error("Recording unavailable"); });
  assert.equal(ui.find(node => node.id === "interview-recording-error").textContent, "Recording unavailable");
  assert.ok(!ui.button("Retry recording setup check").hidden);
  assert.ok(!ui.recordingPending());
  ui.edit("HR screening transcript", transcript);
  assert.ok(!ui.button("Save transcript").disabled);
});
