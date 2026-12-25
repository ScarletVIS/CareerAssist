import {vacancyContext} from "./vacancy-navigation.mjs";
import {createAiDraft, createRewriteState, providerError} from "./ai-draft.mjs";
import {readingView, readingButton} from "./document-reading.mjs";
import {applicationMessage, mentionsSkill} from "./application-message.mjs";
import {contactBlock, documentCase, projectCaption, resumeCase} from "./document-facts.mjs";
import {resumePdfBlocks} from "./reading-sections.mjs";

const copy = {
  ru: {
    pdf: "Сохранить в PDF", pdfSaved: "Резюме сохранено в PDF.",
    improve: "Улучшить с помощью ИИ", review: "Посмотреть правку ИИ", waiting: "Готовится правка…",
    edit: "Править", read: "Читать", documents: "Документы", back: "К вакансиям", backProfile: "К профилю",
    general: "Общее резюме", generalAction: "Составить общее резюме", tailoredAction: "Резюме под вакансию",
    letterAction: "Текст отклика", suggested: "Предложены по навыкам", remaining: "Остальные кейсы",
    profileHelp: "Заполните профиль или добавьте кейс, чтобы составить резюме.", skills: "Навыки",
    resume: "Резюме", letter: "Сопроводительное письмо", kind: "Тип документа",
    cases: "Кейсы для документа", noCases: "Добавьте кейс в разделе «Опыт», чтобы составить документ.",
    compose: "Составить текст", save: "Сохранить версию", cancel: "Отмена", body: "Текст документа",
    history: "Сохранённые версии", empty: "Сохранённых версий пока нет.",
    sources: "Источники", version: "Версия", saved: "Сохранена", sent: "Отправлена",
    mark: "Отметить как отправленную", copyVersion: "Создать копию для правок",
    evidence: "Примеры из опыта",
    cause: "В кейсе есть мониторинг и цифры. Уточните, что изменили в системе. Пока метрика не включена.",
    outcome: "Мало контекста. В разделе «Опыт» уточните задачу или результат работы.",
    action: "В разделе «Опыт» уточните, что именно вы реализовали и как.",
    letterHelp: "Выберите до трёх кейсов. В отклик попадёт отдельный пример из каждого.",
    noMatch: "По навыкам вакансии совпадений нет. Выберите подходящие кейсы вручную.",
    notes: "В кейсе остались только рабочие заметки или заголовок содержит номер задачи. Уточните кейс в разделе «Опыт» или снимите выбор.",
    tooLong: "Примеры не помещаются в 600 знаков. Выберите меньше кейсов или кейсы с более коротким описанием.",
    draft: "Черновик", resumeDraft: "Продолжить черновик", deleteDraft: "Удалить черновик",
    deleteDraftQuestion: "Удалить черновик?", deleteDraftHelp: "Текст черновика и предложение ИИ будут удалены.",
    deleteVersion: "Удалить версию", deleteVersionQuestion: "Удалить сохранённую версию?",
    deleteSentHelp: "Текст и отметка об отправке этой версии будут удалены. Отклик останется в трекере.",
    deleteVersionHelp: "Текст этой версии будет удалён.",
    copyText: "Копировать текст", copied: "Текст скопирован.", copyError: "Не удалось скопировать текст.",
    storageError: "Не удалось сохранить состояние на диск. Оно доступно до закрытия приложения.",
  },
  en: {
    pdf: "Save as PDF", pdfSaved: "Résumé saved as PDF.",
    improve: "Improve with AI", review: "Review AI edit", waiting: "Preparing an edit…",
    edit: "Edit", read: "Read", documents: "Documents", back: "Back to vacancies", backProfile: "Back to profile",
    general: "General résumé", generalAction: "Compose general résumé", tailoredAction: "Tailor résumé",
    letterAction: "Write application message", suggested: "Suggested by matching skills", remaining: "Other cases",
    profileHelp: "Complete your profile or add a case to compose a résumé.", skills: "Skills",
    resume: "Résumé", letter: "Cover letter", kind: "Document type",
    cases: "Cases to include", noCases: "Add a case in Experience to compose a document.",
    compose: "Compose text", save: "Save version", cancel: "Cancel", body: "Document text",
    history: "Saved versions", empty: "No saved versions yet.",
    sources: "Source cases", version: "Version", saved: "Saved", sent: "Sent",
    mark: "Mark as sent", copyVersion: "Edit a copy", evidence: "Selected experience",
    cause: "Monitoring alone does not explain the change. Add what you changed in the system to include this metric.",
    outcome: "Add the task or outcome in Experience to give this case more context.",
    action: "Add your contribution to this outcome in Experience.",
    letterHelp: "Choose up to three cases. Each will contribute a separate example to the message.",
    noMatch: "No cases match the job skills. Choose relevant examples manually.",
    notes: "A case contains only work notes or has a ticket in its title. Edit the case in Experience or deselect it.",
    tooLong: "These examples do not fit in 600 characters. Choose fewer cases or ones with shorter descriptions.",
    draft: "Draft", resumeDraft: "Resume draft", deleteDraft: "Delete draft",
    deleteDraftQuestion: "Delete this draft?", deleteDraftHelp: "The draft text and AI suggestion will be deleted.",
    deleteVersion: "Delete version", deleteVersionQuestion: "Delete this saved version?",
    deleteSentHelp: "This version and its sent marker will be deleted. The application will stay in the tracker.",
    deleteVersionHelp: "The text of this version will be deleted.",
    copyText: "Copy text", copied: "Text copied.", copyError: "Could not copy the text.",
    storageError: "The workspace could not be saved to disk. It is available until you quit the application.",
  },
};

