import {parseVacancies} from "./vacancy-parser.mjs";
import {editRequirements, editVacancyTerms} from "./fit.mjs";
import {text} from "../i18n.mjs";
import {vacancyAnalysisOptions} from "./vacancy-analysis.mjs";
import {renderVacancySearches} from "./vacancy-searches.mjs";

const providers = {
  paste: ["Текст или CSV", "Text or CSV"],
  hh: ["hh.ru", "hh.ru"],
  telegram: ["Telegram", "Telegram"],
  linkedin: ["LinkedIn", "LinkedIn"],
  geekjob: ["GeekJob", "GeekJob"],
  getmatch: ["getmatch", "getmatch"],
  greenhouse: ["Greenhouse", "Greenhouse"],
  lever: ["Lever", "Lever"],
  ashby: ["Ashby", "Ashby"],
  wwr: ["We Work Remotely", "We Work Remotely"],
  himalayas: ["Himalayas", "Himalayas"],
  custom: ["Свой источник", "Custom source"],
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
  for (const key of ["location", "workFormat", "employmentType"]) {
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

function review(rows, panel, {tr, lang, invoke, isCurrent, refresh, setBusy, options, autoAnalyze, refineTitle, dismissScheduled}, notify) {
  const summary = node("h2", tr("Предпросмотр", "Preview") + " · " + rows.length);
  panel.replaceChildren(summary);
  if (!rows.length) {
    panel.append(node("p", dismissScheduled ? tr("Новых вакансий для просмотра нет.", "No new vacancies to review.")
        : tr("Вакансий по этому запросу нет.", "No vacancies matched this request.")));
    return;
  }
  const controls = node("div", null, "actions");
  const cards = node("div");
  const progress = node("p");
  progress.setAttribute("role", "status");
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
    const terms = node("div", null, "workspace-fields");
    const requirements = node("div", null, "intake-requirements");
    detail.append(terms, requirements);
    const baseline = {...item.metadata};
    if (baseline.salaryNet == null && baseline.salary == null && baseline.salaryMin == null) baseline.salaryBasisUnknown = true;
    let readTerms, readRequirements, baseTerms, undoAnalysis;
    function editTerms(metadata, conditions) {
      terms.replaceChildren();
      requirements.replaceChildren();
      readTerms = editVacancyTerms(terms, metadata, lang);
      const fields = node("div", null, "workspace-fields");
      requirements.append(fields);
      readRequirements = editRequirements(fields, requirements, conditions, lang);
    }
    editTerms(baseline, {});
    baseTerms = readTerms();

    const skills = field(card, tr("Обязательные навыки через запятую", "Required skills, comma-separated"));
    skills.value = item.skills.join(", ");
    const analysis = field(card, text(lang, "vacancyAnalysis"), "textarea");
    analysis.rows = 5;
    analysis.maxLength = 4000;
    analysis.parentElement.hidden = true;
    const aiState = node("p", null, "intake-ai-state");
    const state = node("p");
    card.append(detail, aiState, state);
    cards.append(card);
    const entry = {checked,title,company,url,description,skills,state,card,analysis,aiState,
      originalUrl:item.url,done:false,analyzed:false};
    title.oninput = () => { name.textContent = title.value; };
    description.oninput = () => {
      if (!undoAnalysis) return;
      undoAnalysis();
      undoAnalysis = null;
      analysis.value = "";
      analysis.parentElement.hidden = true;
      aiState.textContent = tr("Описание изменилось. Можно запустить анализ снова.", "The description changed. You can run analysis again.");
      updateAnalysisControls();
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
        if ((value ?? null) !== (baseTerms[key] ?? null)) metadata[key] = value;
      }
      if (baseTerms.salaryBasisUnknown && !edited.salaryBasisUnknown) metadata.salaryBasisUnknown = false;
      if (edited.salaryBasisUnknown && (edited.salary != null || edited.salaryMin != null)) metadata.salaryBasisUnknown = true;
      const conditions = readRequirements();
      const reviewed = {title:title.value, company:company.value, url:url.value,
        description:description.value, skills:readSkills(skills.value)};
      const sourceEdited = reviewed.title !== item.title || reviewed.company !== item.company ||
        reviewed.url !== item.url || reviewed.description !== item.description ||
        reviewed.skills.join(", ") !== item.skills.join(", ");
      return {item: {...reviewed, ...(Object.keys(metadata).length && {metadata})},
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
  const selectAll = checked => entries.forEach(e => { if (!e.done) e.checked.checked = checked; });
  button(controls, tr("Выбрать все", "Select all"), () => selectAll(true));
  button(controls, tr("Снять выбор", "Clear selection"), () => selectAll(false));
  const common = field(controls, tr("Общий навык для выбранных", "Shared skill for selected vacancies"));
  button(controls, tr("Добавить навык", "Add skill"), () => {
    const name = common.value.trim();
    if (!name) return;
    for (const entry of entries.filter(e => e.checked.checked && !e.done)) {
      entry.skills.value = mergeSkills(readSkills(entry.skills.value), [name]).join(", ");
    }
    common.value = "";
  });
  let saving = false, analyzing = false, stopRequested = false;
  function markDone(entry, label) {
    entry.state.textContent = label;
    entry.checked.checked = false;
    entry.checked.disabled = entry.done = true;
    entry.card.inert = true;
  }
  const analysisActions = node("div", null, "actions");
  const analyze = button(analysisActions, tr("Анализировать выбранные", "Analyze selected"), () => runAnalysis());
  const stop = button(analysisActions, tr("Остановить после текущей", "Stop after this vacancy"), () => {
    stopRequested = true;
    stop.disabled = true;
  });
  panel.append(controls, analysisActions, progress, cards);
  function updateAnalysisControls() {
    analyze.hidden = !options || analyzing || entries.every(entry => entry.done || entry.analysis.value);
    stop.hidden = !analyzing;
  }
  async function runAnalysis() {
    if (!options || saving || analyzing) return;
    const selected = entries.filter(entry => entry.checked.checked && !entry.done && !entry.analysis.value);
    if (!selected.length) return;
    analyzing = true;
    stopRequested = false;
    stop.disabled = false;
    setBusy(true);
    controls.inert = cards.inert = save.disabled = true;
    updateAnalysisControls();
    let completed = 0, failed = 0;
    try {
      for (const [index, entry] of selected.entries()) {
        if (!isCurrent() || stopRequested) break;
        progress.textContent = tr("Анализ ИИ", "AI analysis") + ` · ${index + 1}/${selected.length}`;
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
        }
      }
      if (isCurrent()) {
        progress.textContent = tr("Проанализировано", "Analyzed") + ` · ${completed}/${selected.length}` +
          (failed ? tr(" · анализ прерван. Можно повторить или сохранить черновики.", " · analysis stopped. Retry or save the drafts.") : "");
      }
    } finally {
      analyzing = false;
      controls.inert = cards.inert = save.disabled = false;
      setBusy(false);
      updateAnalysisControls();
    }
  }
  const save = button(panel, tr("Сохранить выбранные", "Save selected"), async () => {
    if (saving || analyzing) return;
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
    let added = 0, existing = 0, failed = 0;
    const acknowledged = [];
    try {
      for (const [entry, payload] of pending) {
        if (!isCurrent()) break;
        try {
          const result = await invoke("save_intake", payload);
          if (result.existing) existing++; else added++;
          markDone(entry, result.existing ? tr("Уже в коллекции", "Already in collection") : tr("Сохранено", "Saved"));
          if (dismissScheduled) acknowledged.push(entry.originalUrl);
        } catch (cause) {
          entry.state.textContent = errorText(cause,lang);
          failed++;
        }
      }
      if (added || existing) {
        try {
          if (acknowledged.length) await dismissScheduled(acknowledged);
        } finally {
          await refresh();
        }
      }
      if (isCurrent()) notify(tr("Добавлено", "Added") + " · " + added + ", " + tr("уже было", "already present") + " · " + existing +
        ", " + tr("ошибок", "failed") + " · " + failed);
      save.disabled = entries.every(e => e.done);
    } catch (cause) { if (isCurrent()) notify(errorText(cause,lang)); }
    finally { saving = false; setBusy(false); panel.inert = false; updateAnalysisControls(); }
  }, "primary");
  if (dismissScheduled) {
    button(panel, tr("Пропустить выбранные", "Dismiss selected"), async () => {
      if (saving || analyzing || !isCurrent()) return;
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
        updateAnalysisControls();
      }
    });
  }
  updateAnalysisControls();
  return autoAnalyze ? runAnalysis() : undefined;
}

const savedKey = "careerassist.publicFeeds";
function readFeeds() {
  try {
    const data = JSON.parse(localStorage.getItem(savedKey) || "[]");
    return Array.isArray(data) ? data.filter(s => typeof s?.name === "string" && typeof s.url === "string") : [];
  } catch { return []; }
}

export function renderIntake({content,toolbar,lang,invoke,back,isCurrent,refresh,aiPreferences}) {
  const tr = (ru,en) => lang === "en" ? en : ru;
  const heading = tr("Вставка и поиск вакансий","Paste and find vacancies");
  toolbar.replaceChildren(node("h1",heading));
  button(toolbar,tr("К вакансиям","Back to vacancies"),back);
  const form = node("form",null,"workspace-form");
  const provider = field(form,tr("Источник","Source"),"select");
  for (const [id,labels] of Object.entries(providers)) provider.add(new Option(tr(...labels),id));
  const config = node("section",null,"intake-config");
  const action = node("button",null,"primary");
  action.type = "submit";
  const options = vacancyAnalysisOptions(aiPreferences);
  const ai = node("label", null, "intake-choice");
  const enabled = node("input");
  enabled.type = "checkbox";
  enabled.checked = Boolean(options);
  enabled.disabled = !options;
  ai.append(enabled, node("span", tr("Анализировать вакансии с ИИ", "Analyze vacancies with AI")));
  const aiHint = !options ? tr("Подключите провайдера в настройках, чтобы извлекать условия из объявления.",
    "Connect a provider in Settings to extract requirements from the posting.")
    : options.provider === "ollama" ? tr("Текст объявления обрабатывает локальная модель Ollama.",
      "The local Ollama model processes the posting text.")
      : tr(`Текст объявления отправляется в ${options.provider === "codex" ? "OpenAI" : "Anthropic"}.`,
        `The posting text is sent to ${options.provider === "codex" ? "OpenAI" : "Anthropic"}.`);
  form.append(config, ai, node("small", aiHint), action);
  const status = node("p");
  status.setAttribute("role","status");
  const panel = node("section",null,"workspace-form intake-review");
  const schedules = node("div");
  content.replaceChildren(form,status,schedules,panel);
  const notify = message => { status.textContent = message; };
  let generation = 0, busy = false, load, reloadSchedules;
  function setBusy(value) { busy = form.inert = schedules.inert = value; }
  function resetPreview() { ++generation; panel.replaceChildren(); notify(""); }
  function configure() {
    resetPreview();
    config.replaceChildren();
    schedules.replaceChildren();
    reloadSchedules = undefined;
    action.textContent = tr("Загрузить предпросмотр","Load preview");
    const run = (cmd,args) => invoke(cmd,args);
    const id = provider.value;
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
    const hints = {
      hh: ["Rust",tr("Поиск по словам или ссылка hh.ru на вакансию","Search terms or an hh.ru vacancy URL")],
      telegram: ["https://t.me/s/channel",tr("Публичный канал или ссылка на пост","Public channel or post URL")],
      linkedin: ["https://www.linkedin.com/jobs/search/?keywords=Rust",tr("Запрос или ссылка на поиск вакансий LinkedIn","Keywords or LinkedIn jobs search URL")],
      geekjob: ["https://geekjob.ru/vacancies",tr("Ключевые слова или ссылка GeekJob","Keywords or GeekJob URL")],
      getmatch: ["https://getmatch.ru/vacancies",tr("Ключевые слова или ссылка getmatch","Keywords or getmatch URL")],
      greenhouse: ["https://job-boards.greenhouse.io/company",tr("Страница компании или вакансии Greenhouse","Greenhouse board or job URL")],
      lever: ["https://jobs.lever.co/company",tr("Страница компании или вакансии Lever","Lever board or posting URL")],
      ashby: ["https://jobs.ashbyhq.com/company",tr("Страница компании или вакансии Ashby","Ashby board or posting URL")],
      wwr: ["https://weworkremotely.com/remote-jobs.rss",tr("Лента We Work Remotely","We Work Remotely feed")],
      himalayas: ["https://himalayas.app/jobs/rss",tr("Лента Himalayas","Himalayas feed")],
      custom: ["https://example.org/jobs.xml",tr("Публичная HTTPS-ссылка на RSS, Atom или страницу JobPosting","Public HTTPS URL of an RSS feed, Atom feed or JobPosting page")],
    };
    const input = field(config,hints[id][1],id === "custom" ? "textarea" : "input");
    const catalog = id === "geekjob" || id === "getmatch";
    input.placeholder = hints[id][0]; input.required = !catalog;
    const presetFeed = id === "wwr" || id === "himalayas";
    if (presetFeed) {
      input.value = hints[id][0];
      input.readOnly = true;
      const source = node("a",providers[id][0]);
      source.href = new URL(input.value).origin;
      source.target = "_blank"; source.rel = "noopener noreferrer";
      config.append(source);
    }
    if (id === "custom") {
      input.rows = 3;
      config.append(node("small",tr("Для общего предпросмотра вставьте до 10 ссылок, по одной на строку. Запомнить можно одну ссылку за раз.",
        "Paste up to 10 links, one per line, for a combined preview. Save one source link at a time.")));
      const name = field(config,tr("Название для сохранения источника","Name for saved source"));
      const saved = field(config,tr("Мои источники","My sources"),"select");
      let feeds = readFeeds();
      function options() {
        saved.replaceChildren(new Option(tr("Выберите источник","Choose a source"),""));
        for (const f of feeds) saved.add(new Option(f.name,f.url));
      }
      options();
      saved.onchange = () => { if (saved.value) { input.value = saved.value; name.value = feeds.find(f=>f.url===saved.value).name; } resetPreview(); };
      const actions = node("div",null,"actions");
      config.append(actions);
      button(actions,tr("Запомнить источник","Save source"),() => {
        try {
          if (/[\r\n]/.test(input.value.trim())) throw new Error(tr("Для сохранения выберите одну ссылку.","Choose one URL to save."));
          const url = new URL(input.value.trim());
          if (!name.value.trim() || url.protocol!=="https:" || url.username || url.password) throw new Error(tr("Введите название и публичный HTTPS-адрес.","Enter a name and a public HTTPS URL."));
          const next = [...feeds.filter(f=>f.url!==url.href),{name:name.value.trim(),url:url.href}];
          localStorage.setItem(savedKey,JSON.stringify(next)); feeds=next; options(); saved.value=url.href;
          notify(tr("Источник сохранён.","Source saved."));
        } catch (err) { notify(errorText(err,lang)); }
      });
      button(actions,tr("Убрать из моих источников","Remove saved source"),() => {
        if (!saved.value) return;
        try {
          const next = feeds.filter(f=>f.url!==saved.value);
          localStorage.setItem(savedKey,JSON.stringify(next)); feeds=next; options();
          notify(tr("Источник удалён из списка.","Source removed from list."));
        } catch (err) { notify(errorText(err,lang)); }
      });
    }
    if (id === "telegram") {
      config.append(node("small",tr("Канал возвращает последние доступные текстовые посты. Выберите среди них вакансии.",
        "A channel returns its latest public text posts. Select the ones that are vacancies.")));
      const filter = field(config,tr("Слова в тексте поста (необязательно)","Words in post text (optional)"));
      load = async () => {
        const term = filter.value.trim().toLowerCase();
        return (await run("telegram_vacancies",{input:input.value})).filter(row => row.description.toLowerCase().includes(term));
      };
      return;
    }
    const limit = field(config,tr("Максимум результатов","Maximum results"));
    limit.type="number"; limit.min=1; limit.max=100; limit.value=20; limit.required=true;
    function showSchedules(readCredentials) {
      const linkedIn = id === "linkedin";
      reloadSchedules = renderVacancySearches({
        host: schedules, lang, invoke, errorMessage: cause => errorText(cause, lang),
        provider: id, sourceName: tr(...providers[id]), isCurrent: () => isCurrent() && provider.value === id,
        readSearch: () => ({input: input.value, limit: Number(limit.value), ...readCredentials?.()}),
        openInbox: searchId => preview(
          () => invoke(linkedIn ? "linkedin_search_inbox" : "vacancy_search_inbox", {id: searchId}),
          urls => invoke(linkedIn ? "dismiss_linkedin_posts" : "dismiss_vacancy_search_posts", {id: searchId, urls}),
        ),
      });
    }
    if (id === "linkedin") {
      config.append(node("small",tr("Поиск использует общедоступную выдачу LinkedIn. Результатов может быть меньше указанного максимума.",
        "Search uses public LinkedIn results and may return fewer vacancies than the maximum you set.")));
      action.textContent=tr("Найти вакансии","Search for jobs");
      load = () => run("linkedin_vacancies",{input:input.value,limit:Number(limit.value)});
      showSchedules();
      return;
    }
    if (catalog) {
      config.append(node("small",tr("Вставьте ссылку на поиск или отдельную вакансию. Оставьте поле пустым, чтобы увидеть последние вакансии.",
        "Paste a search or posting URL. Leave the field empty to see the latest vacancies.")));
      action.textContent=tr("Найти вакансии","Search for jobs");
      load = () => run("job_board_vacancies",{provider:id,input:input.value,limit:Number(limit.value)});
      showSchedules();
      return;
    }
    if (id === "hh") {
      const contact = field(config,tr("Почта разработчика приложения hh.ru","hh.ru application developer email"));
      contact.type="email"; contact.required=true;
      const token = field(config,tr("Токен hh.ru","hh.ru token"));
      token.type="password"; token.autocomplete="off";
      config.append(node("small",tr("Поиск возвращает выдержки из объявлений. Для полного описания вставьте ссылку на вакансию. При отказе API укажите действующий токен.",
        "Search returns posting snippets. Paste a vacancy URL for its full description. Supply a valid token if the API denies access.")));
      load = () => run("headhunter_vacancies",{input:input.value,token:token.value,contact:contact.value,limit:Number(limit.value)});
      showSchedules(() => ({contact: contact.value, token: token.value}));
      return;
    }
    const filter = field(config,tr("Слова в названии (необязательно)","Words in the title (optional)"));
    const request = (address, remaining) => run("board_vacancies", {
      provider:presetFeed ? "custom" : id, input:address, filter:filter.value, limit:remaining
    });
    load = async () => {
      if (id !== "custom") return request(input.value, Number(limit.value));
      const addresses = [...new Set(input.value.trim().split(/\r?\n/).map(s=>s.trim()).filter(Boolean))];
      if (!addresses.length || addresses.length > 10) throw new Error(tr("Введите от 1 до 10 адресов.","Enter 1 to 10 source URLs."));
      const rows = [], failures = [], seen = new Set();
      for (const [index,address] of addresses.entries()) {
        if (!isCurrent() || rows.length >= Number(limit.value)) break;
        try {
          const batch = await request(address, Number(limit.value));
          for (const row of batch) {
            if (row.url && seen.has(row.url)) continue;
            if (row.url) seen.add(row.url);
            rows.push(row);
            if (rows.length === Number(limit.value)) break;
          }
        } catch (err) { failures.push("#" + (index+1) + " · " + errorText(err,lang)); }
      }
      if (failures.length) {
        const message = tr("Ошибки источников","Source errors") + " · " + failures.join(" · ");
        if (!rows.length) throw new Error(message);
        return {rows,message};
      }
      return rows;
    };
  }
  provider.onchange = () => { action.disabled = false; configure(); };
  config.oninput = () => { resetPreview(); action.disabled = false; };
  form.onsubmit = event => {
    event.preventDefault();
    return preview(load);
  };
  async function preview(request, dismissScheduled) {
    if (busy) return;
    resetPreview();
    const serial = generation;
    setBusy(true); notify(tr("Готовим предпросмотр…","Preparing preview…"));
    try {
      const result = await request();
      if (!isCurrent() || generation!==serial) return;
      notify(result.message ? errorText(result.message,lang) : "");
      const refreshPreview = async () => {
        await refresh();
        await reloadSchedules?.();
      };
      const rendered = review(result.rows ?? result,panel,{tr,lang,invoke,isCurrent,refresh:refreshPreview,setBusy, options,
        autoAnalyze:enabled.checked && !dismissScheduled, refineTitle: ["paste", "telegram"].includes(provider.value),
        dismissScheduled},notify);
      if (dismissScheduled) panel.scrollIntoView?.({block: "nearest"});
      await rendered;
    } catch (cause) { if (isCurrent() && generation===serial) notify(errorText(cause,lang)); }
    finally { setBusy(false); }
  }
  configure();
}
