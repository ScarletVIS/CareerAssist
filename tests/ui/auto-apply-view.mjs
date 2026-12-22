import assert from "node:assert/strict";
import {renderAutoApply} from "../../desktop/components/auto-apply.mjs";

class Element {
  children = [];
  attributes = {};
  hidden = false;
  constructor(tag) { this.tag = tag; }
  append(...children) {
    for (const child of children) child.parent = this;
    this.children.push(...children);
  }
  before(child) { this.parent.children.splice(this.parent.children.indexOf(this), 0, child); }
  replaceChildren(...children) { this.children = []; this.append(...children); }
  setAttribute(key, value) { this.attributes[key] = value; }
  getAttribute(key) { return this.attributes[key]; }
  removeAttribute(key) { delete this.attributes[key]; }
  get selectedOptions() { return this.children.filter(child => child.value === this.value); }
  focus() { document.activeElement = this; }
  showModal() { this.open = true; }
  close() { this.open = false; }
  reportValidity() { return !this.required || Boolean(this.value); }
  *walk(visibleOnly) {
    if (visibleOnly && (this.hidden || (this.tag === "dialog" && !this.open))) return;
    yield this;
    for (const child of this.children) yield* child.walk(visibleOnly);
  }
  find(predicate) { return [...this.walk(true)].find(predicate); }
  button(label) { return this.find(item => item.tag === "button" && item.textContent === label); }
  async submit() {
    const form = this.find(item => item.tag === "form");
    assert.ok(form, "expected a visible form");
    await form.onsubmit({preventDefault() {}});
  }
}

const labels = {external: "hh.ru", telegram: "Telegram"};

export async function setupAutoApply(t, {
  sources, resumes, handle, reviews = {}, requireConfirmation = false, resumeId = 3, enabled = false, contacts = {name: "Demo", email: "contact@example.org"},
  aiPreferences = {provider: "codex"}, letterProvider = "codex", profile = {role: "Engineer", skills: ["Rust", "SQL"]},
} = {}) {
  const previous = globalThis.document;
  globalThis.document = {createElement: tag => new Element(tag), createElementNS: (_, tag) => new Element(tag)};
  t.after(() => { globalThis.document = previous; });
  const content = new Element("main");
  const rules = {
    external: {enabled, searchIds: [4], intervalMinutes: 0, requireConfirmation, resumeId, origins: [], dailyLimit: 5, filters: {minMatch: 0, keySkills: [], exclude: [], includeCases: false}, letterProvider},
    telegram: {enabled: false, channelIds: [17], intervalMinutes: 0, requireConfirmation, resumeId, dailyLimit: 5, filters: {minMatch: 0, keySkills: [], exclude: [], includeCases: false}, letterProvider},
  };
  const actions = [];
  const refresh = await renderAutoApply({
    openSources: () => "sources", openProfile: () => "profile", openSettings: () => "settings",
    lang: "en", content, aiPreferences, toolbar: new Element("div"), isCurrent: () => true,
    async invoke(command, args) {
      if (command === "get_profile") return profile;
      if (command === "scheduled_sources" && sources instanceof Error) throw sources;
      if (command === "scheduled_sources") return sources ?? [
        {provider: "hh", id: 4, mode: "active", name: "Engineering"},
        {provider: "hh", id: 5, mode: "paused", name: "Paused search"},
        {provider: "lever", id: 4, mode: "active", name: "Other site"},
        {provider: "telegram", id: 17, mode: "active", name: "Hiring", query: "https://t.me/example_jobs"},
        {provider: "telegram", id: 18, mode: "paused", name: "Paused channel"},
      ];
      if (command === "resume_options") return resumes ? resumes(args)
        : {items: [{id: 3, title: "Demo CV"}], more: false, selected: null};
      const channel = command.split("_")[0];
      if (command === channel + "_apply_state") return {rule: structuredClone(rules[channel]), history: [], reviews: structuredClone(reviews[channel] ?? []), contacts: channel === "external" ? contacts : undefined};
      actions.push([command, args]);
      if (handle) return handle(command, args);
      if (command === channel + "_apply_save") rules[channel] = structuredClone(args.rule);
      else if (command === channel + "_apply_pause") rules[channel].enabled = false;
      else assert.fail("Unexpected command: " + command);
    },
  });
  const byLabel = label => content.find(item => item.attributes["aria-label"] === label && item.tag === "button");
  const pause = channel => byLabel("Pause submissions · " + labels[channel]);
  const open = channel => {
    const control = byLabel(labels[channel]);
    control.onclick();
    assert.equal(control.attributes["aria-pressed"], "true");
    const flow = content.find(item => item.id === control.attributes["aria-controls"]);
    assert.ok(flow);
    return flow;
  };
  return {refresh, rules, actions, pause, open, content};
}
