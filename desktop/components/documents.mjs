import {createAiDraft, createRewriteState, providerError} from "./ai-draft.mjs";
import {readingView, readingButton} from "./document-reading.mjs";
import {applicationMessage, mentionsSkill} from "./application-message.mjs";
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
    letterHelp: "Выберите один кейс для короткого отклика. Лучше всего подойдёт пример с конкретным результатом.",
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
    letterHelp: "Choose one case for a short message. An example with a specific outcome works best.",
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
  const context = normalize([job.title, job.description].filter(Boolean).join(" "));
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
  return stories.map(story => ({
    story, score: (story.skills ?? []).reduce((score, name) => score + match(name), 0),
  })).sort((a, b) => b.score - a.score);
}

function selectedStories(kind, ranked) {
  if (kind !== "letter" || !ranked.length) return ranked.map(row => row.story);
  // Among equally relevant examples, prefer one with a concrete outcome.
  const best = ranked.find(row => row.score === ranked[0].score && row.story.result?.trim()) ?? ranked[0];
  return [best.story];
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
  const name = [profile.name, profile.details?.familyName].filter(Boolean).join(" ");
  if (kind === "letter" && job) {
    const [story] = selectedStories(kind, suggestedCases(job, cases));
    const skills = relevantSkills(job, [...(story?.skills ?? []), ...(profile.skills ?? [])]);
    return applicationMessage(job, name, story, skills, lang);
  }
  const t = copy[lang] ?? copy.ru;
  const role = job ? [job.title, job.company].filter(Boolean).join(" · ") : profile.role;
  const facts = cases.map(item => [item.title, item.action, item.result].filter(Boolean).join("\n"));
  const skillNames = relevantSkills(job, [...(profile.skills ?? []), ...cases.flatMap(story => story.skills ?? [])]);
  const skills = skillNames.length ? `${t.skills}: ${skillNames.join(", ")}` : "";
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
  const hasProfile = [profile.name, profile.details?.familyName, profile.role, profile.summary, profile.workFormat, profile.location, ...(profile.skills ?? [])]
    .some(value => value?.trim());
  const canCreate = ctx.library.cases.length > 0 || (general && hasProfile);
  const header = el("div");
  header.append(el("h1", general ? t.general : t.documents));
  if (job) header.append(el("p", [job.title, job.company].filter(Boolean).join(" · "), "page-context"));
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

  function start(kind) {
    const matched = suggestedCases(job, ctx.library.cases).filter(row => row.score > 0);
    const caseIds = selectedStories(kind, matched).map(story => story.id);
    state.editor = {step: "cases", kind, caseIds};
    showEditor(true);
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
    const ranked = suggestedCases(job, ctx.library.cases);
    const letter = kind === "letter";
    const previous = new Set(record.caseIds);
    const retained = ranked.filter(({story}) => previous.has(story.id));
    // Older in-progress letters may still have several cases checked.
    const chosen = new Set(selectedStories(kind, retained).map(story => story.id));
    const compose = button(t.compose, () => {
      const selected = ranked.filter(row => chosen.has(row.story.id)).map(row => row.story);
      const body = composeDocument(kind, job, profile, selected, ctx.lang);
      state.editor = {step: "text", kind, sources: selected.map(({id, title}) => ({id, title})), body,
        rewrite: createRewriteState(body)};
      showEditor(true);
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
        pick.type = letter ? "radio" : "checkbox";
        if (letter) pick.name = "letter-case";
        pick.checked = chosen.has(story.id);
        pick.onchange = () => {
          if (letter) chosen.clear();
          if (pick.checked) chosen.add(story.id);
          else chosen.delete(story.id);
          record.caseIds = [...chosen];
          persist();
          compose.disabled = needsCase && !chosen.size;
        };
        const choice = el("label");
        choice.append(pick, el("span", story.title));
        tags.append(choice);
      }
      form.append(group);
    }
    form.append(el("h2", general ? t.general : kind === "resume" ? t.tailoredAction : t.letterAction));
    if (letter) form.append(el("p", t.letterHelp, "company"));
    caseGroup(ranked.filter(row => row.score > 0), t.suggested);
    caseGroup(ranked.filter(row => row.score === 0), ranked.some(row => row.score > 0) ? t.remaining : t.cases);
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
    const rewrite = createAiDraft(text, {...ctx, kind, sources, signal, isCurrent: () => ctx.isCurrent() && !signal.aborted,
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

  if (versions.some(version => version.id === ctx.openVersionId)) {
    state.versionId = ctx.openVersionId;
    showHistory(false);
  } else if (state.editor && state.showDraft) showEditor(false);
  else if (!state.editor && canCreate && (ctx.createKind === "resume" || (!general && ctx.createKind === "letter"))) start(ctx.createKind);
  else showHistory(false);
}
