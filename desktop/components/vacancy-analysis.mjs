import {text} from "../i18n.mjs";
import {configuredProviderOptions, providerError, providerNames} from "./ai-draft.mjs";
import {readingButton} from "./document-reading.mjs";
import {formatEmploymentType, formatPayBasis, formatRemoteScope, formatVacancyPay, formatWorkArrangement,
  formatWorkLocation, vacancyRequirementFacts} from "./fit.mjs";

export {configuredProviderOptions as vacancyAnalysisOptions};

function node(tag, value, className) {
  const element = document.createElement(tag);
  if (value != null) element.textContent = value;
  if (className) element.className = className;
  return element;
}

function action(label, className) {
  const button = node("button", label, className);
  button.type = "button";
  return button;
}

function proposalFields(item, result, lang) {
  const t = key => text(lang, key);
  const fields = [];
  function add(key, label, value, current, next = value) {
    if (next && next !== current) fields.push({key, label, value, current, next});
  }

  add("title", t("jobTitle"), result.title, item.title);
  add("company", t("company"), result.company, item.company);
  if (result.skills?.length) {
    const skills = result.skills.join(", ");
    const current = item.skills.join(", ");
    const normalized = names => names.map(name => name.toLowerCase()).sort().join("\n");
    if (normalized(item.skills) !== normalized(result.skills)) {
      add("skills", t("requiredSkills"), result.skills, current, skills);
    }
  }

  const metadata = result.metadata ?? {};
  add("location", t("vacancyRegion"), metadata.location, item.location);
  add("workFormat", t("vacancyFormat"), metadata.workFormat, formatWorkArrangement(item.workFormat, lang),
    formatWorkArrangement(metadata.workFormat, lang));
  add("remoteScope", t("vacancyRemoteScope"), metadata.remoteScope, formatRemoteScope(item.remoteScope, lang),
    formatRemoteScope(metadata.remoteScope, lang));
  add("employmentType", t("vacancyEmployment"), metadata.employmentType, formatEmploymentType(item.employmentType, lang),
    formatEmploymentType(metadata.employmentType, lang));
  const {salaryMin, salary, currency, period, salaryNet} = metadata;
  const pay = {salaryMin, salary, currency, period, salaryNet};
  function payLabel(offer) {
    const amount = formatVacancyPay(offer, lang);
    return amount && `${amount} · ${formatPayBasis(offer.salaryNet, lang, offer.salaryBasisUnknown)}`;
  }
  add("pay", t("vacancyPay"), pay, payLabel(item), payLabel({...pay, salaryBasisUnknown: salaryNet == null}));

  const requirements = result.conditions ?? {};
  for (const key of ["months", "seniority", "languages"]) {
    const value = requirements[key];
    const proposed = vacancyRequirementFacts({languages: [], [key]: value ?? (key === "languages" ? [] : null)}, lang)[0];
    if (!proposed) continue;
    const current = item.requirements?.[key];
    const previous = vacancyRequirementFacts({languages: [], [key]: current ?? (key === "languages" ? [] : null)}, lang)[0];
    add(key, proposed[0], value, previous?.[1], proposed[1]);
  }
  return fields;
}

