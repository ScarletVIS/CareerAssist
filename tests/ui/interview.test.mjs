import assert from "node:assert/strict";
import test from "node:test";
import {joinVoice} from "../../desktop/components/rehearsal-voice.mjs";
import {createInterviewGeneration, renderInterview} from "../../desktop/components/interview.mjs";

class Element {
  children = [];
  attributes = {};
  value = "";
  textContent = "";
  constructor(tag) { this.tag = tag; }
  append(...children) {
    for (const child of children) {
      const parent = child.parentElement;
      if (parent) parent.children = parent.children.filter(node => node !== child);
      child.parentElement = this;
    }
    this.children.push(...children);
  }
  replaceChildren(...children) { this.children = []; this.append(...children); }
  setAttribute(key, value) { this.attributes[key] = value; }
  getAttribute(key) { return this.attributes[key]; }
  querySelectorAll(tag) { return tree(this).slice(1).filter(node => node.tag === tag); }
  querySelector(tag) { return this.querySelectorAll(tag)[0]; }
  focus() { document.activeElement = this; }
  setSelectionRange(start, end) { this.selection = this.value.slice(start, end); }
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
  let writingInterview = false;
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
    setInterviewWritePending: value => { writingInterview = value; },
    setRecordingPending: value => { recordingPending = value; },
    invoke});
  const find = predicate => [...tree(content), ...tree(toolbar)].find(predicate);
  const button = title => find(node => node.tag === "button" && (node.textContent === title || node.children[0]?.textContent === title));
  const label = title => find(node => node.tag === "label" && node.textContent === title)?.children[0];
  const value = title => label(title)?.value;
  function edit(title, text) {
    const input = label(title);
    assert.ok(input, `Expected a field named "${title}"`);
    input.value = text;
    input.oninput();
  }
  return {find, button, value, edit, calls, opened, pending: () => pending, writingInterview: () => writingInterview,
    recordingPending: () => recordingPending,
    refreshes: () => refreshes, leave: () => { active = false; },
    status: () => find(node => node.attributes.role === "status" && !node.id).textContent,
    error: () => find(node => node.attributes.role === "alert" && !node.id).textContent,
    screeningStatus: () => find(node => node.id === "interview-screening-status").textContent,
    screeningError: () => find(node => node.id === "interview-screening-error").textContent,
    screeningResult: () => find(node => node.attributes["aria-labelledby"] === "interview-screening-analysis")};
}

test("opens the linked report example and switches between examples and preparation", async t => {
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
  assert.equal(examples.hidden, false);
  ui.button("Experience").onclick();
  assert.equal(examples.hidden, true);
  ui.button("Examples").onclick();
  assert.equal(examples.hidden, false);
});

test("opens locally, prepares questions from the vacancy and saves answers to the same application", async t => {
  let saved;
  const respond = (command, args) => {
    if (command === "interview_get") return saved ?? job;
    if (command === "interview_generate") {
      args.onProgress.onmessage("generating");
      return saved = {...plan, revision: "generated", hasApplication: true};
    }
    assert.equal(command, "interview_save");
    assert.equal(args.revision, "generated");
    saved = {...plan, questions: args.questions, hasApplication: true, revision: "revision-1"};
    return saved;
  };
  const opened = [];
  const ui = await screen(t, respond, ai, undefined, {
    openVacancy: id => opened.push(id), openCompany: name => opened.push(name),
  });
  assert.deepEqual(ui.calls, [["interview_get", {id: 3}]]);
  ui.button("Backend developer").onclick();
  ui.button("Workshop").onclick();
  assert.deepEqual(opened, [3, "Workshop"]);
  assert.ok(ui.button("View in tracker").hidden);
  assert.equal(ui.pending(), false);

  await ui.button("Generate questions with AI").onclick();
  assert.deepEqual(ui.calls.at(-1), ["interview_generate", {
    id: 3, provider: "ollama", model: "test-model", language: "en", kind: "experience", revision: null,
  }]);
  assert.ok(ui.find(node => node.tag === "li" && node.textContent === "Release automation"));
  assert.equal(ui.pending(), false);
  assert.ok(ui.button("Save answers").disabled);
  assert.equal(document.activeElement.textContent, pipeline.question);
  assert.equal(ui.value("Interview answer"), pipeline.answer);
  ui.edit("Interview answer", "I set up two GitLab runners and a deployment pipeline.");

  ui.button(monitoring.question).onclick();
  assert.equal(ui.button("Refine with AI"), undefined);
  ui.edit("Interview answer", "I monitor latency and error rates.");
  ui.button(pipeline.question).onclick();
  assert.equal(ui.value("Interview answer"), "I set up two GitLab runners and a deployment pipeline.");

  await ui.button("Save answers").onclick();
  assert.deepEqual(ui.calls.at(-1), ["interview_save", {id: 3, revision: "generated", questions: [
    {...pipeline, answer: "I set up two GitLab runners and a deployment pipeline."},
    {...monitoring, answer: "I monitor latency and error rates."}, collaboration,
  ]}]);
  assert.equal(ui.pending(), false);
  assert.equal(ui.refreshes(), 1);
  ui.button("View in tracker").onclick();
  assert.deepEqual(ui.opened, [3]);

  const reopened = await screen(t, respond);
  assert.deepEqual(reopened.calls, [["interview_get", {id: 3}]]);
  assert.equal(reopened.value("Interview answer"), "I set up two GitLab runners and a deployment pipeline.");
  assert.ok(reopened.button("Save answers").disabled);
  assert.ok(reopened.find(node => node.className === "card interview-start").hidden);
});

