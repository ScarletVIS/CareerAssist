import {button, element, field, resumeCatalog} from "./application-fields.mjs";
import {providerError} from "./ai-draft.mjs";
import {composeDocument, suggestedCases} from "./documents.mjs";
import {readingButton} from "./document-reading.mjs";

function rank(cards) {
  return cards.sort((a, b) => (b.score ?? -1) - (a.score ?? -1)
    || b.coveredSkills - a.coveredSkills || b.id - a.id);
}

function prepare(job, profile, cases, base, lang) {
  const examples = suggestedCases(job, cases).filter(item => item.score > 0).slice(0, 3).map(item => item.story);
  const letterCases = examples.slice(0, 1);
  const letter = composeDocument("letter", job, profile, letterCases, lang);
  const sources = {caseIds: examples.map(item => item.id), letterCaseIds: letterCases.map(item => item.id)};
  if (base) {
    const position = [job.title, job.company].filter(Boolean).join(" · ");
    const heading = lang === "en" ? `Application for ${position}` : `Резюме на вакансию «${position}»`;
    const additional = examples.filter(item => !base.body.includes(item.result || item.action || item.title))
      .map(item => [item.title, item.action, item.result].filter(Boolean).join("\n"));
    const liveIds = new Set(cases.map(item => item.id));
    const saved = (base.sources ?? []).map(source => source.id).filter(id => liveIds.has(id));
    sources.caseIds = [...new Set([...saved, ...sources.caseIds])];
    return {resume: [heading, base.body, ...additional].join("\n\n"), letter, sources};
  }
  const contact = profile.details?.contacts?.find(item => item.primary)?.value;
  const hasProfile = profile.summary || profile.name || profile.role || profile.skills?.length || contact;
  const resume = hasProfile || examples.length
    ? [composeDocument("resume", job, profile, examples, lang), contact].filter(Boolean).join("\n\n")
    : "";
  return {resume, letter, sources};
}

