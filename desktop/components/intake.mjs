import {setSelectOptions} from "./paged-select.mjs";
import {linkedInPostingPath, linkedInPostingUrl, linkedInViewer} from "./linkedin-view.mjs";
import {appendHimalayasLink} from "./himalayas-view.mjs";
import {linkedInImportStatus, loadLinkedInJobs} from "./linkedin-account.mjs";
import {providerNames} from "./ai-draft.mjs";
import {parseVacancies} from "./vacancy-parser.mjs";
import {editRequirements, editVacancyTerms} from "./fit.mjs";
import {text} from "../i18n.mjs";
import {directoryIcon} from "./directory-icon.mjs";
import {vacancyAnalysisOptions} from "./vacancy-analysis.mjs";
import {renderVacancySearches} from "./vacancy-searches.mjs";
import {catalogExamples, companyBoardExamples} from "./vacancy-providers.mjs";

const providers = {
  paste: ["Текст или CSV", "Text or CSV"],
  company: ["Сайт компании", "Company website"],
  hh: ["hh.ru", "hh.ru"],
  telegram: ["Telegram", "Telegram"],
  linkedin: ["LinkedIn", "LinkedIn"],
  geekjob: ["GeekJob", "GeekJob"],
  getmatch: ["getmatch", "getmatch"],
  talanto: ["Talanto", "Talanto"],
  himalayas: ["Himalayas", "Himalayas"],
  greenhouse: ["Greenhouse", "Greenhouse"],
  lever: ["Lever", "Lever"],
  ashby: ["Ashby", "Ashby"],
};

const postingPaths = {
  hh: /^\/vacancy\/[1-9]\d*\/?$/,
  telegram: /^\/(?:s\/)?[a-z][\w]{4,31}\/[1-9]\d*\/?$/i,
  linkedin: linkedInPostingPath,
  geekjob: /^\/vacancy\/[0-9a-f]{24}\/?$/i,
  getmatch: /^\/vacancies\/[1-9]\d*(?:-[\w-]+)?\/?$/,
  talanto: /^\/jobs\/[0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12}\/?$/i,
  greenhouse: /^\/[^/]+\/jobs\/[^/]+\/?$/,
  lever: /^\/[^/]+\/[^/]+\/?$/,
  ashby: /^\/[^/]+\/[^/]+\/?$/,
};

function node(tag, text, className) {
  const element = document.createElement(tag);
  if (text) element.textContent = text;
  if (className) element.className = className;
  return element;
}

function field(parent, label, tag = "input") {
  const wrapper = node("label", label);
  const control = node(tag);
  wrapper.append(control);
  parent.append(wrapper);
  return control;
}

function button(parent, text, fn, cls) {
  const element = node("button", text, cls);
  element.type = "button";
  element.onclick = fn;
  parent.append(element);
  return element;
}

function errorText(cause, lang) {
  const message = cause instanceof Error ? cause.message : String(cause);
  const [ru,en] = message.split(" / ");
  return en && /[а-яё]/iu.test(ru) ? (lang === "en" ? en : ru) : message;
}

function readSkills(value) {
  return value.split(",").map(name => name.trim()).filter(Boolean);
}

function mergeSkills(known, suggested) {
  const names = new Map();
  for (const skill of [...known, ...suggested]) {
    const key = skill.replace(/\s+/gu, " ").trim().toLowerCase();
    if (!names.has(key)) names.set(key, skill);
  }
  return [...names.values()];
}

function suggestedTerms(known, suggested) {
  const result = {...known};
  for (const key of ["location", "workFormat", "employmentType", "remoteScope"]) {
    if (!known[key] && suggested[key]) result[key] = suggested[key];
  }
  // Keep amounts, currency and period from one offer together.
  if (known.salaryMin == null && known.salary == null && (suggested.salaryMin != null || suggested.salary != null)) {
    const {salaryMin, salary, currency, period, salaryNet} = suggested;
    Object.assign(result, {salaryMin, salary, currency, period, salaryNet, salaryBasisUnknown: salaryNet == null});
  }
  return result;
}

function revertSuggestions(current, before, suggested) {
  return Object.fromEntries(Object.entries(current).map(([key, value]) =>
    [key, JSON.stringify(value) === JSON.stringify(suggested[key]) ? before[key] : value]));
}