const technical = ["Indexing", "Constraints", "Transactions", "Locks", "Laravel", "Architecture"].map(topic => ({
  topic, kind: "technical", question: `Question about ${topic}?`, referenceAnswer: `Explanation of ${topic}.`,
  answer: "", caseIds: [], clarifications: [],
}));

test("adds technical practice to an old plan and reopens saved questions offline without a manual save", async t => {
  let saved = {...plan, revision: "old", hasApplication: true};
  let failed = true;
  const respond = (command, args) => {
    if (command === "interview_get") return saved;
    assert.equal(command, "interview_generate");
    if (failed) throw Error("Нет подключения. / Offline.");
    return saved = {...saved, revision: "both", questions: [...saved.questions, ...technical]};
  };
  const ui = await screen(t, respond);
  ui.button("Stack and architecture").onclick();
  ui.edit("Topics to focus on (optional)", " Transactions, Laravel ");
  await ui.button("Generate technical questions").onclick();
  assert.equal(ui.error(), "Offline.");
  assert.equal(ui.value("Topics to focus on (optional)"), " Transactions, Laravel ");
  failed = false;
  await ui.button("Generate technical questions").onclick();
  assert.deepEqual(ui.calls.at(-1), ["interview_generate", {
    id: 3, provider: "ollama", model: "test-model", language: "en", kind: "technical", revision: "old",
    topics: "Transactions, Laravel",
  }]);
  assert.equal(ui.pending(), false);
  assert.equal(document.activeElement.textContent, technical[0].question);
  assert.equal(ui.value("Interview answer"), "");
  assert.equal(ui.button("Refine with AI"), undefined);
  assert.equal(ui.button("Previous").disabled, true);
  const reference = ui.find(node => node.textContent === technical[0].referenceAnswer).parentElement;
  assert.ok(reference.hidden);
  ui.button("Suggested answer").onclick();
  assert.equal(reference.hidden, false);
  ui.button("Next").onclick();
  assert.equal(ui.button("Suggested answer").attributes["aria-expanded"], "false");
  ui.leave();

  const offline = await screen(t, respond, {});
  assert.equal(offline.value("Interview answer"), pipeline.answer);
  offline.button("Stack and architecture").onclick();
  offline.button("Next").onclick();
  assert.equal(document.activeElement.textContent, technical[1].question);
  offline.edit("Interview answer", "Use a foreign key.");
  offline.button("Experience").onclick();
  assert.equal(offline.value("Interview answer"), pipeline.answer);
  offline.button("Stack and architecture").onclick();
  assert.equal(offline.value("Interview answer"), "Use a foreign key.");
  offline.button("Architecture").onclick();
  assert.ok(offline.button("Next").disabled);
  assert.deepEqual(offline.calls, [["interview_get", {id: 3}]]);
});

test("supports technical-first preparation and protects unsaved answers when adding experience", async t => {
  const saved = {...job, questions: technical, hasApplication: true, revision: "stack"};
  const ui = await screen(t, (command, args) => {
    if (command === "interview_get") return saved;
    assert.equal(command, "interview_save");
    return {...saved, revision: "edited", questions: args.questions};
  });
  assert.equal(ui.button("Stack and architecture").attributes["aria-pressed"], "true");
  ui.edit("Interview answer", "Read the query plan.");
  ui.button("Experience").onclick();
  assert.ok(ui.button("Generate questions with AI").disabled);
  await ui.button("Save answers").onclick();
  assert.deepEqual(ui.calls.at(-1)[1].questions[0], {...technical[0], answer: "Read the query plan."});
  assert.equal(ui.button("Generate questions with AI").disabled, false);
  ui.button("Stack and architecture").onclick();
  assert.equal(ui.value("Interview answer"), "Read the query plan.");
});

const review = {
  mistakes: [{quote: "always faster", explanation: "Maintaining indexes can slow down writes."}],
  omissions: ["Describe how to check a query plan."],
  followUps: ["Which column should come first?", "What would change for a range query?"],
};
const reviewedAnswer = "With more indexes, writes are always faster.";
const twoSections = {...plan, hasApplication: true, revision: "rev1", questions: [...plan.questions, ...technical]};

