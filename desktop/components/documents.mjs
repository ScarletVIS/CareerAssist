import {createAiDraft} from "./ai-draft.mjs";

const copy = {
  ru: {
    documents: "Документы", back: "К вакансиям", backProfile: "К профилю",
    general: "Общее резюме", generalAction: "Составить общее резюме", tailoredAction: "Резюме под вакансию",
    letterAction: "Текст отклика", suggested: "Предложены по навыкам", remaining: "Остальные кейсы",
    profileHelp: "Заполните профиль или добавьте кейс, чтобы составить резюме.", skills: "Навыки",
    resume: "Резюме", letter: "Сопроводительное письмо", kind: "Тип документа",
    cases: "Кейсы для документа", noCases: "Добавьте кейс в разделе «Опыт», чтобы составить документ.",
    compose: "Составить текст", save: "Сохранить версию", cancel: "Отмена", body: "Текст документа",
    history: "Сохранённые версии", empty: "Сохранённых версий пока нет.",
    sources: "Источники", version: "Версия", saved: "Сохранена", sent: "Отправлена",
    mark: "Отметить как отправленную", copyVersion: "Создать копию для правок",
    evidence: "Примеры из опыта", hello: "Здравствуйте!",
    interest: role => `Меня заинтересовала вакансия «${role}».`,
  },
  en: {
    documents: "Documents", back: "Back to vacancies", backProfile: "Back to profile",
    general: "General résumé", generalAction: "Compose general résumé", tailoredAction: "Tailor résumé",
    letterAction: "Write application message", suggested: "Suggested by matching skills", remaining: "Other cases",
    profileHelp: "Complete your profile or add a case to compose a résumé.", skills: "Skills",
    resume: "Résumé", letter: "Cover letter", kind: "Document type",
    cases: "Cases to include", noCases: "Add a case in Experience to compose a document.",
    compose: "Compose text", save: "Save version", cancel: "Cancel", body: "Document text",
    history: "Saved versions", empty: "No saved versions yet.",
    sources: "Source cases", version: "Version", saved: "Saved", sent: "Sent",
    mark: "Mark as sent", copyVersion: "Edit a copy", evidence: "Selected experience",
    hello: "Hello,", interest: role => `I am interested in the ${role} position.`,
  },
};

const normalize = s => s.trim().toLowerCase().replace(/\s+/g, " ");

function matchingSkill(job) {
  const required = new Set((job.skills ?? []).map(normalize));
  const context = normalize([job.title, job.description].filter(Boolean).join(" "));
  const scores = new Map();
  return name => {
    const key = normalize(name);
    if (!key) return 0;
    if (!scores.has(key)) {
      const literal = key.replace(/[.*+?${}()|[\]\\]/g, "\\$&");
      const mentioned = new RegExp(`(?:^|[^\\p{L}\\p{N}_+#])${literal}(?![\\p{L}\\p{N}_+#])`, "u");
      scores.set(key, required.has(key) ? 2 : Number(mentioned.test(context)));
    }
    return scores.get(key);
  };
}

export function suggestedCases(job, stories) {
  if (!job) return stories.map(story => ({story, score: 0}));
  const match = matchingSkill(job);
  return stories.map(story => ({
    story, score: (story.skills ?? []).reduce((score, name) => score + match(name), 0),
  })).sort((a, b) => b.score - a.score);
}

export function composeDocument(kind, job, profile, cases, lang) {
  const t = copy[lang] ?? copy.ru;
  const role = job ? [job.title, job.company].filter(Boolean).join(" · ") : profile.role;
  const name = [profile.name, profile.details?.familyName].filter(Boolean).join(" ");
  const facts = cases.map(item => [item.title, item.action, item.result].filter(Boolean).join("\n"));
  const skillNames = new Map();
  const match = job ? matchingSkill(job) : () => true;
  for (const name of [...(profile.skills ?? []), ...cases.flatMap(story => story.skills ?? [])]) {
    if (match(name) && !skillNames.has(normalize(name))) skillNames.set(normalize(name), name);
  }
  const skills = skillNames.size ? `${t.skills}: ${[...skillNames.values()].join(", ")}` : "";
  if (kind === "letter" && job) {
    return [t.hello, t.interest(role), profile.summary, skills, ...facts, name].filter(Boolean).join("\n\n");
  }
  return [name, role, profile.location, profile.workFormat, profile.summary, skills,
    facts.length && t.evidence, ...facts].filter(Boolean).join("\n\n");
}