function review(rows, panel, {tr, lang, invoke, isCurrent, refresh, setBusy, options, autoAnalyze, analysisWait, refineTitle, fromAccount,
  accountScheduleId, dismissScheduled, selectOnlyWithDescriptions = false, compact = false}, notify) {
  const summary = node("h2", tr("Предпросмотр", "Preview") + " · " + rows.length);
  const heading = compact ? node("div", null, "feed-preview-heading") : summary;
  if (compact) heading.append(summary);
  panel.replaceChildren(heading);
  if (!rows.length) {
    panel.append(node("p", dismissScheduled ? tr("Новых вакансий для просмотра нет.", "No new vacancies to review.")
        : tr("Вакансий по этому запросу нет.", "No vacancies matched this request.")));
    return;
  }
  const controls = node("div", null, "actions");
  const cards = node("div", null, "import-cards");
  const progressBar = node("div", null, "intake-progress");
  const progress = node("p");
  progress.setAttribute("role", "status");
  progress.setAttribute("aria-atomic", "true");
  progressBar.append(progress);
  const entries = rows.map(item => {
    const card = node("article", null, "card intake-card");
    const label = node("label", null, "intake-choice");
    const checked = node("input");
    checked.type = "checkbox";
    checked.checked = true;
    const name = node("span", item.title);
    label.append(checked, name);
    card.append(label);
    const detail = node("details");
    detail.append(node("summary", tr("Описание и поля", "Description and fields")));
    const title = field(detail, tr("Название вакансии", "Vacancy title"));
    title.value = item.title;
    const company = field(detail, tr("Компания", "Company"));
    company.value = item.company;
    const url = field(detail, tr("Исходная ссылка", "Source link"));
    url.value = item.url;
    const description = field(detail, tr("Описание", "Description"), "textarea");
    description.value = item.description;
    description.rows = 5;
    const linkedIn = linkedInPostingUrl(item.url);
    let selectWhenFilled = selectOnlyWithDescriptions && !description.value.trim();
    if (selectWhenFilled) checked.checked = false;
    const terms = node("div", null, "workspace-fields");
    const caption = linkedIn || compact ? node("small") : null;
    if (caption) {
      card.append(caption);
      company.oninput = terms.oninput = updateCaption;
    }
    if (linkedIn) card.append(linkedInViewer({invoke, lang, input: () => linkedInPostingUrl(url.value)}));
    appendHimalayasLink(card, {url: item.url, lang, invoke});
    const requirements = node("div", null, "intake-requirements");
    detail.append(terms, requirements);
    const baseline = {...item.metadata};
    if (baseline.salaryNet == null && baseline.salary == null && baseline.salaryMin == null) baseline.salaryBasisUnknown = true;
    let readTerms, readRequirements, baseTerms, undoAnalysis;
    function updateCaption() {
      if (!caption) return;
      caption.textContent = [company.value.trim(), readTerms().location, item.publishedAt].filter(Boolean).join(" · ");
      caption.hidden = !caption.textContent;
    }
    function editTerms(metadata, conditions) {
      terms.replaceChildren();
      requirements.replaceChildren();
      readTerms = editVacancyTerms(terms, metadata, lang);
      updateCaption();
      const fields = node("div", null, "workspace-fields");
      requirements.append(fields);
      readRequirements = editRequirements(fields, requirements, conditions, lang);
    }
    editTerms(baseline, {});
    baseTerms = readTerms();

    const skills = field(compact ? detail : card, tr("Обязательные навыки через запятую", "Required skills, comma-separated"));
    skills.value = item.skills.join(", ");
    if (compact) {
      const skillSummary = node("small", null, "feed-skills");
      skills.oninput = () => {
        skillSummary.textContent = skills.value;
        skillSummary.hidden = !skills.value.trim();
      };
      skills.oninput();
      card.append(skillSummary);
    }
    const analysis = field(card, text(lang, "vacancyAnalysis"), "textarea");
    analysis.rows = 5;
    analysis.maxLength = 4000;
    analysis.parentElement.hidden = true;
    const aiState = node("p", null, "intake-ai-state");
    const state = node("p");
    card.append(detail, aiState, state);
    cards.append(card);
    const entry = {checked,title,company,url,description,skills,state,card,analysis,aiState,
      linkedIn,originalUrl:item.url,done:false,analyzed:false};
    const descriptionActions = linkedIn && !description.value.trim() ? node("div", null, "actions") : null;
    if (descriptionActions) {
      const feedback = node("p");
      feedback.setAttribute("role", "status");
      card.append(descriptionActions, feedback);
      descriptionActions.append(node("small", fromAccount || accountScheduleId != null
        ? tr("Загрузите описание через подключённый аккаунт LinkedIn или вставьте его вручную.",
          "Load the description with your connected LinkedIn account or paste it manually.")
        : tr("Описание не загружено. Скопируйте ссылку, откройте её в браузере и вставьте текст вакансии.",
          "The description hasn’t loaded. Copy the link, open it in your browser, and paste the vacancy text.")));
      button(descriptionActions, tr("Скопировать ссылку LinkedIn", "Copy LinkedIn link"), async () => {
        try {
          await navigator.clipboard.writeText(linkedIn);
          if (isCurrent()) feedback.textContent = tr("Ссылка скопирована.", "Link copied.");
        } catch {
          if (!isCurrent()) return;
          if (linkedInPostingUrl(url.value) !== linkedIn) {
            feedback.textContent = tr(`Скопируйте исходную ссылку ${linkedIn}`, `Copy the original link ${linkedIn}`);
            return;
          }
          detail.open = true;
          url.focus();
          url.select?.();
          feedback.textContent = tr("Скопируйте выделенную ссылку.", "Copy the selected link.");
        }
      });
      button(descriptionActions, tr("Вставить описание", "Paste description"), () => {
        detail.open = true;
        description.focus();
      });
      const load = button(descriptionActions, tr("Загрузить описание", "Load description"), () => loadDescriptions(entry));
      url.oninput = () => {
        load.disabled = url.value.trim() !== entry.originalUrl;
        updateReviewControls();
      };
      checked.onchange = updateReviewControls;
      entry.loadDescription = async open => {
        feedback.textContent = tr("Загружаем описание…", "Loading description…");
        try {
          const result = accountScheduleId != null
            ? await invoke("linkedin_search_description", {id: accountScheduleId, url: linkedIn})
            : fromAccount
              ? await loadLinkedInJobs(invoke, lang, {input: linkedIn, limit: 1, recommendations: false})
              : await invoke("linkedin_vacancies", {input: linkedIn, limit: 1});
          if (!isCurrent() || !needsDescription(entry)) {
            feedback.textContent = "";
            return false;
          }
          const posting = result.rows.find(row => row.url === linkedIn && row.description.trim());
          if (!posting) {
            throw new Error(result.message ||
              tr("Описание недоступно. Его можно вставить вручную.", "The description is unavailable. You can paste it manually."));
          }
          if (!company.value.trim()) company.value = posting.company;
          skills.value = mergeSkills(readSkills(skills.value), posting.skills).join(", ");
          skills.oninput?.();
          const conditions = readRequirements();
          if (posting.publishedAt) item.publishedAt = posting.publishedAt;
          editTerms(suggestedTerms(readTerms(), posting.metadata ?? {}), conditions);
          description.value = posting.description;
          description.oninput();
          if (open) detail.open = true;
          feedback.textContent = "";
          return true;
        } catch (cause) {
          if (isCurrent()) feedback.textContent = errorText(cause, lang);
          throw cause;
        }
      };
    }
    title.oninput = () => { name.textContent = title.value; };
    description.oninput = () => {
      if (selectWhenFilled && description.value.trim()) {
        checked.checked = true;
        selectWhenFilled = false;
      }
      if (descriptionActions) descriptionActions.hidden = Boolean(description.value.trim());
      if (undoAnalysis) {
        undoAnalysis();
        undoAnalysis = null;
        analysis.value = "";
        analysis.parentElement.hidden = true;
        aiState.textContent = tr("Описание изменилось. Можно запустить анализ снова.", "The description changed. You can run analysis again.");
      }
      updateReviewControls();
    };
    entry.read = () => {
      for (const control of detail.querySelectorAll?.("input, select") ?? []) {
        if (control.validity.valid) continue;
        detail.open = true;
        control.reportValidity();
        throw new Error(tr("Проверьте заполненные поля.", "Check the fields you entered."));
      }
      const metadata = {...item.metadata};
      const edited = readTerms();
      for (const [key, value] of Object.entries(edited)) {
        const changed = key === "remoteScope" ? JSON.stringify(value) !== JSON.stringify(baseTerms[key])
          : (value ?? null) !== (baseTerms[key] ?? null);
        if (changed) metadata[key] = value;
      }
      if (baseTerms.salaryBasisUnknown && !edited.salaryBasisUnknown) metadata.salaryBasisUnknown = false;
      if (edited.salaryBasisUnknown && (edited.salary != null || edited.salaryMin != null)) metadata.salaryBasisUnknown = true;
      const conditions = readRequirements();
      const reviewed = {title:title.value, company:company.value, url:url.value,
        description:description.value, skills:readSkills(skills.value)};
      const sourceEdited = reviewed.title !== item.title || reviewed.company !== item.company ||
        reviewed.url !== item.url || reviewed.description !== item.description ||
        reviewed.skills.join(", ") !== item.skills.join(", ");
      return {item: {...reviewed, ...(item.publishedAt && {publishedAt:item.publishedAt}), ...(Object.keys(metadata).length && {metadata})},
      ...((dismissScheduled || sourceEdited || entry.analyzed) && {original:item}),
      ...(analysis.value.trim() && {analysis:analysis.value.trim()}),
      ...(conditions.months != null || conditions.seniority || conditions.languages.length ? {conditions} : {})};
    };
    entry.apply = (result, known, conditions) => {
      const previousTitle = title.value, previousCompany = company.value;
      const previousSkills = readSkills(skills.value);
      if (result.title && (!title.value.trim() || (refineTitle && title.value === item.title))) title.value = result.title;
      if (result.company && !company.value.trim()) company.value = result.company;
      title.oninput();
      const mergedSkills = mergeSkills(previousSkills, result.skills ?? []);
      skills.value = mergedSkills.join(", ");
      skills.oninput?.();
      const suggestions = result.conditions ?? {};
      editTerms(suggestedTerms(known, result.metadata ?? {}), {
        months: conditions.months ?? suggestions.months,
        seniority: conditions.seniority || suggestions.seniority,
        languages: conditions.languages.length ? conditions.languages : suggestions.languages,
      });
      const appliedTitle = title.value, appliedCompany = company.value;
      const addedSkills = new Set(mergedSkills.filter(skill => !previousSkills.includes(skill)));
      const appliedTerms = readTerms(), appliedRequirements = readRequirements();
      undoAnalysis = () => {
        if (title.value === appliedTitle) title.value = previousTitle;
        if (company.value === appliedCompany) company.value = previousCompany;
        title.oninput();
        skills.value = readSkills(skills.value).filter(skill => !addedSkills.has(skill)).join(", ");
        skills.oninput?.();
        const currentTerms = readTerms();
        const terms = revertSuggestions(currentTerms, known, appliedTerms);
        const payKeys = ["salaryMin", "salary", "currency", "period", "salaryNet", "salaryBasisUnknown"];
        if (payKeys.some(key => currentTerms[key] !== appliedTerms[key])) {
          for (const key of payKeys) terms[key] = currentTerms[key];
        }
        editTerms(terms, revertSuggestions(readRequirements(false), conditions, appliedRequirements));
      };
      analysis.value = result.analysis;
      analysis.parentElement.hidden = false;
      entry.analyzed = true;
      if (rows.length === 1) detail.open = true;
    };
    entry.readTerms = () => readTerms();
    entry.readRequirements = () => readRequirements();
    return entry;
  });
  const selectAll = checked => {
    entries.forEach(e => { if (!e.done) e.checked.checked = checked; });
    updateReviewControls();
  };
  button(controls, tr("Выбрать все", "Select all"), () => selectAll(true));
  button(controls, tr("Снять выбор", "Clear selection"), () => selectAll(false));
  const common = field(controls, tr("Общий навык для выбранных", "Shared skill for selected vacancies"));
  button(controls, tr("Добавить навык", "Add skill"), () => {
    const name = common.value.trim();
    if (!name) return;
    for (const entry of entries.filter(e => e.checked.checked && !e.done)) {
      entry.skills.value = mergeSkills(readSkills(entry.skills.value), [name]).join(", ");
      entry.skills.oninput?.();
    }
    common.value = "";
  });
  let saving = false, running = false, stopRequested = false;
  function markDone(entry, label) {
    entry.state.textContent = label;
    entry.checked.checked = false;
    entry.checked.disabled = entry.done = true;
    entry.card.inert = true;
  }
  const reviewActions = node("div", null, "actions");
  const batch = entries.filter(entry => entry.loadDescription).length > 1;
  const loadSelected = button(reviewActions, tr("Загрузить описания выбранных", "Load selected descriptions"), () => loadDescriptions());
  const hint = node("small", accountScheduleId != null
    ? tr("Описания загрузятся через аккаунт LinkedIn в фоне без окна браузера.",
      "Descriptions will load with your LinkedIn account in the background without opening a browser window.")
    : fromAccount
      ? tr("Для каждой выбранной вакансии без описания откроется окно Chromium.",
        "Chromium will open for each selected job with a missing description.")
      : tr("Отметьте вакансии LinkedIn без описания. Между запросами проходит не меньше минуты.",
        "Select LinkedIn jobs with missing descriptions. Requests are at least a minute apart."));
  reviewActions.append(hint);
  if (compact && options) reviewActions.append(node("small", analysisHint(options, tr)));
  const analyze = button(reviewActions, tr("Анализировать выбранные", "Analyze selected"), () => runAnalysis());
  const stop = button(progressBar, tr("Остановить после текущей", "Stop after this vacancy"), () => {
    stopRequested = true;
    stop.disabled = true;
    progress.textContent += tr(" · остановимся после текущей вакансии", " · stopping after this vacancy");
  });
  stop.hidden = true;
  panel.append(progressBar);
  if (compact) {
    const extra = node("details", null, "feed-batch");
    extra.append(node("summary", tr("Действия с выбранными", "Selection tools")), controls, reviewActions);
    heading.append(extra);
  } else panel.append(controls, reviewActions);
  panel.append(cards);
  const canAnalyze = entry => !entry.done && !entry.analysis.value && (!entry.linkedIn || entry.description.value.trim());
  function needsDescription(entry) {
    return entry.loadDescription && !entry.done && !entry.description.value.trim() && entry.url.value.trim() === entry.originalUrl;
  }
  function updateReviewControls() {
    loadSelected.hidden = hint.hidden = !batch || running || !entries.some(needsDescription);
    loadSelected.disabled = !entries.some(entry => entry.checked.checked && needsDescription(entry));
    analyze.hidden = !options || running || !entries.some(canAnalyze);
    if (compact) {
      const count = entries.filter(entry => entry.checked.checked && !entry.done).length;
      selectedCount.textContent = " · " + count;
      save.disabled = !count;
    }
  }
  function setRunning(value, canStop = false) {
    running = value;
    stopRequested = stop.disabled = false;
    stop.hidden = !canStop;
    setBusy(value);
    controls.inert = cards.inert = decisions.inert = value;
    updateReviewControls();
  }
  async function loadDescriptions(single) {
    if (saving || running || !isCurrent()) return;
    const selected = (single ? [single] : entries.filter(entry => entry.checked.checked)).filter(needsDescription);
    if (!selected.length) return;
    setRunning(true, selected.length > 1);
    let completed = 0;
    try {
      for (const [index, entry] of selected.entries()) {
        if (stopRequested || !isCurrent()) break;
        if (!needsDescription(entry)) continue;
        const message = fromAccount ? linkedInImportStatus(lang) : tr("Загружаем описания LinkedIn", "Loading LinkedIn descriptions");
        progress.textContent = message + ` · ${index + 1}/${selected.length}`;
        if (await entry.loadDescription(Boolean(single))) completed++;
      }
      if (isCurrent()) {
        progress.textContent = tr("Загружено описаний", "Descriptions loaded") + ` · ${completed}/${selected.length}` +
          (stopRequested ? tr(" · остановлено", " · stopped") : "");
      }
    } catch (cause) {
      if (isCurrent()) progress.textContent = tr("Загрузка остановлена", "Loading stopped") +
        ` · ${completed}/${selected.length} · ${errorText(cause, lang)}`;
    } finally {
      setRunning(false);
    }
  }
  async function runAnalysis() {
    if (!options || saving || running || !isCurrent()) return;
    const selected = entries.filter(entry => entry.checked.checked && canAnalyze(entry));
    if (!selected.length) return;
    setRunning(true, selected.length > 1);
    progressBar.setAttribute("data-analyzing", "");
    if (analysisWait) analysisWait.hidden = false;
    let completed = 0, failed = 0;
    try {
      for (const [index, entry] of selected.entries()) {
        if (!isCurrent() || stopRequested) break;
        const title = entry.title.value.trim();
        const caption = title.length > 80 ? title.slice(0, 79) + "…" : title;
        progress.textContent = selected.length === 1
          ? tr("ИИ анализирует вакансию…", "AI is analyzing the vacancy…")
          : tr(`ИИ анализирует вакансию ${index + 1} из ${selected.length}`,
            `AI is analyzing vacancy ${index + 1} of ${selected.length}`) + (caption ? " · " + caption : "");
        if (!index && !compact) progressBar.scrollIntoView?.({block:"nearest"});
        entry.card.setAttribute("aria-busy", "true");
        entry.aiState.textContent = "";
        try {
          const metadata = entry.readTerms();
          const conditions = entry.readRequirements();
          const {title, company, description, skills} = entry;
          const result = await invoke("ai_analyze_vacancy", {...options, language:lang,
            posting:{title:title.value, company:company.value, description:description.value,
              skills:readSkills(skills.value)}});
          if (!isCurrent()) return;
          entry.apply(result, metadata, conditions);
          completed++;
        } catch (cause) {
          if (!isCurrent()) return;
          entry.aiState.textContent = errorText(cause, lang);
          failed++;
          break;
        } finally {
          entry.card.removeAttribute("aria-busy");
        }
      }
      if (isCurrent()) {
        progress.textContent = tr("Проанализировано", "Analyzed") + ` · ${completed}/${selected.length}` +
          (failed ? tr(" · анализ прерван. Можно повторить или сохранить черновики.", " · analysis stopped. Retry or save the drafts.")
            : stopRequested ? tr(" · остановлено", " · stopped") : "");
      }
    } finally {
      if (!isCurrent()) progress.textContent = "";
      progressBar.removeAttribute("data-analyzing");
      if (analysisWait) analysisWait.hidden = true;
      setRunning(false);
    }
  }
  const decisions = node("div", null, "actions import-decisions");
  panel.append(decisions);
  const save = button(decisions, tr("Сохранить выбранные", "Save selected"), async () => {
    if (saving || running) return;
    const selected = entries.filter(e => e.checked.checked && !e.done);
    if (!selected.length) { notify(tr("Выберите вакансии для сохранения.", "Select vacancies to save.")); return; }
    const missing = selected.find(e => !e.title.value.trim());
    if (missing) {
      missing.title.closest("details").open = true;
      missing.title.focus();
      notify(tr("Укажите название для каждой выбранной вакансии.",
        "Enter a title for each selected vacancy."));
      return;
    }
    const pending = [];
    for (const entry of selected) {
      try { pending.push([entry, entry.read()]); }
      catch (cause) { entry.state.textContent = errorText(cause, lang); return; }
    }
    saving = true;
    setBusy(true);
    panel.inert = true;
    let added = 0, existing = 0, updated = 0, failed = 0;
    const acknowledged = [];
    try {
      for (const [entry, payload] of pending) {
        if (!isCurrent()) break;
        try {
          const result = await invoke("save_intake", payload);
          if (result.descriptionUpdated) {
            updated++;
            markDone(entry, tr("Описание обновлено", "Description updated"));
          } else if (result.existing) {
            existing++;
            markDone(entry, tr("Уже в коллекции", "Already in collection"));
          } else {
            added++;
            markDone(entry, tr("Сохранено", "Saved"));
          }
          if (dismissScheduled) acknowledged.push(entry.originalUrl);
        } catch (cause) {
          entry.state.textContent = errorText(cause,lang);
          failed++;
        }
      }
      if (added || existing || updated) {
        try {
          if (acknowledged.length) await dismissScheduled(acknowledged);
        } finally {
          await refresh();
        }
      }
      if (isCurrent()) notify(tr("Добавлено", "Added") + " · " + added + ", " + tr("уже было", "already present") + " · " + existing +
        (updated ? ", " + tr("описаний обновлено", "descriptions updated") + " · " + updated : "") +
        ", " + tr("ошибок", "failed") + " · " + failed);
      save.disabled = entries.every(e => e.done);
    } catch (cause) { if (isCurrent()) notify(errorText(cause,lang)); }
    finally { saving = false; setBusy(false); panel.inert = false; updateReviewControls(); }
  }, "primary");
  const selectedCount = node("span");
  if (compact) {
    save.append(selectedCount);
    for (const entry of entries) entry.checked.onchange = updateReviewControls;
  }
  if (dismissScheduled) {
    button(decisions, tr("Пропустить выбранные", "Dismiss selected"), async () => {
      if (saving || running || !isCurrent()) return;
      const selected = entries.filter(entry => entry.checked.checked && !entry.done);
      if (!selected.length) {
        notify(tr("Выберите вакансии, которые хотите пропустить.", "Select the vacancies you want to dismiss."));
        return;
      }
      saving = true;
      setBusy(true);
      panel.inert = true;
      try {
        const urls = selected.map(entry => entry.originalUrl);
        await dismissScheduled(urls);
        if (!isCurrent()) return;
        for (const entry of selected) markDone(entry, tr("Пропущено", "Dismissed"));
        await refresh();
        notify(tr("Пропущено", "Dismissed") + ` · ${selected.length}`);
        save.disabled = entries.every(entry => entry.done);
      } catch (cause) {
        if (isCurrent()) notify(errorText(cause, lang));
      } finally {
        saving = false;
        setBusy(false);
        panel.inert = false;
        updateReviewControls();
      }
    });
  }
  updateReviewControls();
  return autoAnalyze ? runAnalysis() : undefined;
}