test("checks only the selected technical answer, highlights its quote and preserves other drafts", async t => {
  const result = deferred();
  const ui = await screen(t, (command, args) => {
    if (command === "interview_get") return twoSections;
    if (command === "interview_review") return result.promise;
    assert.equal(command, "interview_save");
    return {...twoSections, revision: "rev3", questions: args.questions};
  });
  ui.edit("Interview answer", "An unrelated draft");
  ui.edit(pipeline.followUp, "Unsent detail");
  ui.button("Stack and architecture").onclick();
  for (const text of ["", "   ", "a".repeat(6001)]) {
    ui.edit("Interview answer", text);
    assert.ok(ui.button("Review answer with AI").disabled);
    await ui.button("Review answer with AI").onclick();
  }
  assert.equal(ui.calls.length, 1);
  ui.edit("Interview answer", reviewedAnswer);
  const waiting = ui.button("Review answer with AI").onclick();
  assert.ok(ui.writingInterview());
  assert.ok(!ui.find(node => node.className === "interview-workspace").inert);
  assert.ok(!ui.find(node => node.className === "interview-review").inert);
  assert.ok(ui.find(node => node.id === "interview-review-status").textContent);
  assert.ok(ui.find(node => node.tag === "label" && node.textContent === "Interview answer").inert);
  assert.ok(ui.button("Review answer with AI").disabled);
  assert.ok(ui.button("Experience").disabled);
  const item = {...technical[0], answer: reviewedAnswer};
  assert.deepEqual(ui.calls.at(-1), ["interview_review", {
    id: 3, index: 3, item, revision: "rev1", provider: "ollama", model: "test-model", language: "en",
  }]);
  const reviewed = {...item, review};
  result.resolve({...twoSections, revision: "rev2", questions: [...plan.questions, reviewed, ...technical.slice(1)]});
  await waiting;
  assert.ok(!ui.writingInterview());
  assert.ok(ui.pending());
  assert.equal(document.activeElement.textContent, "Answer review");
  assert.equal(ui.value("Interview answer"), reviewedAnswer);
  for (const text of [review.mistakes[0].explanation, ...review.omissions, ...review.followUps]) {
    assert.ok(ui.find(node => node.textContent === text));
  }
  ui.button(review.mistakes[0].quote).onclick();
  assert.equal(document.activeElement.selection, review.mistakes[0].quote);
  ui.button("Experience").onclick();
  assert.equal(ui.value("Interview answer"), "An unrelated draft");
  assert.equal(ui.value(pipeline.followUp), "Unsent detail");
  await ui.button("Save answers").onclick();
  assert.equal(ui.calls.at(-1)[1].revision, "rev2");
  assert.deepEqual(ui.calls.at(-1)[1].questions[3], reviewed);
});

test("restores a review offline and removes it when a different answer is saved", async t => {
  const reviewed = {...technical[0], answer: reviewedAnswer, review};
  const stored = {...job, revision: "saved", questions: [reviewed], hasApplication: true};
  const ui = await screen(t, (command, args) => command === "interview_get" ? stored
    : {...stored, questions: args.questions, revision: "new"}, {});
  assert.ok(ui.button("Review again").disabled);
  assert.ok(ui.button(review.mistakes[0].quote));
  ui.edit("Interview answer", "Different");
  assert.equal(ui.button(review.mistakes[0].quote), undefined);
  ui.edit("Interview answer", reviewedAnswer);
  assert.ok(ui.button(review.mistakes[0].quote));
  assert.ok(!ui.pending());
  ui.edit("Interview answer", "I would check the query plan.");
  await ui.button("Save answers").onclick();
  assert.equal(ui.calls.at(-1)[1].questions[0].review, undefined);
  assert.equal(ui.find(node => node.textContent === review.followUps[0]), undefined);
  assert.deepEqual(ui.calls.map(([name]) => name), ["interview_get", "interview_save"]);
});

test("reviews experience, retains feedback on retry failure, and clears it on refinement", async t => {
  const feedback = {mistakes: [], omissions: [], followUps: ["How did you deploy it?"]};
  const current = {...pipeline, review: feedback};
  const stored = {...plan, revision: "rev1", hasApplication: true};
  const ui = await screen(t, (command, args) => {
    if (command === "interview_get") return stored;
    if (command === "interview_refine") return {...pipeline, answer: "I configured a runner.", followUp: null};
    assert.equal(command, "interview_review");
    assert.deepEqual(args.item, pipeline);
    if (args.revision === "rev2") throw Error("Offline");
    return {...stored, revision: "rev2", questions: [current, monitoring, collaboration]};
  });
  await ui.button("Review answer with AI").onclick();
  assert.ok(!ui.pending());
  assert.ok(ui.find(node => node.textContent === "AI found no clear mistakes."));
  assert.ok(ui.find(node => node.textContent === "No major gaps found."));
  await ui.button("Review again").onclick();
  assert.equal(ui.find(node => node.id === "interview-review-error").textContent, "Offline");
  assert.equal(document.activeElement.id, "interview-review-error");
  assert.ok(!ui.writingInterview());
  assert.equal(ui.value("Interview answer"), pipeline.answer);
  assert.ok(ui.find(node => node.textContent === feedback.followUps[0]));
  ui.edit(pipeline.followUp, "A detail");
  await ui.button("Refine with AI").onclick();
  assert.equal(ui.find(node => node.textContent === feedback.followUps[0]), undefined);
  assert.ok(ui.pending());
});