function el(tag, value, className) {
  const result = document.createElement(tag);
  if (value != null) result.textContent = value;
  if (className) result.className = className;
  return result;
}

function button(title, action, className) {
  const result = el("button", title, className);
  result.type = "button";
  result.onclick = action;
  return result;
}

function field(label, input) {
  const wrap = el("label", label);
  wrap.append(input);
  return wrap;
}

export async function renderDocuments(vacancyId, ctx) {
  const t = copy[ctx.lang] ?? copy.ru;
  const general = vacancyId === null;
  const vacancy = ctx.library.vacancies.find(item => item.id === vacancyId);
  if ((!general && !vacancy) || !ctx.isCurrent()) return;
  const [versions, profile, sources] = await Promise.all([
    ctx.invoke("list_documents", {vacancyId}), ctx.invoke("get_profile"),
    general ? [] : ctx.invoke("vacancy_sources", {id: vacancyId}),
  ]);
  if (!ctx.isCurrent()) return;
  const job = general ? null : {...vacancy, description: [vacancy.description, ...sources.map(source => source.description)].filter(Boolean).join("\n")};
  const choices = el("div", null, "actions page-actions");
  choices.append(button(general ? t.generalAction : t.tailoredAction, () => start("resume"), "primary"));
  if (!general) choices.append(button(t.letterAction, () => start("letter")));
  const header = el("div");
  header.append(el("h1", general ? t.general : t.documents));
  if (job) header.append(el("p", [job.title, job.company].filter(Boolean).join(" · "), "page-context"));
  const back = button(ctx.backLabel ?? (general ? t.backProfile : t.back), ctx.back, "section-back");
  ctx.toolbar.replaceChildren(back, header);
  const editor = el("section", null, "document-editor");
  const history = el("section", null, "card document-history");
  ctx.content.className = "document-workspace";
  ctx.content.replaceChildren(editor, history);
  const hasProfile = [profile.name, profile.details?.familyName, profile.role, profile.summary, profile.workFormat, profile.location, ...(profile.skills ?? [])]
    .some(value => value?.trim());
  const canCreate = ctx.library.cases.length > 0 || (general && hasProfile);
  if (canCreate) ctx.toolbar.append(choices);

  function closeEditor() {
    editor.replaceChildren();
    history.hidden = false;
    choices.hidden = false;
  }

  function start(kind) {
    choices.hidden = true;
    history.hidden = true;
    const form = el("form", null, "card workspace-form");
    const ranked = suggestedCases(job, ctx.library.cases);
    const chosen = new Set(ranked.filter(row => row.score > 0).map(row => row.story.id));
    const compose = button(t.compose, () => {
      const selected = ranked.filter(row => chosen.has(row.story.id)).map(row => row.story);
      editText(kind, selected, composeDocument(kind, job, profile, selected, ctx.lang));
    }, "primary");
    const needsCase = !general || !hasProfile;
    compose.disabled = needsCase && !chosen.size;

    function caseGroup(items, title) {
      if (!items.length) return;
      const group = el("fieldset");
      const tags = el("div", null, "document-case-options");
      group.append(el("legend", title), tags);
      for (const {story} of items) {
        const pick = el("input");
        pick.type = "checkbox";
        pick.checked = chosen.has(story.id);
        pick.onchange = () => {
          if (pick.checked) chosen.add(story.id);
          else chosen.delete(story.id);
          compose.disabled = needsCase && !chosen.size;
        };
        const choice = el("label");
        choice.append(pick, el("span", story.title));
        tags.append(choice);
      }
      form.append(group);
    }
    form.append(el("h2", general ? t.general : kind === "resume" ? t.tailoredAction : t.letterAction));
    const recommended = ranked.filter(item => item.score > 0);
    caseGroup(recommended, t.suggested);
    caseGroup(ranked.filter(item => item.score === 0), recommended.length ? t.remaining : t.cases);
    const actions = el("div", null, "actions");
    actions.append(compose, button(t.cancel, closeEditor));
    form.append(actions);
    editor.replaceChildren(form);
    form.querySelector("input, button").focus();
  }

  function editText(kind, sources, initialText) {
    choices.hidden = true;
    history.hidden = true;
    const form = el("form", null, "card workspace-form");
    const text = el("textarea");
    text.rows = 12;
    text.required = true;
    text.value = initialText;
    const save = el("button", t.save, "primary");
    save.type = "submit";
    const error = el("p", null, "workspace-error");
    error.setAttribute("role", "alert");
    const actions = el("div", null, "actions");
    actions.append(save, button(t.cancel, closeEditor));
    form.append(el("h2", general ? t.general : t[kind]), field(t.body, text), createAiDraft(text, ctx));
    if (sources.length) form.append(el("p", t.sources + " — " + sources.map(s => s.title).join(", ")));
    form.append(error, actions);
    form.onsubmit = async event => {
      event.preventDefault();
      if (save.disabled) return;
      if (!text.value.trim()) { text.focus(); return; }
      save.disabled = true;
      form.inert = true;
      try {
        const item = {vacancyId, kind, body: text.value, caseIds: sources.map(s => s.id)};
        const version = await ctx.invoke("save_document", {item});
        if (!ctx.isCurrent()) return;
        versions.unshift(version);
        closeEditor();
        showHistory(version.id);
      } catch (cause) { error.textContent = String(cause); }
      finally { save.disabled = false; form.inert = false; }
    };
    editor.replaceChildren(form);
    text.focus();
  }

  function showHistory(openId) {
    history.replaceChildren(el("h2", t.history));
    if (!versions.length) history.append(el("p", t.empty, "company"));
    if (!canCreate) history.append(el("p", general ? t.profileHelp : t.noCases, "document-guidance"));
    for (const version of versions) {
      const detail = el("details", null, "document-version");
      const title = t[version.kind] + " · " + t.version + " #" + version.id;
      const status = version.sentAt == null ? t.saved
        : t.sent + " " + new Date(version.sentAt * 1000).toLocaleString(ctx.lang);
      detail.open = version.id === openId;
      const summary = el("summary");
      summary.append(el("strong", title), el("small", status));
      detail.append(summary);
      const body = el("textarea");
      body.setAttribute("aria-label", title);
      body.readOnly = true;
      body.value = version.body;
      body.rows = 10;
      detail.append(body);
      if (version.sources.length) detail.append(el("p", t.sources + " — " + version.sources.map(s => s.title).join(", ")));
      const actions = el("div", null, "actions");
      actions.append(button(t.copyVersion, () => {
        const currentCases = new Map(ctx.library.cases.map(story => [story.id, story]));
        editText(version.kind, version.sources.map(source => currentCases.get(source.id) ?? source), version.body);
      }));
      if (!general && version.sentAt == null) {
        const error = el("p", null, "workspace-error");
        error.setAttribute("role", "alert");
        const mark = button(t.mark, async () => {
          if (mark.disabled) return;
          mark.disabled = true;
          try {
            const marked = await ctx.invoke("mark_document_sent", {vacancyId, id: version.id});
            if (!ctx.isCurrent()) return;
            Object.assign(version, marked);
            showHistory(version.id);
          } catch (cause) { mark.disabled = false; error.textContent = String(cause); }
        });
        actions.append(mark);
        detail.append(error);
      }
      detail.append(actions);
      history.append(detail);
    }
  }
  showHistory(ctx.openVersionId);
  if (canCreate && (ctx.createKind === "resume" || (!general && ctx.createKind === "letter"))) start(ctx.createKind);
}