async function linkedInInbox(invoke, id) {
  const entries = await invoke("linkedin_search_inbox", {id});
  // Mode belongs to the source. Never save it as part of the original posting.
  const account = entries.some(row => ["account", "recommendations"].includes(row.linkedinMode));
  return {rows: entries.map(({linkedinMode, ...row}) => row), accountScheduleId: account ? id : undefined};
}

export async function renderLinkedInInbox({content, toolbar, lang, invoke, back, isCurrent, refresh, aiPreferences}, id) {
  const tr = (ru, en) => lang === "en" ? en : ru;
  toolbar.replaceChildren(node("h1", tr("Очередь LinkedIn", "LinkedIn queue")));
  const backButton = button(toolbar, tr("К поиску по расписанию", "Back to scheduled search"), back, "section-back");
  const status = node("p", null, "import-status");
  status.setAttribute("role", "status");
  const panel = node("section", null, "workspace-form intake-review");
  content.replaceChildren(status, panel);
  const notify = message => { status.textContent = message; };
  notify(tr("Загружаем вакансии…", "Loading vacancies…"));
  try {
    const {rows, accountScheduleId} = await linkedInInbox(invoke, id);
    if (!isCurrent()) return;
    notify("");
    review(rows, panel, {
      tr, lang, invoke, isCurrent, refresh, accountScheduleId, options: vacancyAnalysisOptions(aiPreferences),
      setBusy: busy => { backButton.disabled = busy; },
      dismissScheduled: urls => invoke("dismiss_linkedin_posts", {id, urls}),
      selectOnlyWithDescriptions: true,
    }, notify);
  } catch (cause) {
    if (isCurrent()) notify(errorText(cause, lang));
  }
}