test("keeps a typed answer when review fails and ignores a reply after leaving", async t => {
  const result = deferred();
  let offline = true;
  const ui = await screen(t, command => {
    if (command === "interview_get") return twoSections;
    if (offline) throw Error("Offline");
    return result.promise;
  });
  ui.edit("Interview answer", "My answer");
  await ui.button("Review answer with AI").onclick();
  assert.equal(ui.value("Interview answer"), "My answer");
  assert.ok(ui.pending());
  offline = false;
  const waiting = ui.button("Review answer with AI").onclick();
  ui.leave();
  result.resolve({...twoSections, questions: [{...pipeline, review}]});
  await waiting;
  assert.ok(!ui.writingInterview());
  assert.equal(ui.value("Interview answer"), "My answer");
  assert.equal(ui.button(review.mistakes[0].quote), undefined);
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
  await ui.button("Save answers").onclick();
  assert.equal(ui.error(), "SQLite busy");
  assert.equal(ui.pending(), true);
  assert.equal(ui.value("Interview answer"), updated.answer);

  stale = false;
  await ui.button("Save answers").onclick();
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
  ui.edit(pipeline.followUp, "More context that I want to keep.");
  assert.ok(ui.pending());
  assert.match(ui.find(node => node.attributes["aria-live"] === "polite").textContent, /not been applied or saved/);
  ui.edit("Interview answer", "I built and maintained the CI pipeline.");
  await ui.button("Save answers").onclick();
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
  let stored = job;
  const open = () => screen(t, () => stored, ai, undefined, {interviewGeneration});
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

  stored = {...plan, revision: "stored", hasApplication: true};
  result.resolve(stored);
  await waiting;
  assert.equal(reopened.button(pipeline.question), undefined);
  assert.equal(reopened.pending(), false);
  assert.deepEqual(completions, [{id: 3, kind: "experience", failed: false, vacancyTitle: job.vacancyTitle, company: job.company}]);

  const ready = await open();
  assert.equal(ready.value("Interview answer"), pipeline.answer);
  assert.equal(ready.pending(), false);
  assert.equal(interviewGeneration.get(3), undefined);
  assert.deepEqual(ready.calls, [["interview_get", {id: 3}]]);
});

test("rejoins a technical request in progress even when experience questions already exist", async t => {
  const result = deferred();
  const initial = {...plan, revision: "experience", hasApplication: true};
  const interviewGeneration = createInterviewGeneration({makeChannel: () => ({}), invoke: () => result.promise});
  const open = () => screen(t, () => initial, ai, undefined, {interviewGeneration});
  const first = await open();
  first.button("Stack and architecture").onclick();
  first.edit("Topics to focus on (optional)", "Laravel");
  const waiting = first.button("Generate technical questions").onclick();
  first.leave();
  const second = await open();
  assert.equal(second.value("Topics to focus on (optional)"), "Laravel");
  assert.ok(second.button("Generate technical questions").disabled);
  result.resolve({...initial, revision: "both", questions: [...initial.questions, ...technical]});
  await waiting;
  assert.equal(second.button("Stack and architecture").attributes["aria-pressed"], "true");
  assert.ok(second.button("Laravel"));
  assert.equal(second.pending(), false);
  second.button("Experience").onclick();
  assert.equal(second.value("Interview answer"), pipeline.answer);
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
  assert.deepEqual(completions, [{id: 3, kind: "experience", failed: true, vacancyTitle: job.vacancyTitle, company: job.company}]);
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
  assert.ok(!ui.button("View in tracker").hidden);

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
  const ui = await screen(t, respond, ai, undefined, {initialSection: "screening", onScreeningTaskComplete: outcome => outcomes.push(outcome)});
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
  ui.button("Experience").onclick();
  assert.equal(ui.button("Experience").attributes["aria-pressed"], "true");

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
  ui.button("HR screening").onclick();
  ui.edit("HR screening transcript", edited);
  assert.ok(ui.screeningResult().hidden);
  ui.edit("HR screening transcript", transcript);
  assert.ok(!ui.screeningResult().hidden);
  ui.edit("HR screening transcript", edited);
  await ui.button("Save transcript").onclick();
  assert.ok(ui.screeningResult().hidden);
  ui.button("Experience").onclick();
  assert.equal(ui.value("Interview answer"), "I deployed and monitored the reporting API.");
  assert.ok(ui.pending());
});