export function createVacancyAnalysis({item, sources, analysis, lang, invoke, isCurrent, aiPreferences, onSaved}) {
  const tr = (ru, en) => lang === "en" ? en : ru;
  const t = key => text(lang, key);
  const savedAnalysis = analysis ?? sources.find(source => source.analysis)?.analysis;
  const saved = node("p", savedAnalysis);
  saved.hidden = !savedAnalysis;

  const telegram = sources.find(source => !source.site && /^https:\/\/t\.me\/[a-z0-9_]+\/\d+$/i.test(source.url));
  const describe = details => [...new Set([item.customDescription,
    ...sources.map(source => source === telegram && details ? details : source.description)]
    .map(value => value?.trim()).filter(Boolean))].join("\n\n");
  const description = describe();
  const posting = {title:item.title, company:item.company ?? "", description, skills:item.skills};
  const options = configuredProviderOptions(aiPreferences);
  const hint = node("small", !description
    ? tr("Добавьте описание вакансии для анализа.", "Add a vacancy description to run the analysis.")
    : !options ? tr("Подключите провайдера ИИ в настройках.", "Connect an AI provider in Settings.")
    : tr(`Данные объявления получит ${providerNames[options.provider]}.`,
      `${providerNames[options.provider]} receives the details from the posting.`));

  const run = action(savedAnalysis ? tr("Повторить анализ", "Run analysis again") : tr("Запустить анализ", "Run analysis"));
  run.disabled = !options || !description;
  const heading = node("div", null, "vacancy-analysis-heading");
  const readSaved = readingButton(() => saved.textContent, {kind: "text", lang, title: t("vacancyAnalysis")});
  readSaved.hidden = !savedAnalysis?.trim();
  heading.append(node("h2", t("vacancyAnalysis")), readSaved, run);
  const status = node("p");
  status.setAttribute("role", "status");
  const result = node("div", null, "vacancy-analysis-result");
  result.hidden = true;
  const draftTitle = tr("Новый анализ", "New analysis");
  const analysisLabel = node("label", draftTitle);
  const draft = node("textarea");
  draft.rows = 6;
  draft.maxLength = 4000;
  analysisLabel.append(draft);
  const selections = node("fieldset", null, "vacancy-analysis-fields");
  const save = action(tr("Сохранить анализ", "Save analysis"), "primary");
  const cancel = action(tr("Отмена", "Cancel"));
  const actions = node("div", null, "actions");
  const readDraft = readingButton(() => draft.value, {kind: "text", lang, title: draftTitle});
  draft.oninput = () => { readDraft.disabled = !draft.value.trim(); };
  actions.append(readDraft, save, cancel);
  result.append(analysisLabel, selections, actions);
  const section = node("section", null, "vacancy-full-description vacancy-analysis");
  const eligibility = node("p");
  eligibility.append(node("strong", formatWorkLocation(item.workLocation, lang)));
  section.append(heading, eligibility, saved, hint, status, result);

  let checks = [], pending = false;
  function setBusy(value) {
    pending = value;
    run.disabled = value;
    result.inert = value;
  }
  run.onclick = async () => {
    if (run.disabled || pending || !isCurrent()) return;
    setBusy(true);
    let ready = false;
    status.textContent = tr("Анализируем вакансию…", "Analyzing the vacancy…");
    try {
      const details = telegram ? await invoke("telegram_vacancy_details", {id:item.id}) : null;
      if (!isCurrent()) return;
      const response = await invoke("ai_analyze_vacancy", {...options, language:lang,
        posting: details ? {...posting, description:describe(details)} : posting});
      if (!isCurrent()) return;
      if (!response.analysis?.trim()) {
        throw new Error(tr("Модель вернула пустой анализ.", "The model returned an empty analysis."));
      }
      draft.value = response.analysis;
      readDraft.disabled = false;
      selections.replaceChildren(node("legend", tr("Какие поля обновить", "Fields to update")));
      const fields = proposalFields(item, response, lang);
      if (details) fields.unshift({key:"telegramDescription", label:tr("Добавить подробности к описанию", "Append job details"),
        value:details, next:details.slice(telegram.description.length).trim()});
      if (fields.some(({key}) => ["location", "workFormat", "remoteScope"].includes(key))) {
        selections.append(node("small", tr("Подтвердите условия работы, чтобы обновить оценку по локации и результат фильтра.",
          "Confirm the work terms to update location eligibility and filtering.")));
      }
      checks = fields.map(field => {
        const choice = node("label");
        const box = node("input");
        box.type = "checkbox";
        box.checked = false;
        const values = node("span");
        values.append(node("strong", field.label), node("small",
          field.current ? `${field.current} → ${field.next}` : field.next));
        choice.append(box, values);
        selections.append(choice);
        return {box, key:field.key, value:field.value};
      });
      selections.hidden = !checks.length;
      result.hidden = false;
      status.textContent = "";
      ready = true;
    } catch (cause) {
      if (isCurrent()) status.textContent = providerError(cause, lang);
    } finally {
      setBusy(false);
      if (ready && isCurrent()) draft.focus();
    }
  };
  cancel.onclick = () => {
    if (pending) return;
    result.hidden = true;
    status.textContent = "";
    run.focus();
  };
  save.onclick = async () => {
    if (result.hidden || pending || !isCurrent()) return;
    const analysis = draft.value.trim();
    if (!analysis) {
      status.textContent = tr("Введите текст анализа.", "Enter the analysis text.");
      draft.focus();
      return;
    }
    const suggestions = Object.fromEntries(checks.filter(({box}) => box.checked).map(({key,value}) => [key,value]));
    setBusy(true);
    status.textContent = tr("Сохраняем анализ…", "Saving the analysis…");
    try {
      await invoke("save_vacancy_analysis", {id:item.id, analysis,
        ...(Object.keys(suggestions).length ? {suggestions} : {})});
      if (isCurrent()) {
        saved.textContent = analysis;
        saved.hidden = false;
        readSaved.hidden = false;
        run.textContent = tr("Повторить анализ", "Run analysis again");
        result.hidden = true;
        status.textContent = tr("Анализ сохранён.", "Analysis saved.");
        await onSaved?.();
      }
    } catch (cause) {
      if (isCurrent()) status.textContent = providerError(cause, lang);
    } finally {
      setBusy(false);
    }
  };
  return section;
}