function analysisHint(options, tr) {
  return !options ? tr("Подключите провайдера в настройках, чтобы извлекать условия из объявления.",
    "Connect a provider in Settings to extract requirements from the posting.")
    : options.provider === "ollama" ? tr("Текст объявления обрабатывает локальная модель Ollama.",
      "The local Ollama model processes the posting text.")
      : tr(`Текст объявления отправляется в ${providerNames[options.provider]}.`,
        `The posting text is sent to ${providerNames[options.provider]}.`);
}

const savedKey = "careerassist.publicFeeds";
function readFeeds() {
  try {
    const data = JSON.parse(localStorage.getItem(savedKey) || "[]");
    return Array.isArray(data) ? data.filter(s => typeof s?.name === "string" && typeof s.url === "string") : [];
  } catch { return []; }
}

const feedUrls = {
  wwr: "https://weworkremotely.com/remote-jobs.rss",
  "himalayas-rss": "https://himalayas.app/jobs/rss",
};

function feedAddresses(input, tr) {
  const invalid = tr("Укажите от 1 до 10 публичных HTTPS-ссылок.", "Enter 1 to 10 public HTTPS URLs.");
  const urls = new Set();
  for (const line of input.split(/\r?\n/)) {
    if (!line.trim()) continue;
    let url;
    try { url = new URL(line.trim()); } catch { throw new Error(invalid); }
    if (url.protocol !== "https:" || url.username || url.password) throw new Error(invalid);
    urls.add(url.href);
  }
  if (!urls.size || urls.size > 10) throw new Error(invalid);
  return [...urls];
}