const normalize = s => s.trim().toLowerCase().replace(/\s+/g, " ");

function matchingSkill(job) {
  const required = new Set((job.skills ?? []).map(normalize));
  const context = normalize([job.title, job.description].filter(Boolean).join(" "))
    .split(" ").filter(word => !/@|:\/\/|www\.|\.\w+\//u.test(word)).join(" ");
  const scores = new Map();
  return name => {
    const key = normalize(name);
    if (!key) return 0;
    if (!scores.has(key)) {
      scores.set(key, required.has(key) ? 2 : Number(mentionsSkill(context, key)));
    }
    return scores.get(key);
  };
}

export function suggestedCases(job, stories) {
  if (!job) return stories.map(story => ({story, score: 0}));
  const match = matchingSkill(job);
  return stories.map(story => {
    const skills = (story.skills ?? []).filter(match);
    return {story, skills, score: skills.reduce((score, name) => score + match(name), 0)};
  }).sort((a, b) => b.score - a.score);
}

function relevantSkills(job, candidates) {
  const skillNames = new Map();
  const match = job ? matchingSkill(job) : () => true;
  for (const name of candidates) {
    if (match(name) && !skillNames.has(normalize(name))) skillNames.set(normalize(name), name);
  }
  return [...skillNames.values()];
}

export function composeDocument(kind, job, profile, cases, lang) {
  const prepare = kind === "letter" ? documentCase : resumeCase;
  cases = cases.map(story => prepare(story, lang)).filter(Boolean);
  const name = [profile.name, profile.details?.familyName].filter(Boolean).join(" ");
  if (kind === "letter" && job) {
    const skills = relevantSkills(job, [...cases.flatMap(story => story.skills ?? []), ...(profile.skills ?? [])]);
    return applicationMessage(job, name, cases, skills, lang);
  }
  const t = copy[lang] ?? copy.ru;
  const role = job?.title?.trim() || profile.role;
  const facts = cases.map(item => [item.title, projectCaption(item, lang), item.problem, item.action, item.result]
    .filter(Boolean).join("\n"));
  const skillNames = relevantSkills(job, [...(profile.skills ?? []), ...cases.flatMap(story => story.skills ?? [])]);
  const skills = skillNames.length ? `${t.skills}: ${skillNames.join(", ")}` : "";
  const formats = lang === "en" ? {remote: "Remote", hybrid: "Hybrid", office: "Office"}
    : {remote: "Удалённо", hybrid: "Гибрид", office: "Офис"};
  const work = formats[profile.workFormat] ?? profile.workFormat;
  return [name, role, profile.location, work, contactBlock(profile, lang), profile.summary, skills,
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
  const vacancy = general ? null : ctx.library.vacancies.find(item => item.id === vacancyId)
    ?? await ctx.invoke("vacancy_job", {id: vacancyId});
  if ((!general && !vacancy) || !ctx.isCurrent()) return;

  const state = ctx.workspace.open(vacancyId);
  await state.write?.catch(() => {});
  if (!ctx.isCurrent()) return;
  const [versions, profile, sources] = await Promise.all([
    ctx.invoke("list_documents", {vacancyId}), ctx.invoke("get_profile"),
    general ? [] : ctx.invoke("vacancy_sources", {id: vacancyId}),
  ]);
  if (!ctx.isCurrent()) return;

  const job = general ? null : {...vacancy, description: [vacancy.description, ...sources.map(source => source.description)].filter(Boolean).join("\n")};
  const hasProfile = [contactBlock(profile, ctx.lang), profile.name, profile.details?.familyName, profile.role, profile.summary, profile.workFormat, profile.location, ...(profile.skills ?? [])]
    .some(value => value?.trim());
  const canCreate = ctx.library.cases.length > 0 || (general && hasProfile);
  const header = el("div");
  header.append(el("h1", general ? t.general : t.documents));
  if (job) header.append(vacancyContext({...job, id: vacancyId}, ctx));
  const back = button(ctx.backLabel ?? (general ? t.backProfile : t.back), ctx.back, "section-back");
  const choices = el("div", null, "actions page-actions");
  choices.append(button(general ? t.generalAction : t.tailoredAction, () => start("resume"), "primary"));
  if (!general) choices.append(button(t.letterAction, () => start("letter")));
  const resume = button(t.resumeDraft, () => showEditor(true), "primary");
  ctx.toolbar.replaceChildren(back, header, choices, resume);

  const editor = el("section", null, "document-editor");
  const history = el("section", null, "card document-history");
  const storageNotice = el("p", t.storageError, "workspace-error");
  storageNotice.hidden = true;
  storageNotice.setAttribute("role", "status");
  ctx.content.className = "document-workspace";
  ctx.content.replaceChildren(storageNotice, editor, history);
  let editorView;
  ctx.signal?.addEventListener("abort", () => editorView?.abort(), {once: true});

  function persist() {
    const saved = state.persist();
    if (ctx.isCurrent()) storageNotice.hidden = saved;
  }

  async function write(operation) {
    const pending = Promise.resolve().then(operation);
    state.write = pending;
    try { return await pending; }
    finally { if (state.write === pending) state.write = null; }
  }

  function sourceDetails(items) {
    const details = el("details", null, "document-sources");
    details.append(el("summary", t.sources));
    const list = el("ul");
    for (const item of items) list.append(el("li", item.title));
    details.append(list);
    return details;
  }

  function confirm(trigger, title, help, actionText, action) {
    const dialog = el("dialog", null, "document-delete-confirmation");
    const heading = el("h2", title);
    heading.id = "document-delete-heading";
    const explanation = el("p", help);
    explanation.id = "document-delete-explanation";
    dialog.setAttribute("aria-labelledby", heading.id);
    dialog.setAttribute("aria-describedby", explanation.id);
    const error = el("p", null, "workspace-error");
    error.setAttribute("role", "alert");
    const cancel = button(t.cancel, () => dialog.close());
    const remove = button(actionText, async () => {
      if (remove.disabled || state.write || !ctx.isCurrent()) return;
      remove.disabled = cancel.disabled = true;
      error.textContent = "";
      try {
        const next = await action();
        if (!ctx.isCurrent()) return;
        dialog.close();
        next?.();
      } catch (cause) {
        if (ctx.isCurrent()) error.textContent = String(cause);
      } finally { remove.disabled = cancel.disabled = false; }
    }, "document-delete");
    dialog.oncancel = event => { if (remove.disabled) event.preventDefault(); };
    dialog.onclose = () => {
      dialog.remove();
      if (trigger.isConnected) trigger.focus({preventScroll: true});
    };
    const actions = el("footer");
    actions.append(cancel, remove);
    dialog.append(heading, explanation, error, actions);
    ctx.content.append(dialog);
    dialog.showModal();
    cancel.focus();
  }

  // Resolve project links and problems only for the résumé picker. Existing versions and
  // AI edits keep their original text even when the underlying case changes.
  let resumeStories;
  const summaries = new Map();
  async function loadResumeStories() {
    if (resumeStories) return;
    const {caseDetails = {}, entries = []} = ctx.library.cases.length ? await ctx.invoke("list_experience") : {};
    const projects = new Map(entries.filter(entry => entry.kind === "project" && Number.isSafeInteger(entry.id))
      .map(entry => [entry.id, entry.title]));
    resumeStories = ctx.library.cases.map(story => {
      const details = caseDetails[story.id];
      const record = {...story, problem: details?.problem ?? "", projectName: projects.get(details?.projectId)};
      summaries.set(story.id, resumeCase(record, ctx.lang));
      return record;
    });
  }

  async function start(kind) {
    if (state.editor || choices.inert) return;
    choices.inert = true;
    try {
      if (kind === "resume") await loadResumeStories();
      const caseIds = kind === "letter"
        ? await ctx.invoke("letter_case_ids", {id: vacancyId})
        : suggestedCases(job, resumeStories).filter(row => {
          if (!row.score) return false;
          const item = summaries.get(row.story.id);
          return item && item.hint !== "outcome" && item.hint !== "action";
        })
          .map(row => row.story.id);
      if (!ctx.isCurrent() || state.editor) return;
      state.editor = {step: "cases", kind, caseIds};
      showEditor(true);
    } catch (cause) {
      if (ctx.isCurrent()) editor.replaceChildren(el("p", String(cause), "workspace-error"));
    } finally { choices.inert = false; }
  }

  function showEditor(focus, editCopy = false) {
    editorView?.abort();
    editorView = new AbortController();
    state.showDraft = true;
    persist();
    choices.hidden = resume.hidden = history.hidden = true;
    const record = state.editor;
    if (record.step === "cases") chooseCases(record, focus);
    else editText(record, focus, editCopy);
  }

  function discardEditor() {
    state.editor = null;
    showHistory(true);
  }

  function chooseCases(record, focus) {
    const {kind} = record;
    const form = el("form", null, "card workspace-form");
    const letter = kind === "letter";
    const ranked = suggestedCases(job, letter ? ctx.library.cases : resumeStories);
    const stories = new Map(ranked.map(({story}) => [story.id, story]));
    const retained = record.caseIds.filter(id => stories.has(id));
    const chosen = new Set(letter ? retained.slice(0, 3) : retained);
    const picks = [];
    const error = el("p", null, "workspace-error");
    error.setAttribute("role", "alert");
    error.hidden = true;
    const compose = button(t.compose, () => {
      const selected = letter ? [...chosen].map(id => stories.get(id))
        : ranked.filter(row => chosen.has(row.story.id)).map(row => row.story);
      const unsuitable = selected.find(story => letter ? !documentCase(story, ctx.lang) : !summaries.get(story.id));
      if (unsuitable) {
        error.textContent = [unsuitable.title, t.notes].join(". ");
        error.hidden = false;
        return;
      }
      const body = composeDocument(kind, job, profile, selected, ctx.lang);
      if (letter && !body) {
        error.textContent = t.tooLong;
        error.hidden = false;
        return;
      }
      state.editor = {step: "text", kind, sources: selected.map(({id, title}) => ({id, title})), body,
        rewrite: createRewriteState(body)};
      showEditor(true);
    }, "primary");
    const needsCase = !general || !hasProfile;
    function syncSelection() {
      compose.disabled = needsCase && !chosen.size;
      if (letter) for (const pick of picks) pick.disabled = !pick.checked && chosen.size >= 3;
      error.hidden = true;
    }

    function caseGroup(items, title) {
      if (!items.length) return;
      const group = el("fieldset");
      const tags = el("div", null, "document-case-options");
      group.append(el("legend", title), tags);
      for (const {story, skills} of items) {
        const pick = el("input");
        pick.type = "checkbox";
        picks.push(pick);
        pick.checked = chosen.has(story.id);
        pick.onchange = () => {
          if (pick.checked) chosen.add(story.id);
          else chosen.delete(story.id);
          record.caseIds = [...chosen];
          persist();
          syncSelection();
        };
        const choice = el("label");
        const label = el("span", story.title);
        if (letter && skills.length) label.append(el("small", skills.join(", ")));
        if (!letter) {
          const caption = projectCaption(story, ctx.lang);
          if (caption) label.append(el("small", caption));
          const hint = summaries.get(story.id)?.hint;
          if (hint) label.append(el("small", t[hint]));
        }
        choice.append(pick, label);
        tags.append(choice);
      }
      form.append(group);
    }
    form.append(el("h2", general ? t.general : kind === "resume" ? t.tailoredAction : t.letterAction));
    if (letter) {
      form.append(el("p", t.letterHelp, "company"));
      if (!ranked.some(row => row.score > 0)) form.append(el("p", t.noMatch, "company"));
    }
    caseGroup(ranked.filter(row => row.score > 0), t.suggested);
    caseGroup(ranked.filter(row => row.score === 0), ranked.some(row => row.score > 0) ? t.remaining : t.cases);
    syncSelection();
    form.append(error);
    const actions = el("div", null, "actions");
    actions.append(compose, button(t.cancel, discardEditor));
    form.append(actions);
    editor.replaceChildren(form);
    if (focus) form.querySelector("input, button")?.focus();
  }

  function pdfButton(getBody, sources, error) {
    const download = button(t.pdf, async () => {
      if (download.disabled || !ctx.isCurrent()) return;
      const blocks = resumePdfBlocks(getBody(), sources);
      if (!blocks.length) return;
      download.disabled = true;
      error.textContent = "";
      try {
        const saved = await ctx.invoke("export_resume_pdf", {blocks, language: ctx.lang});
        if (saved && ctx.isCurrent()) ctx.notice(t.pdfSaved);
      } catch (cause) {
        if (ctx.isCurrent()) error.textContent = providerError(cause, ctx.lang);
      } finally { download.disabled = !getBody().trim(); }
    });
    return download;
  }

  function editText(record, focus, editCopy) {
    const {kind, sources} = record;
    const form = el("form", null, "card workspace-form document-edit");
    const text = el("textarea");
    text.rows = 16;
    text.required = true;
    text.value = record.body;
    const bodyField = field(t.body, text);
    bodyField.className = "document-draft-field";
    const panels = el("div", null, "document-edit-panels");
    const {signal} = editorView;
    const rewrite = createAiDraft(text, {...ctx, kind, sources, job, signal, isCurrent: () => ctx.isCurrent() && !signal.aborted,
      onInput(value) { if (state.editor === record) record.body = value; },
      onChange() { if (state.editor === record) persist(); },
      onPreview(visible) { panels.classList.toggle("has-proposal", visible); },
    }, record.rewrite);
    panels.append(bodyField, rewrite.actions, rewrite.result);

    const save = el("button", t.save, "primary");
    save.type = "submit";
    const error = el("p", record.error, "workspace-error");
    error.setAttribute("role", "alert");
    const actions = el("div", null, "actions");
    const remove = button(t.deleteDraft, () => confirm(remove, t.deleteDraftQuestion, t.deleteDraftHelp, t.deleteDraft,
      () => discardEditor), "document-delete");
    actions.append(save);
    if (kind === "resume") {
      const download = pdfButton(() => text.value, sources, error);
      const sync = () => { download.disabled = !text.value.trim(); };
      text.addEventListener("input", sync, {signal});
      sync();
      actions.append(download);
    }
    actions.append(button(t.history, () => showHistory(true)), remove);
    const title = `${t.draft} · ${t[kind]}`;
    const options = {title, lang: ctx.lang, kind, sources};
    const header = el("div", null, "document-edit-header");
    const preview = el("div", null, "document-preview");
    const edit = button(t.edit, () => setEditing(true, true));
    const improve = button(t.improve, () => {
      if (record.rewrite.pending) return;
      setEditing(true, false);
      if (record.rewrite.proposal) return rewrite.proposal.focus();
      rewrite.status.focus();
      return rewrite.requestEdit();
    });
    const read = button(t.read, () => setEditing(false, true));
    function syncDraftControls() {
      read.disabled = !text.value.trim();
      improve.disabled = record.rewrite.pending;
      improve.textContent = record.rewrite.pending ? t.waiting : record.rewrite.proposal ? t.review : t.improve;
    }
    record.rewrite.events.addEventListener("change", syncDraftControls, {signal});
    syncDraftControls();
    header.append(el("h2", title), read);
    form.append(header, panels, preview);
    function setEditing(editing, focusControl) {
      editing ||= !text.value.trim();
      panels.hidden = header.hidden = !editing;
      preview.hidden = editing;
      text.required = editing;
      if (editing) {
        preview.replaceChildren();
        if (focusControl) text.focus();
      } else {
        preview.replaceChildren(readingView(text.value, options, [improve, edit]));
        if (focusControl) edit.focus({preventScroll: true});
      }
    }
    if (sources.length) form.append(sourceDetails(sources));
    form.append(error, actions);
    form.onsubmit = async event => {
      event.preventDefault();
      if (state.write || save.disabled) return;
      if (!text.value.trim()) { text.focus(); return; }
      save.disabled = true;
      form.inert = true;
      try {
        const version = await write(async () => {
          try {
            const item = {vacancyId, kind, body: text.value, caseIds: sources.map(source => source.id)};
            const saved = await ctx.invoke("save_document", {item});
            state.editor = null;
            state.versionId = saved.id;
            state.showDraft = false;
            persist();
            return saved;
          } catch (cause) {
            record.error = String(cause);
            throw cause;
          }
        });
        if (!ctx.isCurrent()) return;
        versions.unshift(version);
        showHistory(true);
      } catch { if (ctx.isCurrent()) error.textContent = record.error; }
      finally { save.disabled = false; form.inert = false; }
    };
    editor.replaceChildren(form);
    setEditing(Boolean(editCopy || record.rewrite.proposal || record.rewrite.pending), focus);
  }

  function showHistory(focus) {
    editorView?.abort();
    editor.replaceChildren();
    state.showDraft = false;
    choices.hidden = !canCreate || !!state.editor;
    resume.hidden = !state.editor;
    history.hidden = false;
    const heading = el("h2", t.history);
    heading.tabIndex = -1;
    history.replaceChildren(heading);
    const selected = versions.find(version => version.id === state.versionId) ?? versions[0];
    state.versionId = selected?.id ?? null;
    persist();

    if (!selected) {
      history.append(el("p", t.empty, "company"));
      if (!canCreate) history.append(el("p", general ? t.profileHelp : t.noCases, "document-guidance"));
      if (focus) heading.focus({preventScroll: true});
      return;
    }
    const layout = el("div", null, "document-history-layout");
    const list = el("nav", null, "document-version-list");
    list.setAttribute("aria-label", t.history);
    let selectedButton;
    const status = version => version.sentAt == null ? t.saved
      : `${t.sent} ${new Date(version.sentAt * 1000).toLocaleString(ctx.lang)}`;
    for (const version of versions) {
      const option = button("", () => {
        if (version === selected) return;
        state.versionId = version.id;
        showHistory(true);
      }, "document-version-option");
      option.append(el("strong", `${t[version.kind]} · #${version.id}`), el("small", status(version)));
      if (version === selected) {
        option.setAttribute("aria-current", "true");
        selectedButton = option;
      }
      list.append(option);
    }
    const reader = el("article", null, "document-reader");
    const readerHeading = el("header", null, "document-reader-header");
    const options = {title: t[selected.kind], lang: ctx.lang, kind: selected.kind, sources: selected.sources};
    readerHeading.append(el("small", `${t.version} #${selected.id} · ${status(selected)}`));
    reader.append(readerHeading, readingView(selected.body, options));
    if (selected.sources.length) reader.append(sourceDetails(selected.sources));
    const error = el("p", null, "workspace-error");
    error.setAttribute("role", "alert");
    const actions = el("div", null, "actions");
    if (selected.kind === "resume") readerHeading.append(pdfButton(() => selected.body, selected.sources, error));
    actions.append(readingButton(() => selected.body, options), button(t.copyText, async () => {
      error.textContent = "";
      try {
        await navigator.clipboard.writeText(selected.body);
        if (ctx.isCurrent()) ctx.notice(t.copied);
      } catch { if (ctx.isCurrent() && reader.isConnected) error.textContent = t.copyError; }
    }));
    if (!state.editor) actions.append(button(t.copyVersion, () => {
      state.editor = {step: "text", kind: selected.kind, sources: selected.sources, body: selected.body,
        rewrite: createRewriteState(selected.body)};
      showEditor(true, true);
    }));
    if (!general && selected.sentAt == null) {
      const mark = button(t.mark, async () => {
        if (state.write) return;
        mark.disabled = true;
        error.textContent = "";
        try {
          const marked = await write(() => ctx.invoke("mark_document_sent", {vacancyId, id: selected.id}));
          if (!ctx.isCurrent()) return;
          Object.assign(selected, marked);
          if (!history.hidden && state.versionId === selected.id) showHistory(true);
        } catch (cause) { if (ctx.isCurrent() && reader.isConnected) error.textContent = String(cause); }
        finally { mark.disabled = false; }
      });
      actions.append(mark);
    }
    const remove = button(t.deleteVersion, () => confirm(remove, t.deleteVersionQuestion,
      selected.sentAt == null ? t.deleteVersionHelp : t.deleteSentHelp, t.deleteVersion, async () => {
        await write(async () => {
          await ctx.invoke("delete_document", {vacancyId, id: selected.id});
          if (state.versionId === selected.id) {
            const index = versions.indexOf(selected);
            state.versionId = (versions[index + 1] ?? versions[index - 1])?.id ?? null;
            persist();
          }
        });
        return () => {
          versions.splice(versions.indexOf(selected), 1);
          showHistory(true);
        };
      }), "document-delete");
    actions.append(remove);
    reader.append(error, actions);
    layout.append(list, reader);
    history.append(layout);
    if (focus) selectedButton.focus({preventScroll: true});
  }

  if (state.editor?.kind === "resume" && state.editor.step === "cases") {
    await loadResumeStories();
    if (!ctx.isCurrent()) return;
  }
  if (versions.some(version => version.id === ctx.openVersionId)) {
    state.versionId = ctx.openVersionId;
    showHistory(false);
  } else if (state.editor && state.showDraft) showEditor(false);
  else if (!state.editor && canCreate && (ctx.createKind === "resume" || (!general && ctx.createKind === "letter"))) await start(ctx.createKind);
  else showHistory(false);
}