export async function renderPreparedApplications({
  content, toolbar, lang, invoke, isCurrent, openResumes, openVacancy, afterApplied, openSources, initialId,
}) {
  const tr = (ru, en) => lang === "en" ? en : ru;
  toolbar.append(element("h1", tr("Готовые отклики", "Prepared applications")),
    button(tr("Поиск по расписанию", "Scheduled search"), openSources));
  const [snapshot, profile, library, bases] = await Promise.all([
    invoke("prepared_candidates"), invoke("get_profile"), invoke("library"), resumeCatalog(invoke),
  ]);
  if (!isCurrent()) return;
  const profileChoice = ["0", tr("Профиль и опыт", "Profile and experience")];
  const versions = new Map();
  let detailRequest = 0;
  let baseId = bases.latest;
  let cards = rank(snapshot.cards);
  let active = initialId == null ? cards[0] : cards.find(job => job.id === initialId);
  let unavailable = initialId != null && !active;
  let completed = false;
  let applying = false;
  let generation = 0;
  let visible = Math.max(20, cards.indexOf(active) + 1);
  const drafts = new Map();
  const selectedBases = new Map();
  const page = element("div", null, "prepared-applications");
  const shortlist = element("section", null, "card prepared-shortlist");
  const detail = element("section", null, "card prepared-detail");
  page.append(shortlist, detail);
  content.append(page);

  function showList() {
    shortlist.replaceChildren();
    if (!cards.length) {
      shortlist.append(element("h2", tr("Нет новых вакансий для отклика", "No new jobs to apply to")),
        element("p", tr("Здесь появятся вакансии из вашей коллекции, на которые вы ещё не откликались.",
          "Jobs in your collection that you haven’t applied to will appear here."), "company"));
      return;
    }
    shortlist.append(element("h2", tr("По соответствию профилю", "Best matches first")));
    const list = element("ol", null, "application-choices");
    for (const job of cards.slice(0, visible)) {
      const row = element("li");
      const choice = button("", () => {
        if (applying || active?.id === job.id) return;
        active = job;
        unavailable = false;
        completed = false;
        showList();
        showDetail();
        detail.querySelector("h2").focus({preventScroll: true});
      });
      choice.className = "application-choice";
      choice.setAttribute("aria-pressed", String(job.id === active?.id));
      const summary = element("span", null, "application-choice-summary");
      summary.append(element("strong", job.title), element("small", [job.company, job.location, job.source].filter(Boolean).join(" · ")));
      choice.append(summary, element("span", job.score == null ? tr("Без оценки", "Unscored") : `${job.score}/100`, "application-status"));
      row.append(choice);
      list.append(row);
    }
    shortlist.append(list);
    if (cards.length > visible) shortlist.append(button(tr("Показать ещё", "Show more"), () => {
      visible += 20;
      showList();
    }));
  }

  async function showDetail() {
    const request = ++detailRequest;
    detail.replaceChildren();
    detail.hidden = !active && !unavailable;
    if (!active) {
      if (unavailable) detail.append(element("p", tr("Выбранная вакансия изменилась или больше недоступна.",
        "The selected job changed or is no longer available.")));
      return;
    }
    const job = active;
    const title = element("h2", job.title);
    title.tabIndex = -1;
    const identity = element("div");
    identity.append(title, element("p", [job.company, job.location, job.source].filter(Boolean).join(" · "), "company"));
    const head = element("header", null, "application-inspector-heading");
    head.append(identity, button(tr("Открыть вакансию", "View job"), () => openVacancy(job.id)));
    detail.append(head);
    if (completed) {
      const done = element("p", tr("Отклик отмечен в трекере. Завершите отправку на открывшейся странице.",
        "Marked as applied. Finish submitting on the page that opened."), "prepared-matches");
      done.setAttribute("role", "status");
      detail.append(done);
    }
    if (job.matchedSkills.length) {
      detail.append(element("p", [tr("Совпали навыки", "Matching skills"), job.matchedSkills.join(", ")].join(" · "), "prepared-matches"));
    }

    const selected = selectedBases.get(job.id) ?? baseId;
    selectedBases.set(job.id, selected);
    if (!completed) {
      const controls = element("div", null, "prepared-controls");
      const base = bases.field(controls, tr("Основа резюме", "Résumé source"), profileChoice, {lang, value: selected});
      base.onchange = () => {
        baseId = Number(base.value);
        selectedBases.set(job.id, baseId);
        return showDetail();
      };
      controls.append(button(tr("Общие резюме", "General résumés"), openResumes));
      detail.append(controls);
    }
    const status = element("p", null, "company");
    status.setAttribute("role", "status");
    const error = element("p", null, "workspace-error");
    error.setAttribute("role", "alert");
    const key = JSON.stringify([job.id, job.title, job.company, selected]);
    if (!drafts.has(key)) {
      if (selected && !versions.has(selected)) {
        status.textContent = tr("Загружаем резюме…", "Loading résumé…");
        detail.append(status);
        try {
          const version = await invoke("resume_version", {id: selected});
          if (!isCurrent() || request !== detailRequest) return;
          versions.set(selected, version);
        } catch (cause) {
          if (!isCurrent() || request !== detailRequest) return;
          status.textContent = "";
          error.textContent = providerError(cause, lang);
          detail.append(error, button(tr("Повторить", "Retry"), showDetail));
          return;
        }
        status.textContent = "";
      }
      drafts.set(key, prepare(job, profile, library.cases, versions.get(selected), lang));
    }
    const draft = drafts.get(key);
    const apply = button(tr("Откликнуться", "Apply"), submit);
    apply.className = "primary";
    function check() {
      apply.disabled = applying || !job.url || !draft.resume.trim() || !draft.letter.trim();
    }
    async function submit() {
      if (apply.disabled || completed || !isCurrent() || active !== job) return;
      applying = true;
      generation++;
      page.inert = true;
      check();
      error.textContent = "";
      try {
        await invoke("prepared_apply", {id: job.id, url: job.url, revision: snapshot.revision,
          resume: draft.resume, letter: draft.letter, sources: draft.sources});
        completed = true;
        cards = cards.filter(item => item.id !== job.id);
        if (isCurrent()) {
          showList();
          showDetail();
        }
        await afterApplied(job.id);
      } catch (cause) {
        if (isCurrent()) detail.querySelector("[role=alert]").textContent = providerError(cause, lang);
      } finally {
        applying = false;
        page.inert = false;
        check();
      }
    }
    function editor(kind, label, rows) {
      const panel = element("section", null, "prepared-document");
      const actions = element("div", null, "actions");
      const input = field(panel, label, "textarea", {value: draft[kind], rows, readOnly: completed});
      const ids = kind === "resume" ? draft.sources.caseIds : draft.sources.letterCaseIds;
      const read = readingButton(() => input.value, {
        kind, lang, title: label, sources: library.cases.filter(item => ids.includes(item.id)),
      });
      read.disabled = !input.value.trim();
      if (kind === "resume") input.placeholder = tr("Введите резюме или выберите сохранённую версию.",
        "Enter your résumé or choose a saved version.");
      input.oninput = () => {
        draft[kind] = input.value;
        read.disabled = !input.value.trim();
        check();
      };
      const copy = button(tr("Копировать", "Copy"), async () => {
        try {
          await navigator.clipboard.writeText(input.value);
          status.textContent = tr("Текст скопирован", "Text copied");
        } catch {
          input.focus();
          input.select();
          status.textContent = tr("Текст выделен. Скопируйте его вручную.", "Text selected. Copy it manually.");
        }
      });
      const save = button(tr("Сохранить DOCX", "Save DOCX"), async () => {
        save.disabled = true;
        error.textContent = "";
        try {
          if (await invoke("prepared_export", {kind, body: input.value})) status.textContent = tr("Файл сохранён", "File saved");
        } catch (cause) {
          error.textContent = providerError(cause, lang);
        } finally {
          save.disabled = false;
        }
      });
      for (const control of [copy, save]) control.setAttribute("aria-label", `${control.textContent} · ${label}`);
      actions.append(read, copy, save);
      panel.append(actions);
      detail.append(panel);
    }
    editor("letter", tr("Сопроводительное письмо", "Cover letter"), 6);
    editor("resume", tr("Резюме", "Résumé"), 9);
    const footer = element("footer");
    if (!completed && job.url) {
      check();
      footer.append(apply, element("small", tr("Откроется страница отклика. В трекере сразу появится отметка об отклике.",
        "Opens the application page and marks this job as applied in your tracker.")));
    } else if (!completed) {
      footer.append(element("small", tr("У вакансии нет ссылки для отклика. Скопируйте документы для отправки вручную.",
        "This job has no application link. Copy the documents to submit them manually.")));
    }
    detail.append(error, status, footer);
  }

  showList();
  await showDetail();
  if (initialId != null) shortlist.querySelector('[aria-pressed="true"]')?.scrollIntoView({block: "nearest"});
  return async () => {
    if (!isCurrent() || applying) return;
    const request = ++generation;
    const next = await invoke("prepared_candidates");
    if (!isCurrent() || applying || generation !== request || snapshot.revision !== next.revision) return;
    cards = rank(next.cards);
    if (!completed && active) {
      const current = cards.find(job => job.id === active.id);
      if (!current || current.url !== active.url || current.title !== active.title || current.company !== active.company) {
        // Never replace the target behind an active application button during a background update.
        unavailable = true;
        active = undefined;
        showDetail();
      }
    } else if (!active && !unavailable && cards.length) {
      active = cards[0];
      showDetail();
    }
    showList();
  };
}