function customFeedFields(form, tr, lang, notify, reset) {
  const input = field(form, tr("Ссылки на ленты или страницы вакансий", "Feed or vacancy page URLs"), "textarea");
  input.rows = 3;
  input.required = true;
  input.placeholder = "https://example.org/jobs.xml";
  input.oninput = reset;
  input.parentElement.append(node("small", tr("До 10 публичных HTTPS-ссылок на RSS, Atom или JobPosting, по одной на строку.",
    "Up to 10 public HTTPS URLs for RSS, Atom or JobPosting, one per line."), "directory-note"));
  const pair = node("div", null, "directory-pair feed-remember");
  const name = field(pair, tr("Название ленты", "Feed name"));
  name.placeholder = tr("Моя лента", "My feed");
  const saved = node("section", null, "feed-saved");
  function showSaved(feeds) {
    saved.hidden = !feeds.length;
    saved.replaceChildren(node("h3", tr("Мои ленты", "My feeds")));
    for (const feed of feeds) {
      const row = node("div");
      const pick = button(row, feed.name, () => {
        input.value = feed.url;
        name.value = feed.name;
        reset();
        input.focus();
      }, "directory-minor");
      pick.title = feed.url;
      const remove = button(row, tr("Удалить", "Remove"), () => {
        save(readFeeds().filter(item => item.url !== feed.url), tr("Лента удалена из списка.", "Feed removed from list."));
      }, "directory-minor");
      remove.setAttribute("aria-label", tr("Удалить ленту ", "Remove feed ") + feed.name);
      saved.append(row);
    }
  }
  function save(feeds, message) {
    try {
      localStorage.setItem(savedKey, JSON.stringify(feeds));
      showSaved(feeds);
      notify(message);
    } catch (cause) { notify(errorText(cause, lang), true); }
  }
  button(pair, tr("Запомнить ленту", "Save feed"), () => {
    try {
      const addresses = feedAddresses(input.value, tr);
      if (addresses.length !== 1 || !name.value.trim()) {
        throw new Error(tr("Чтобы запомнить ленту, укажите одну ссылку и название.", "Enter a single URL and a name to save a feed."));
      }
      const url = addresses[0];
      save([{name: name.value.trim(), url}, ...readFeeds().filter(feed => feed.url !== url)],
        tr("Лента сохранена.", "Feed saved."));
    } catch (cause) { notify(errorText(cause, lang), true); }
  });
  form.append(pair, saved);
  showSaved(readFeeds());
  return input;
}