test("ignores a screening response after leaving the interview page", async t => {
  let complete;
  const ui = await screen(t, command => command === "interview_get"
    ? job : new Promise(resolve => { complete = resolve; }));
  ui.edit("HR screening transcript", transcript);
  const waiting = ui.button("Analyze with AI").onclick();
  assert.ok(ui.writingInterview());
  assert.ok(ui.button("Save transcript").disabled);
  assert.ok(ui.find(node => node.tag === "textarea").readOnly);
  ui.leave();
  complete({revision: "screening-5", transcript, analysis});
  await waiting;
  assert.ok(!ui.writingInterview());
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
  assert.ok(!ui.button("View in tracker").hidden);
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

test("offers recording settings after a failed start even when Whisper is ready", async t => {
  let attempts = 0, opened = 0;
  const ui = await screen(t, () => job, ai, command => {
    if (command === "interview_recording_get") return {supported: true, transcriberReady: true, phase: "idle"};
    assert.equal(command, "interview_recording_start");
    if (++attempts === 1) throw Error("Нужен pactl. / Recording requires pactl.");
  }, {openRecordingSettings: () => { opened++; }});
  const setup = ui.button("Set up recording");
  assert.ok(setup.hidden);
  ui.edit("HR screening transcript", transcript);
  await ui.button("Start recording").onclick();
  assert.ok(ui.button("Set up transcription").hidden);
  assert.ok(!setup.hidden && !setup.disabled);
  assert.equal(ui.find(node => node.id === setup.attributes["aria-describedby"]).textContent, "Recording requires pactl.");
  assert.ok(!ui.recordingPending());
  setup.onclick();
  assert.equal(opened, 1);
  assert.ok(ui.pending());
  assert.equal(ui.value("HR screening transcript"), transcript);
  const retry = ui.button("Start recording").onclick();
  assert.ok(setup.hidden);
  await retry;
  assert.ok(setup.hidden);
  assert.ok(ui.recordingPending());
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

const indexQuestion = {...technical[0], answer: reviewedAnswer, review};
const firstTurn = {
  parent: null, question: review.followUps[1], answer: "I would always put the range first.",
  review: {
    mistakes: [{quote: "always", explanation: "Consider equality filters as well."}],
    omissions: [], followUps: ["How would you check the query plan?"],
  },
};
const secondTurn = {
  parent: 0, question: firstTurn.review.followUps[0], answer: "I'd use EXPLAIN.",
  review: {mistakes: [], omissions: [], followUps: ["Which plan nodes would you inspect?"]},
};

test("reviews a branch two levels deep and reopens it offline without submitting other drafts", async t => {
  const turns = [];
  let saved = {...twoSections, questions: [...plan.questions, indexQuestion]};
  const ui = await screen(t, (command, args) => {
    if (command === "interview_get") return saved;
    const next = turns.length ? secondTurn : firstTurn;
    assert.equal(command, "interview_review_follow_up");
    assert.deepEqual(args, {
      id: 3, revision: saved.revision, index: 3, parent: next.parent,
      followUpIndex: turns.length ? 0 : 1, answer: next.answer,
      provider: "ollama", model: "test-model", language: "en",
    });
    turns.push(next);
    return saved = {...saved, revision: "rev" + (1 + turns.length),
      questions: [...plan.questions, {...indexQuestion, turns: [...turns]}]};
  });
  ui.edit("Interview answer", "Keep my experience draft");
  ui.button("Stack and architecture").onclick();
  ui.button(firstTurn.question).onclick();
  for (const invalid of ["", "   ", "е".repeat(2001)]) {
    ui.edit("Follow-up answer", invalid);
    assert.ok(ui.button("Review answer with AI").disabled);
    await ui.button("Review answer with AI").onclick();
  }
  assert.equal(ui.calls.length, 1);
  ui.edit("Follow-up answer", firstTurn.answer);
  await ui.button("Review answer with AI").onclick();
  ui.button("always").onclick();
  assert.equal(document.activeElement.selection, "always");
  assert.ok(document.activeElement.readOnly);
  ui.button(secondTurn.question).onclick();
  ui.button("Previous questions and answers").onclick();
  const history = ui.find(node => node.id === "interview-thread");
  assert.equal(history.hidden, false);
  assert.deepEqual(history.children.map(node => node.textContent),
    [indexQuestion.question, reviewedAnswer, firstTurn.question, firstTurn.answer]);
  ui.edit("Follow-up answer", secondTurn.answer);
  await ui.button("Review answer with AI").onclick();
  assert.ok(ui.button(secondTurn.review.followUps[0]));
  ui.button("Back one step").onclick();
  assert.equal(ui.value("Follow-up answer"), firstTurn.answer);
  ui.button("Main question").onclick();
  assert.equal(ui.button(firstTurn.question).children[1].textContent, "Review");
  ui.button(review.followUps[0]).onclick();
  assert.equal(ui.value("Follow-up answer"), "");
  ui.button("Experience").onclick();
  assert.equal(ui.value("Interview answer"), "Keep my experience draft");
  assert.equal(ui.calls.length, 3);

  const reopened = await screen(t, () => saved, {});
  reopened.button("Stack and architecture").onclick();
  reopened.button(firstTurn.question).onclick();
  reopened.button(secondTurn.question).onclick();
  assert.equal(reopened.value("Follow-up answer"), secondTurn.answer);
  reopened.button(secondTurn.review.followUps[0]).onclick();
  reopened.edit("Follow-up answer", "No connection");
  assert.ok(reopened.button("Review answer with AI").disabled);
  assert.equal(reopened.calls.length, 1);
});

test("protects an unsent follow-up on failure, navigation and root review until cleared", async t => {
  const stored = {...plan, questions: [{...pipeline, review, turns: [firstTurn]}], revision: "saved"};
  const ui = await screen(t, command => {
    if (command === "interview_get") return stored;
    throw Error("Offline");
  });
  ui.button(firstTurn.question).onclick();
  ui.button(secondTurn.question).onclick();
  ui.edit("Follow-up answer", "Keep this");
  await ui.button("Review answer with AI").onclick();
  assert.equal(ui.find(node => node.id === "interview-review-error").textContent, "Offline");
  assert.equal(ui.value("Follow-up answer"), "Keep this");
  assert.ok(ui.pending());
  ui.button("Main question").onclick();
  assert.ok(ui.find(node => node.tag === "label" && node.textContent === "Interview answer").children[0].readOnly);
  assert.ok(ui.button("Review again").disabled);
  ui.edit(pipeline.followUp, "My detail");
  assert.ok(ui.button("Refine with AI").disabled);
  ui.edit(pipeline.followUp, "");
  ui.button("Stack and architecture").onclick();
  ui.button("Resume draft").onclick();
  assert.equal(ui.value("Follow-up answer"), "Keep this");
  ui.button("Clear draft").onclick();
  assert.equal(ui.pending(), false);
  ui.button("Main question").onclick();
  assert.equal(ui.button("Review again").disabled, false);
  assert.equal(ui.calls.length, 2);
});

test("restores answered prompts and their status after undo or a manual revert across questions", async t => {
  const stored = {...job, questions: [{...indexQuestion, turns: [firstTurn]}, technical[1]]};
  const ui = await screen(t, () => stored);
  ui.edit("Interview answer", "Changed");
  assert.equal(ui.button("Undo answer edit").parentElement.hidden, false);
  ui.button("Undo answer edit").onclick();
  assert.equal(ui.pending(), false);
  ui.edit("Interview answer", "Changed again");
  ui.button("Next").onclick();
  ui.button("Previous").onclick();
  ui.edit("Interview answer", reviewedAnswer);
  assert.equal(ui.button(firstTurn.question).children[1].textContent, "Review");
  ui.button(firstTurn.question).onclick();
  assert.equal(ui.value("Follow-up answer"), firstTurn.answer);
  assert.equal(ui.pending(), false);
});

test("keeps independent follow-up drafts and reserves space for them at the turn limit", async t => {
  const turns = Array.from({length: 30}, (_, index) => ({
    ...firstTurn, parent: index === 0 ? null : index - 1, question: "Saved " + index,
    review: {...firstTurn.review, followUps: ["Saved " + (index + 1)]},
  }));
  const prompts = [turns[0].question, ...review.followUps, "Would a covering index help?"];
  const stored = {...job, questions: [{...indexQuestion, review: {...review, followUps: prompts}, turns}]};
  const ui = await screen(t, () => stored);
  for (const prompt of review.followUps) {
    ui.button(prompt).onclick();
    ui.edit("Follow-up answer", "Draft for " + prompt);
    ui.button("Main question").onclick();
  }
  assert.ok(ui.button(prompts[3]).disabled);
  assert.equal(ui.button(prompts[0]).disabled, false);
  assert.equal(ui.button(prompts[1]).disabled, false);
  ui.button("Open draft").onclick();
  assert.equal(ui.value("Follow-up answer"), "Draft for " + prompts[1]);
  ui.button("Resume draft").onclick();
  assert.equal(ui.value("Follow-up answer"), "Draft for " + prompts[2]);
  ui.button("Clear draft").onclick();
  ui.button("Main question").onclick();
  assert.equal(ui.button(prompts[3]).disabled, false);
  assert.equal(ui.button(prompts[1]).children[1].textContent, "Draft");
  ui.button(prompts[1]).onclick();
  ui.button("Clear draft").onclick();
  assert.equal(ui.pending(), false);
  assert.equal(ui.calls.length, 1);
});

const rehearsalCard = {
  topic: "Deployments", question: "How did you release?", brief: "I set up CI.",
  full: "I automated releases with a GitLab runner.", followUp: "How did you test it?", verify: "Check the timing.",
};
const rehearsal = {
  id: 12, title: "Mock round", mode: "hr", updatedAt: 111, revision: "v1",
  turns: [{text: "", reply: {question: rehearsalCard.question, feedback: ""}, saved: false}],
};
const rehearsalAnswer = {text: "I configured CI.", reply: {
  feedback: "Be specific.", question: rehearsalCard.followUp, card: rehearsalCard,
}, saved: false};
const messageField = ui => ui.find(node => node.tag === "textarea" && node.placeholder === "Answer or ask a question…");

test("Rehearsal is lazy, scopes history and drafts, and restores an answer map offline", async t => {
  let saved = {...rehearsal, turns: [...rehearsal.turns, rehearsalAnswer]};
  const respond = (command, args) => {
    assert.equal(args.id, 3);
    switch (command) {
      case "interview_get": return job;
      case "rehearsal_list": return [{...saved, count: saved.turns.length}];
      case "rehearsal_get": assert.equal(args.sessionId, saved.id); return saved;
      case "rehearsal_bookmark":
        assert.deepEqual(args, {id: 3, sessionId: 12, revision: "v1", index: 1, saved: true});
        return saved = {...saved, revision: "v2", turns: [saved.turns[0], {...rehearsalAnswer, saved: true}]};
      default: assert.fail(command);
    }
  };
  const ui = await screen(t, respond);
  assert.deepEqual(ui.calls.map(([command]) => command), ["interview_get"]);
  await ui.button("Rehearsal").onclick();
  const field = messageField(ui);
  field.value = "Keep this draft";
  field.oninput();
  await ui.button("Save to map").onclick();
  assert.equal(field.value, "Keep this draft");
  ui.button("New rehearsal").onclick();
  assert.equal(field.value, "");
  assert.ok(ui.pending());
  await ui.button("Mock round").onclick();
  assert.equal(field.value, "Keep this draft");
  assert.ok(ui.button("Make it shorter").disabled);
  ui.button("Experience").onclick();
  assert.ok(ui.pending());
  await ui.button("Rehearsal").onclick();
  assert.equal(field.value, "Keep this draft");
  const reopened = await screen(t, respond, {});
  await reopened.button("Rehearsal").onclick();
  reopened.button("Answer map").onclick();
  reopened.button("Detailed").onclick();
  assert.ok(reopened.find(node => node.textContent === rehearsalCard.full));
  const search = reopened.find(node => node.type === "search");
  search.value = "unrelated";
  search.oninput();
  assert.ok(!reopened.find(node => node.textContent === rehearsalCard.full));
  search.value = "runner";
  search.oninput();
  assert.ok(reopened.find(node => node.textContent === rehearsalCard.question));
  assert.ok(reopened.button("Make it shorter").disabled);
  assert.ok(reopened.button("Send").disabled);
});

test("Rehearsal keeps voice and corrected text through recognition and provider errors", async t => {
  let fails = true;
  const commands = [];
  const ui = await screen(t, (command, args) => {
    if (command === "interview_get") return job;
    if (command === "rehearsal_list") return [];
    if (command === "rehearsal_send") {
      const {message} = args;
      if (!message.sessionId) {
        assert.equal(message.text, "");
        assert.equal(message.mode, "hr");
        assert.equal(message.includeProfile, false);
        return rehearsal;
      }
      assert.equal(message.audio, "voice");
      assert.equal(message.text, "Corrected answer");
      assert.equal(message.revision, "v1");
      if (fails) throw Error("Provider unavailable");
      return {...rehearsal, revision: "v2", turns: [...rehearsal.turns, {...rehearsalAnswer, audioSeconds: 5}]};
    }
    commands.push(command);
    if (command === "rehearsal_voice_finish") return {audio: "voice", seconds: 5, text: "", error: "Retry"};
    if (command === "rehearsal_voice_transcribe") {
      assert.deepEqual(args, {audio: "voice"});
      return "Raw answer";
    }
  }, ai, () => ({supported: true, phase: "idle", transcriberReady: true}));
  await ui.button("Rehearsal").onclick();
  await ui.button("Start rehearsal").onclick();
  await ui.button("Record").onclick();
  assert.ok(ui.recordingPending());
  assert.ok(ui.button("Experience").disabled);
  await ui.button("Pause").onclick();
  await ui.button("Resume").onclick();
  await ui.button("Done").onclick();
  assert.ok(!ui.recordingPending());
  assert.ok(ui.pending());
  assert.ok(ui.button("Send").disabled);
  assert.ok(ui.button("Continue recording").disabled);
  await ui.button("Retry transcription").onclick();
  const field = messageField(ui);
  assert.equal(field.value, "Raw answer");
  field.value = "Corrected answer";
  field.oninput();
  await ui.button("Send").onclick();
  assert.equal(field.value, "Corrected answer");
  assert.ok(ui.pending());
  assert.ok(!ui.writingInterview());
  fails = false;
  await ui.button("Send").onclick();
  assert.ok(!ui.pending());
  assert.equal(field.value, "");
  assert.ok(ui.button("Save to map"));
  assert.deepEqual(commands, ["start", "pause", "resume", "finish", "transcribe"].map(x => "rehearsal_voice_" + x));
});

test("Continuing a recording combines PCM in sequence and updates both WAV lengths", () => {
  const part = value => {
    const bytes = Buffer.alloc(32044, value);
    bytes.write("RIFF");
    bytes.writeUInt32LE(32036, 4);
    bytes.writeUInt32LE(32000, 40);
    return {audio: bytes.toString("base64"), seconds: 1};
  };
  const draft = joinVoice(part(1), part(2));
  const joined = Buffer.from(draft.audio, "base64");
  assert.equal(draft.seconds, 2);
  assert.equal(draft.clipped, false);
  assert.equal(joined.readUInt32LE(4), 64036);
  assert.equal(joined.readUInt32LE(40), 64000);
  assert.deepEqual(joined.subarray(44), Buffer.concat([Buffer.alloc(32000, 1), Buffer.alloc(32000, 2)]));
});

test("focus and review share the live textarea, mark stale feedback and keep drafts across the picker", async t => {
  const saved = {...plan, questions: [{...pipeline, review}, monitoring]};
  const ui = await screen(t, () => saved);
  const page = ui.find(node => node.className === "interview-preparation");
  const field = ui.find(node => node.className === "interview-answer").children[0];
  const stats = ui.find(node => node.className === "interview-stats");
  assert.equal(page.attributes["data-editor"], "list");
  ui.button("Focus mode").onclick();
  assert.equal(page.attributes["data-editor"], "focus");
  ui.button("Show review").onclick();
  assert.equal(page.attributes["data-editor"], "review");
  assert.equal(ui.find(node => node.className === "interview-answer").children[0], field);
  const answer = Array(125).fill("word").join(" ");
  ui.edit("Interview answer", answer);
  assert.equal(stats.textContent, "125 words · ≈ 1:00 aloud");
  assert.ok(ui.find(node => node.className === "interview-stale"));
  assert.ok(ui.find(node => node.textContent === review.omissions[0]));
  assert.equal(ui.button(review.followUps[0]), undefined);
  ui.button("Hide review").onclick();
  assert.equal(page.attributes["data-editor"], "focus");
  ui.button("All questions").onclick();
  const picker = ui.find(node => node.className === "interview-picker");
  assert.ok(picker.open);
  picker.querySelectorAll("button").at(-1).onclick();
  assert.equal(ui.value("Interview answer"), "");
  ui.button("Previous").onclick();
  assert.equal(ui.value("Interview answer"), answer);
  page.onkeydown({key: "Escape", preventDefault() {}});
  assert.equal(page.attributes["data-editor"], "list");
  assert.ok(ui.pending());
});

test("dictation locks navigation and appends to the latest answer without submitting it", async t => {
  const finish = deferred();
  const ui = await screen(t, (command, args) => {
    if (command === "interview_get") return twoSections;
    if (command === "rehearsal_voice_start") return;
    if (command === "rehearsal_voice_finish") return finish.promise;
    if (command === "interview_take_save") return {
      recordingId: 5, createdAt: 100, seconds: 2, transcript: args.transcript, path: args.path, index: args.index,
    };
    assert.equal(command, "interview_save");
    return {...twoSections, questions: args.questions};
  }, {}, () => ({supported: true, transcriberReady: true, phase: "idle"}));
  await ui.button("Record answer").onclick();
  assert.ok(ui.recordingPending());
  assert.ok(ui.button("HR screening").disabled);
  assert.ok(ui.button("Stack and architecture").disabled);
  ui.button("Next").onclick();
  assert.equal(ui.value("Interview answer"), pipeline.answer);
  const waiting = ui.button("Stop recording answer").onclick();
  ui.edit("Interview answer", "Typed during transcription.");
  assert.ok(ui.button("Save answers").disabled);
  finish.resolve({audio: "sample", text: "Spoken detail."});
  await waiting;
  assert.equal(ui.recordingPending(), false);
  const expected = "Typed during transcription.\n\nSpoken detail.";
  assert.equal(ui.value("Interview answer"), expected);
  assert.ok(ui.pending());
  assert.deepEqual(ui.calls.at(-1), ["interview_take_save", {id: 3, index: 0, revision: "rev1", path: [],
    transcript: "Spoken detail.", audio: "sample"}]);
  assert.ok(!ui.find(node => node.className === "interview-takes").hidden);
  ui.edit("Interview answer", "Polished text");
  assert.equal(ui.find(node => node.id === "take-transcript").textContent, "Spoken detail.");
  ui.edit("Interview answer", expected);
  await ui.button("Save answers").onclick();
  assert.equal(ui.calls.at(-1)[1].questions[0].answer, expected);
  assert.equal(ui.calls.at(-1)[1].questions[1].answer, "");
  assert.ok(!ui.pending());
});

test("question status resets when a typed edit is reverted or a sibling receives a review", async t => {
  const ui = await screen(t, command => command === "interview_get" ? plan
    : structuredClone({...plan, questions: [{...pipeline, review}, monitoring, collaboration]}));
  const states = () => ui.find(node => node.className === "interview-questions").children.map(row => row.answerStatus.textContent);
  ui.edit("Interview answer", "Another draft");
  assert.deepEqual(states(), ["Draft", "Unanswered", "Unanswered"]);
  ui.edit("Interview answer", pipeline.answer);
  assert.deepEqual(states(), ["Answered", "Unanswered", "Unanswered"]);
  await ui.button("Review answer with AI").onclick();
  assert.deepEqual(states(), ["Reviewed", "Unanswered", "Unanswered"]);
  assert.equal(ui.find(node => node.className === "interview-preparation").attributes["data-editor"], "review");
});

test("dictation targets only the editable follow-up, leaving the reviewed answer intact", async t => {
  const saved = {...plan, questions: [{...indexQuestion, turns: [firstTurn]}]};
  const ui = await screen(t, command => {
    if (command === "interview_get") return saved;
    if (command === "rehearsal_voice_start") return;
    if (command === "interview_take_save") return {
      recordingId: 6, createdAt: 100, seconds: 2, transcript: "Extra explanation.", path: [review.followUps[0]], index: 0,
    };
    assert.equal(command, "rehearsal_voice_finish");
    return {text: "Extra explanation.", audio: "wav"};
  }, ai, () => ({supported: true, transcriberReady: true, phase: "idle"}));
  ui.button("Show review").onclick();
  ui.button(firstTurn.question).onclick();
  assert.ok(ui.button("Record answer").disabled);
  ui.button("Main question").onclick();
  ui.button("Show review").onclick();
  ui.button(review.followUps[0]).onclick();
  ui.edit("Follow-up answer", "Initial draft.");
  await ui.button("Record answer").onclick();
  await ui.button("Stop recording answer").onclick();
  assert.deepEqual(ui.calls.at(-1)[1].path, [review.followUps[0]]);
  assert.equal(ui.value("Follow-up answer"), "Initial draft.\n\nExtra explanation.");
  ui.button("Main question").onclick();
  assert.ok(ui.button("Record answer").disabled);
  assert.equal(ui.value("Interview answer"), reviewedAnswer);
  ui.button("Open draft").onclick();
  assert.equal(ui.value("Follow-up answer"), "Initial draft.\n\nExtra explanation.");
});

test("a take is visible on an otherwise blank question, deleting it leaves the editor intact", async t => {
  const take = {index: 0, path: [], recordingId: 17, seconds: 2, createdAt: 100, transcript: "My recorded answer"};
  const ui = await screen(t, (name, args) => {
    if (name === "interview_get") return {...plan, questions: [monitoring], answerRecordingCounts: [1]};
    if (name === "interview_take_options") return {items: [{value: "17", label: "Recording 1"}], selected: 17, more: false};
    if (name === "interview_take_get") return take;
    assert.equal(name, "interview_take_delete");
    assert.deepEqual(args, {id: 3, recordingId: 17});
  });
  const state = ui.find(n => n.className === "interview-questions").children[0].answerStatus;
  assert.equal(state.textContent, "Recorded");
  assert.equal(ui.value("Interview answer"), "");
  ui.edit("Interview answer", "Retain this");
  ui.find(n => n.className === "take-delete").onclick();
  await ui.button("Delete recording").onclick();
  assert.equal(ui.value("Interview answer"), "Retain this");
  assert.equal(state.textContent, "Draft");
  assert.ok(ui.find(n => n.className === "interview-takes").hidden);
  ui.edit("Interview answer", "");
  assert.equal(state.textContent, "Unanswered");
});