async function loadFeeds(addresses, filter, limit, {invoke, isCurrent, lang, tr}) {
  const rows = [], failures = [], seen = new Set();
  for (const [index, input] of addresses.entries()) {
    if (!isCurrent() || rows.length >= limit) break;
    try {
      const batch = await invoke("board_vacancies", {provider: "custom", input, filter, limit});
      for (const row of batch) {
        if (row.url && seen.has(row.url)) continue;
        if (row.url) seen.add(row.url);
        rows.push(row);
        if (rows.length === limit) break;
      }
    } catch (cause) { failures.push("#" + (index + 1) + " · " + errorText(cause, lang)); }
  }
  const message = failures.length ? tr("Ошибки источников", "Source errors") + " · " + failures.join(" · ") : "";
  if (message && !rows.length) throw new Error(message);
  return {rows, message};
}

export function createFeedPanel({provider, lang, invoke, isCurrent, refresh, aiPreferences, setBusy}) {
  const tr = (ru, en) => lang === "en" ? en : ru;
  const form = node("form", null, "workspace-form directory-form feed-form");
  const preview = node("section", null, "card workspace-form intake-review feed-preview");
  preview.hidden = true;
  const status = node("p", null, "directory-note");
  status.setAttribute("role", "status");
  function notify(message, error = false) {
    status.textContent = message;
    status.className = error ? "workspace-error" : "directory-note";
    status.hidden = !message;
  }
  let generation = 0, busy = false;
  function lock(value) {
    if (busy === value) return;
    busy = form.inert = value;
    setBusy?.(value);
  }
  function reset() {
    ++generation;
    preview.replaceChildren();
    preview.hidden = true;
    notify("");
  }
  const input = provider === "custom" ? customFeedFields(form, tr, lang, notify, reset) : null;
  if (!input) {
    const address = node("div", tr("Адрес ленты", "Feed URL"), "feed-address");
    address.append(node("small", feedUrls[provider], "directory-note"));
    form.append(address);
  }
  const filter = field(form, tr("Слова в названии (необязательно)", "Words in the title (optional)"));
  filter.placeholder = tr("Например, Backend", "For example, Backend");
  const limit = field(form, tr("Максимум вакансий", "Maximum vacancies"));
  Object.assign(limit, {type: "number", min: 1, max: 100, value: 20, required: true});
  limit.oninput = filter.oninput = reset;
  const options = vacancyAnalysisOptions(aiPreferences);
  const enabled = node("input");
  enabled.type = "checkbox";
  enabled.checked = false;
  enabled.disabled = !options;
  const toggle = node("label", null, "directory-toggle");
  toggle.append(enabled, node("span", tr("Разобрать вакансии с ИИ", "Analyze vacancies with AI")));
  const hint = node("small", analysisHint(options, tr), "feed-analysis-hint");
  enabled.onchange = () => { hint.hidden = Boolean(options) && !enabled.checked; };
  enabled.onchange();
  const submit = node("button", tr("Показать вакансии", "Show vacancies"), "primary");
  submit.type = "submit";
  submit.prepend(directoryIcon("box"));
  form.append(toggle, hint, submit, status);
  notify("");
  form.onsubmit = async event => {
    event.preventDefault();
    if (busy || !isCurrent()) return;
    reset();
    const serial = generation;
    const current = () => isCurrent() && serial === generation;
    try {
      const addresses = input ? feedAddresses(input.value, tr) : [feedUrls[provider]];
      lock(true);
      notify(tr("Загружаем вакансии…", "Loading vacancies…"));
      const {rows, message} = await loadFeeds(addresses, filter.value.trim(), Number(limit.value),
        {invoke, isCurrent: current, lang, tr});
      if (!current()) return;
      notify(message, Boolean(message));
      const rendered = review(rows, preview, {tr, lang, invoke, isCurrent: current, refresh, setBusy: lock,
        options, autoAnalyze: enabled.checked, compact: true}, notify);
      preview.hidden = false;
      preview.scrollIntoView?.({block: "nearest"});
      await rendered;
    } catch (cause) {
      if (current()) notify(errorText(cause, lang), true);
    } finally { lock(false); }
  };
  return {form, preview};
}

export function renderIntake({content,toolbar,lang,invoke,back,isCurrent,refresh,aiPreferences,view,
  backLabel, initialProvider, initialUrl, enableAnalysisByDefault = true}) {
  const tr = (ru,en) => lang === "en" ? en : ru;
  const manual = view === "manual";
  toolbar.replaceChildren(node("h1", tr("Добавление вакансий", "Add vacancies")));
  button(toolbar, backLabel ?? tr("К вакансиям","Back to vacancies"), back, "section-back");
  const form = node("form",null,"card workspace-form intake-form");
  const source = node("div", null, "intake-source");
  const sourceLabel = tr("Источник", "Source");
  const provider = field(source, sourceLabel, "select");
  setSelectOptions(provider, Object.entries(providers).map(([id, names]) => [id, tr(...names)]),
    {label: sourceLabel, lang, value: initialProvider});
  const config = node("section",null,"intake-config");
  const action = node("button",null,"primary");
  action.type = "submit";
  const options = vacancyAnalysisOptions(aiPreferences);
  const ai = node("label", null, "intake-choice");
  const enabled = node("input");
  enabled.type = "checkbox";
  enabled.checked = Boolean(options) && enableAnalysisByDefault;
  enabled.disabled = !options;
  const aiLabel = node("span");
  ai.append(enabled, aiLabel);
  const sourceOptions = node("div", null, "intake-analysis-options");
  sourceOptions.append(ai, node("small", analysisHint(options, tr)));
  source.append(sourceOptions);
  const editor = node("div", null, "intake-input");
  const actions = node("div", null, "actions import-decisions");
  const analysisWait = node("span", tr("После анализа ИИ можно будет изменить и сохранить данные.", "You can edit and save the details after AI analysis."), "intake-analysis-wait");
  analysisWait.hidden = true;
  actions.append(action, analysisWait);
  editor.append(config, actions);
  form.append(source, editor);
  const status = node("p", null, "import-status");
  status.setAttribute("role","status");
  const panel = node("section",null,"workspace-form intake-review");
  const schedules = node("div");
  content.replaceChildren(form,status,schedules,panel);
  const notify = message => { status.textContent = message; };
  let generation = 0, busy = false, load, reloadSchedules, pasteFallback;
  function setBusy(value) { busy = form.inert = schedules.inert = value; }
  function resetPreview() { ++generation; panel.replaceChildren(); notify(""); }
  function offerPaste(summary, label, readSource) {
    pasteFallback = node("details");
    pasteFallback.append(node("summary", summary));
    const body = node("div", null, "intake-config");
    pasteFallback.append(body);
    body.append(node("small", tr("Укажите выше ссылку на одну вакансию. Откройте её в браузере, разверните описание и скопируйте его вместе с названием.",
      "Enter the link to one vacancy above. Open it in your browser, expand the description, and copy it with the title.")));
    const input = field(body, label, "textarea");
    input.rows = 5;
    input.placeholder = tr("Инженер данных\nКомпания: Пример\nПолное описание…", "Data engineer\nCompany: Example\nFull description…");
    button(body, tr("Разобрать вставленный текст", "Preview pasted vacancy"), () =>
      preview(() => parseVacancies(input.value, {source: readSource()}), {refineTitle: true}));
    config.append(pasteFallback);
  }
  function showSchedules(id, readSearch) {
    const linkedIn = id === "linkedin";
    reloadSchedules = renderVacancySearches({
      host: schedules, lang, invoke, errorMessage: cause => errorText(cause, lang),
      provider: id, sourceName: tr(...providers[id]), isCurrent: () => isCurrent() && provider.value === id,
      readSearch,
      openInbox: searchId => preview(
        () => linkedIn ? linkedInInbox(invoke, searchId) : invoke("vacancy_search_inbox", {id: searchId}),
        {dismissScheduled: urls => invoke(linkedIn ? "dismiss_linkedin_posts" : "dismiss_vacancy_search_posts", {id: searchId, urls})},
      ),
    });
  }
  function configure() {
    resetPreview();
    config.replaceChildren();
    schedules.replaceChildren();
    reloadSchedules = undefined;
    pasteFallback = undefined;
    action.textContent = tr("Загрузить предпросмотр","Load preview");
    const run = (cmd,args) => invoke(cmd,args);
    const id = provider.value;
    aiLabel.textContent = id === "linkedin"
      ? tr("Анализировать с ИИ публичные вакансии и вставленный текст", "Analyze public jobs and pasted text with AI")
      : tr("Анализировать вакансии с ИИ", "Analyze vacancies with AI");
    if (id === "paste") {
      const input = field(config,tr("Текст вакансий или CSV JobSpy","Vacancy text or JobSpy CSV"),"textarea");
      input.rows = 7;
      input.placeholder = tr("Инженер данных\nКомпания: Пример\nНавыки: SQL, Rust","Data engineer\nCompany: Example\nSkills: SQL, Rust");
      config.append(node("small",tr("Несколько текстов разделите строкой --- . Можно вставить до 100 вакансий или выбрать CSV-файл.",
        "Separate postings with a line containing --- . Paste up to 100 vacancies or choose a CSV file.")));
      const file = field(config,tr("Файл CSV","CSV file"));
      file.type = "file"; file.accept = ".csv,text/csv";
      file.onchange = async () => {
        resetPreview();
        const serial = generation, selected = file.files[0];
        if (!selected) return;
        action.disabled = true;
        input.value = "";
        try {
          if (selected.size > 1024*1024) throw new Error(tr("Размер файла превышает 1 МиБ.","The file exceeds 1 MiB."));
          const text = await selected.text();
          if (serial === generation && isCurrent()) input.value = text;
        } catch (err) { if (serial === generation) notify(errorText(err,lang)); }
        finally { if (serial === generation) action.disabled = false; }
      };
      action.textContent = tr("Разобрать текст","Parse text");
      load = () => parseVacancies(input.value);
      return;
    }
    if (id === "company" || (manual && id !== "linkedin" && id !== "himalayas")) {
      const input = field(config, tr("Ссылка на одну вакансию", "Link to a single vacancy"));
      input.type = "url";
      if (initialUrl && id === initialProvider) input.value = initialUrl;
      input.required = true;
      input.maxLength = 4096;
      action.textContent = tr("Загрузить вакансию", "Load vacancy");
      if (id === "company") {
        input.placeholder = "https://example.org/jobs/backend";
        config.append(node("small", tr("Вставьте публичную HTTPS-ссылку на вакансию на сайте компании.",
          "Paste a public HTTPS link to a vacancy on the company website.")));
        const readSource = () => {
          const address = input.value.trim();
          const invalid = tr("Укажите публичную HTTPS-ссылку на вакансию без данных входа.",
            "Enter a public HTTPS vacancy URL without credentials.");
          let url;
          try { url = new URL(address); } catch { throw new Error(invalid); }
          if (!/^https:\/\//i.test(address) || /[\s\\]/u.test(address) || address.length > 4096 ||
              url.username || url.password || url.port || !url.hostname.includes(".") ||
              url.hostname.endsWith(".") || /^[\d.]+$/.test(url.hostname)) throw new Error(invalid);
          return address;
        };
        offerPaste(tr("Вставить текст вакансии", "Paste vacancy text"), tr("Текст вакансии", "Vacancy text"), readSource);
        load = async () => [await run("company_vacancy", {input: readSource()})];
        return;
      }
      load = () => {
        const address = input.value.trim();
        const invalid = tr("Вставьте HTTPS-ссылку на отдельную вакансию выбранного источника.",
          "Paste an HTTPS link to an individual vacancy from the selected source.");
        let url;
        try { url = new URL(address); } catch { throw new Error(invalid); }
        if (url.protocol !== "https:" || !postingPaths[id].test(url.pathname)) throw new Error(invalid);
        if (id === "telegram") return run("telegram_vacancies", {input: url.origin + url.pathname});
        if (id === "hh") return run("headhunter_vacancies", {input: address, limit: 1});
        if (catalogExamples[id]) {
          return run("job_board_vacancies", {provider: id, input: address, limit: 1});
        }
        return run("board_vacancies", {provider: id, input: address, filter: "", limit: 1});
      };
      return;
    }
    const hints = {
      hh: ["Rust",tr("Ключевые слова или ссылка hh.ru на поиск или вакансию","Keywords or an hh.ru search or vacancy URL")],
      telegram: ["https://t.me/s/channel",tr("Публичный канал или ссылка на пост","Public channel or post URL")],
      linkedin: ["https://www.linkedin.com/jobs/view/…",tr("Запрос, ссылка на вакансию или поиск LinkedIn","Keywords or a LinkedIn posting or search URL")],
      geekjob: [catalogExamples.geekjob,tr("Ключевые слова или ссылка GeekJob","Keywords or GeekJob URL")],
      getmatch: [catalogExamples.getmatch,tr("Ключевые слова или ссылка getmatch","Keywords or getmatch URL")],
      talanto: [catalogExamples.talanto,tr("Ключевые слова или ссылка Talanto","Keywords or Talanto URL")],
      himalayas: [catalogExamples.himalayas,tr("Ключевые слова или ссылка Himalayas","Keywords or Himalayas URL")],
      greenhouse: [companyBoardExamples.greenhouse,tr("Страница компании или вакансии Greenhouse","Greenhouse board or job URL")],
      lever: [companyBoardExamples.lever,tr("Страница компании или вакансии Lever","Lever board or posting URL")],
      ashby: [companyBoardExamples.ashby,tr("Страница компании или вакансии Ashby","Ashby board or posting URL")],
    };
    const input = field(config,hints[id][1]);
    const catalog = Boolean(catalogExamples[id]);
    input.placeholder = hints[id][0]; input.required = !catalog;
    if (id === "telegram") {
      config.append(node("small",tr("Канал возвращает последние доступные текстовые посты. Выберите среди них вакансии.",
        "A channel returns its latest public text posts. Select the ones that are vacancies.")));
      const filter = field(config,tr("Слова в тексте поста (необязательно)","Words in post text (optional)"));
      load = async () => {
        const term = filter.value.trim().toLowerCase();
        const posts = await run("telegram_vacancies", {input:input.value, ...(term && {filter:term})});
        return posts.filter(row => row.description.toLowerCase().includes(term));
      };
      return;
    }
    const limit = field(config,tr("Максимум результатов","Maximum results"));
    limit.type="number"; limit.min=1; limit.max=100; limit.value=20; limit.required=true;
    const readSearch = () => ({input: input.value, limit: Number(limit.value)});
    if (id === "linkedin") {
      function previewAccount(recommendations) {
        if (busy || !isCurrent()) return;
        const query = recommendations ? "" : input.value.trim();
        if (!recommendations && !query) {
          notify(tr("Введите запрос или ссылку LinkedIn.", "Enter keywords or a LinkedIn URL."));
          input.focus();
          return;
        }
        const count = linkedInPostingUrl(query) ? 1 : Number(limit.value);
        if (!Number.isInteger(count) || count < 1 || count > 100) {
          notify(tr("Укажите целое число от 1 до 100.", "Enter a whole number from 1 to 100."));
          limit.focus();
          return;
        }
        return preview(() => loadLinkedInJobs(invoke, lang, {input: query, limit: count, recommendations}), {fromAccount: true});
      }
      const accountActions = node("div", null, "actions");
      button(accountActions, tr("Загрузить из аккаунта", "Load with account"), () => previewAccount(false));
      button(accountActions, tr("Загрузить рекомендации", "Load recommendations"), () => previewAccount(true));
      config.append(node("small", tr(
        "Для загрузки через аккаунт войдите в LinkedIn в разделе «Настройки → Подключения → Площадки». Рекомендации не зависят от запроса.",
        "For account access, sign in to LinkedIn under Settings → Connections → Job sites. Recommendations ignore the search field.")),
        accountActions);
      if (options) config.append(node("small", tr("Вакансии из аккаунта можно отправить на анализ ИИ после предпросмотра.",
        "You can send jobs from your account to AI for analysis after previewing them.")));
      config.append(linkedInViewer({invoke, lang, search: true, input: () => input.value.trim()}));
      offerPaste(tr("Вставить текст вакансии LinkedIn", "Paste a LinkedIn posting"),
        tr("Текст вакансии LinkedIn", "LinkedIn vacancy text"), () => {
          const source = linkedInPostingUrl(input.value);
          if (!source) throw new Error(tr("Укажите HTTPS-ссылку на отдельную вакансию LinkedIn.",
            "Enter an HTTPS link to an individual LinkedIn vacancy."));
          return source;
        });
      config.append(node("small", tr("«Загрузить вакансии» использует публичный поиск без входа.",
        "Load vacancies uses public search without signing in.")));
      action.textContent=tr("Загрузить вакансии","Load vacancies");
      input.maxLength = 4096;
      input.placeholder = "Rust Developer";
      load = () => run("linkedin_vacancies", linkedInPostingUrl(input.value)
        ? {input: input.value.trim(), limit: 1} : readSearch());
      if (!manual) showSchedules(id, readSearch);
      return;
    }
    if (catalog) {
      config.append(node("small",tr("Вставьте ссылку на поиск или отдельную вакансию. Оставьте поле пустым, чтобы увидеть последние вакансии.",
        "Paste a search or posting URL. Leave the field empty to see the latest vacancies.")));
      action.textContent=tr("Найти вакансии","Search for jobs");
      load = () => run("job_board_vacancies",{provider:id,input:input.value,limit:Number(limit.value)});
      if (!manual) showSchedules(id, readSearch);
      return;
    }
    if (id === "hh") {
      config.append(node("small",tr("Для загрузки полного описания вставьте ссылку на вакансию.",
        "Paste a vacancy URL to load its full description.")));
      load = () => run("headhunter_vacancies",{input:input.value,limit:Number(limit.value)});
      showSchedules(id, readSearch);
      return;
    }
    const filter = field(config,tr("Слова в названии (необязательно)","Words in the title (optional)"));
    load = () => run("board_vacancies", {provider: id, input: input.value, filter: filter.value, limit: Number(limit.value)});
  }
  provider.onchange = () => { action.disabled = false; configure(); };
  config.oninput = () => { resetPreview(); action.disabled = false; };
  form.onsubmit = event => {
    event.preventDefault();
    return preview(load);
  };
  async function preview(request, {dismissScheduled, fromAccount = false, refineTitle = ["paste", "telegram"].includes(provider.value)} = {}) {
    if (busy || !isCurrent()) return;
    if (fromAccount) panel.inert = true;
    else resetPreview();
    const serial = generation;
    setBusy(true);
    notify(fromAccount ? linkedInImportStatus(lang) : tr("Готовим предпросмотр…","Preparing preview…"));
    if (fromAccount) status.scrollIntoView?.({block: "nearest"});
    try {
      const result = await request();
      if (!isCurrent() || generation!==serial) return;
      notify(result.message ? errorText(result.message,lang) : "");
      const refreshPreview = async () => {
        await refresh();
        await reloadSchedules?.();
      };
      const rendered = review(result.rows ?? result,panel,{tr,lang,invoke,isCurrent: () => isCurrent() && generation === serial,
        refresh:refreshPreview,setBusy,options,analysisWait,autoAnalyze:enabled.checked && !dismissScheduled && !fromAccount,
        refineTitle,dismissScheduled,fromAccount,accountScheduleId:result.accountScheduleId},notify);
      if (dismissScheduled || fromAccount) panel.scrollIntoView?.({block: "nearest"});
      await rendered;
    } catch (cause) {
      if (isCurrent() && generation === serial) {
        if (pasteFallback && !dismissScheduled && !fromAccount) pasteFallback.open = true;
        notify(errorText(cause,lang));
      }
    }
    finally {
      if (fromAccount) panel.inert = false;
      setBusy(false);
    }
  }
  configure();
}
