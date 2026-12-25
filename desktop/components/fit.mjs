import {setSelectOptions} from "./paged-select.mjs";
import {text} from "../i18n.mjs";
import {vacancyText} from "./vacancy-links.mjs";

const words = {
  ru: {
    heading: "Соответствие вакансии",
    description: "Описание вакансии",
    overall: "Общая оценка",
    component: "Компонент",
    mine: "Мой профиль",
    need: "Вакансия",
    score: "Оценка",
    unknown: "Нет данных",
    unavailable: "Недостаточно сопоставимых данных",
    skills: "Навыки",
    experience: "Стаж",
    language: "Языки",
    location: "Локация и формат",
    salary: "Оплата",
    seniority: "Грейд",
    months: "Стаж в месяцах",
    monthsUnit: "мес.",
    profile: "Изменить мои данные для всех вакансий",
    vacancy: "Изменить условия этой вакансии",
    wantedPay: "Минимальная оплата", salaryNet: "Сумма на руки", net: "на руки", gross: "до налогов", certificate: "Сертификат",
    basis: "Учёт налогов",
    offeredPay: "Верхняя граница оплаты",
    offeredPayMin: "Нижняя граница оплаты",
    from: "от",
    upTo: "до",
    currency: "Код валюты, например RUB",
    period: "Период оплаты",
    city: "Город или регион",
    cityExample: "Например, Москва; Казань",
    format: "Формат работы",
    remoteScopeHelp: "География учитывается для формата «Удалённо».",
    remoteCountries: "Разрешённые страны (коды, например RU, KZ)",
    remoteCities: "Разрешённые города (через точку с запятой)",
    remoteLocations: "Разрешённые регионы (через точку с запятой)",
    relocation: "Готовность к переезду",
    cityHelp: "Город и предпочтительный формат изменяются в разделе «Профиль». Можно указать несколько форматов через запятую: удалённо, гибрид, офис.",
    languages: "Язык и уровень",
    code: "Код языка, например en",
    level: "Уровень CEFR",
    add: "Добавить язык",
    remove: "Убрать язык",
    save: "Сохранить",
    saved: "Сохранено",
    optional: "Не указано",
    hour: "час",
    month: "месяц",
    year: "год",
    remote: "Удалённо",
    office: "Офис",
    hybrid: "Гибрид",
    fullTime: "Полная занятость",
    partTime: "Частичная занятость",
    internship: "Стажировка",
    native: "Родной",
    note: "В общей оценке навыки имеют вес 40, стаж — 20, остальные компоненты — по 10. Требуемые навыки и языки без записи дают 0 за покрытие. Компоненты без сопоставимых условий исключаются. Оплата сравнивается при совпадении валюты, периода и способа учёта налогов.",
    facts: "из требований есть в профиле или опыте",
    required: "требований",
    langError: "Укажите разные двухбуквенные коды языков."
  },
  en: {
    heading: "Vacancy fit",
    description: "Vacancy description",
    overall: "Overall score",
    component: "Component",
    mine: "My profile",
    need: "Vacancy",
    score: "Score",
    unknown: "Unknown",
    unavailable: "Insufficient comparable data",
    skills: "Skills",
    experience: "Experience",
    language: "Languages",
    location: "Location and arrangement",
    salary: "Pay",
    seniority: "Seniority",
    months: "Experience in months",
    monthsUnit: "mo.",
    profile: "Edit my details for all vacancies",
    vacancy: "Edit this vacancy’s requirements",
    wantedPay: "Minimum pay", salaryNet: "Take-home amount", net: "net", gross: "gross", certificate: "Certificate",
    basis: "Tax basis",
    offeredPay: "Maximum pay offered",
    offeredPayMin: "Minimum pay offered",
    from: "from",
    upTo: "up to",
    currency: "Currency code, e.g. USD",
    period: "Pay period",
    city: "City or region",
    cityExample: "For example, Berlin; Hamburg",
    format: "Work arrangement",
    remoteScopeHelp: "Eligibility applies to the remote work arrangement.",
    remoteCountries: "Eligible countries (codes, e.g. US, CA)",
    remoteCities: "Eligible cities (separated by semicolons)",
    remoteLocations: "Eligible regions (separated by semicolons)",
    relocation: "Willing to relocate",
    cityHelp: "Edit your city and preferred work arrangement in Profile. Separate multiple arrangements with commas: remote, hybrid, office.",
    languages: "Language and level",
    code: "Language code, e.g. en",
    level: "CEFR level",
    add: "Add language",
    remove: "Remove language",
    save: "Save",
    saved: "Saved",
    optional: "Unspecified",
    hour: "hour",
    month: "month",
    year: "year",
    remote: "Remote",
    office: "Office",
    hybrid: "Hybrid",
    fullTime: "Full-time",
    partTime: "Part-time",
    internship: "Internship",
    native: "Native",
    note: "Skills carry a weight of 40, experience 20, and the other components 10 each. Required skills and languages without a profile match contribute zero coverage. Components without comparable conditions are excluded. Pay is compared when currency, period and tax basis match.",
    facts: "required skills found in profile or experience",
    required: "required skills",
    langError: "Use distinct two-letter language codes."
  }
};
const levels = ["a1", "a2", "b1", "b2", "c1", "c2", "native"];
const grades = ["intern", "junior", "middle", "senior", "lead", "principal"];
const employmentTypes = ["fullTime", "partTime", "internship"];
const components = ["skills", "experience", "language", "location", "salary", "seniority"];
const workLocationLabels = {
  currentLocation: "vacancyWorkLocationCurrent",
  relocationRequired: "vacancyWorkLocationRelocation",
  unknown: "vacancyWorkLocationUnknown",
};
export const workLocationStatuses = Object.keys(workLocationLabels);

function el(tag, text) {
  const element = document.createElement(tag);
  if (text !== undefined) element.textContent = text;
  return element;
}
function control(tag, title, parent) {
  const label = el("label", title);
  const input = el(tag);
  label.append(input);
  parent.append(label);
  return input;
}
function select(parent, label, values, selected, t, lang) {
  const input = control("select", label, parent);
  const entries = values.map(value => [value, t[value] ?? value.toUpperCase()]);
  setSelectOptions(input, [["", t.optional], ...entries], {label, lang, value: selected ?? ""});
  return input;
}
function button(label, fn) {
  const input = el("button", label);
  input.type = "button";
  input.onclick = fn;
  return input;
}
export function formatWorkArrangement(value, lang) {
  const t = words[lang] ?? words.ru;
  return ["remote", "office", "hybrid"].includes(value) ? t[value] : value;
}
export function formatWorkLocation(value, lang) {
  return text(lang, workLocationLabels[value] ?? workLocationLabels.unknown);
}
export function formatRemoteScope(scope, lang) {
  if (scope?.kind === "worldwide") return text(lang, "vacancyRemoteWorldwide");
  if (scope?.kind !== "restricted") return "";
  return [["vacancyRemoteCountries", scope.countries], ["vacancyRemoteCities", scope.cities], ["vacancyRemoteRegions", scope.locations]]
    .filter(([, areas]) => areas?.length)
    .map(([key, areas]) => `${text(lang, key)} — ${areas.join(", ")}`).join(" · ");
}
export function formatEmploymentType(value, lang) {
  const t = words[lang] ?? words.ru;
  return employmentTypes.includes(value) ? t[value] : "";
}
export function formatPayBasis(salaryNet, lang, unknown = false) {
  const t = words[lang] ?? words.ru;
  if (unknown) return text(lang, "vacancyPayBasisUnknown");
  return salaryNet ? t.net : t.gross;
}
export function formatVacancyPay({salaryMin, salary, currency, period}, lang) {
  if (salaryMin == null && salary == null) return "";
  const t = words[lang] ?? words.ru;
  const display = new Intl.NumberFormat(lang);
  let amount;
  if (salaryMin == null) amount = `${t.upTo} ${display.format(salary)}`;
  else if (salary == null) amount = `${t.from} ${display.format(salaryMin)}`;
  else if (salaryMin === salary) amount = display.format(salary);
  else amount = `${display.format(salaryMin)}–${display.format(salary)}`;
  return [amount, currency].filter(Boolean).join(" ") + (period ? ` / ${t[period]}` : "");
}
function formatRequirements(c, t) {
  return {
    experience: c.months == null ? "" : `${c.months} ${t.monthsUnit}`,
    language: c.languages.map(({code, level}) => [code.toUpperCase(), t[level] ?? level.toUpperCase()].filter(Boolean).join(" ")).join(", "),
    seniority: c.seniority,
  };
}
export function vacancyRequirementFacts(requirements, lang) {
  const t = words[lang] ?? words.ru;
  return Object.entries(formatRequirements(requirements, t)).filter(([, value]) => value)
    .map(([key, value]) => [t[key], value]);
}
function formatConditions(c, t, lang, vacancy) {
  const pay = vacancy ? formatVacancyPay(c, lang) : c.salary == null ? "" : [String(c.salary), c.currency, t[c.period]].filter(Boolean).join(" ");
  return {
    ...formatRequirements(c, t),
    location: [t[c.workFormat] ?? c.workFormat, c.location, vacancy ? formatRemoteScope(c.remoteScope, lang) : c.country,
      c.relocation ? t.relocation : ""].filter(Boolean).join(" · "),
    salary: pay ? `${pay} · ${formatPayBasis(c.salaryNet, lang, c.salaryBasisUnknown)}` : "",
  };
}
function showScores(container, data, t, lang) {
  const mine = formatConditions(data.profile, t, lang, false);
  const need = formatConditions(data.vacancy, t, lang, true);
  mine.skills = `${data.coveredSkills} ${t.facts}`;
  need.skills = `${data.requiredSkills} ${t.required}`;
  const score = value => value == null ? t.unavailable : `${value}%`;
  const table = el("table");
  table.className = "fit-table";
  table.setAttribute("aria-label", t.heading);
  const header = table.createTHead().insertRow();
  for (const label of [t.component, t.mine, t.need, t.score]) header.append(el("th", label));
  const body = table.createTBody();
  for (const key of components) {
    const row = body.insertRow();
    const label = el("th", t[key]);
    label.scope = "row";
    row.append(label, el("td", mine[key] || t.unknown), el("td", need[key] || t.unknown), el("td", score(data.assessment[key])));
  }
  const availability = el("p");
  availability.append(el("strong", formatWorkLocation(data.assessment.workLocation, lang)));
  const headerRow = el("div");
  headerRow.className = "fit-heading";
  const total = el("p");
  total.className = "fit-total";
  total.append(el("span", t.overall), el("strong", score(data.assessment.overall)));
  headerRow.append(el("h2", t.heading), total);
  container.replaceChildren(headerRow, availability, table, el("p", t.note));
}

function numberField(fields, label, value) {
  const input = control("input", label, fields);
  input.type = "number";
  input.min = "0";
  input.max = "4294967295";
  input.step = "1";
  input.value = value ?? "";
  return input;
}
function numberValue(input) {
  return input.value === "" ? null : input.valueAsNumber;
}
function payFields(fields, item, profile, t, lang) {
  const salaryMin = profile ? null : numberField(fields, t.offeredPayMin, item.salaryMin);
  const salary = numberField(fields, profile ? t.wantedPay : t.offeredPay, item.salary);
  const currency = control("input", t.currency, fields);
  currency.value = item.currency ?? "";
  currency.pattern = "[A-Za-z]{3}";
  const period = select(fields, t.period, ["hour", "month", "year"], item.period, t, lang);
  let basis;
  if (profile) {
    basis = control("input", t.salaryNet, fields);
    basis.type = "checkbox";
    basis.checked = item.salaryNet ?? false;
  } else {
    basis = select(fields, t.basis, ["gross", "net"], item.salaryBasisUnknown ? "" : item.salaryNet ? "net" : "gross", t, lang);
  }
  return () => {
    const pay = {salary: numberValue(salary), currency: currency.value.trim().toUpperCase(), period: period.value};
    if (profile) return {...pay, salaryNet: basis.checked};
    return {...pay, salaryMin: numberValue(salaryMin), salaryNet: basis.value === "net",
      ...(basis.value === "" ? {salaryBasisUnknown: true} : {})};
  };
}
function locationFields(fields, item, t, lang) {
  const city = control("input", t.city, fields);
  city.value = item.location ?? "";
  city.placeholder = t.cityExample;
  const format = select(fields, t.format, ["remote", "office", "hybrid"], item.workFormat, t, lang);
  const scope = select(fields, text(lang, "vacancyRemoteScope"), ["worldwide", "restricted"], item.remoteScope?.kind, {
    optional: t.optional,
    worldwide: text(lang, "vacancyRemoteWorldwide"),
    restricted: text(lang, "vacancyRemoteRestricted"),
  }, lang);
  const scopeHelp = el("small", t.remoteScopeHelp);
  scope.parentElement.append(scopeHelp);
  const countries = control("input", t.remoteCountries, fields);
  countries.value = item.remoteScope?.countries?.join(", ") ?? "";
  countries.pattern = "\\s*[A-Za-z]{2}([\\s,;]+[A-Za-z]{2})*\\s*";
  const cities = control("input", t.remoteCities, fields);
  cities.value = item.remoteScope?.cities?.join("; ") ?? "";
  const locations = control("input", t.remoteLocations, fields);
  locations.value = item.remoteScope?.locations?.join("; ") ?? "";
  const entries = (value, separator) => [...new Set(value.split(separator).map(part => part.trim()).filter(Boolean))];
  function updateScopeFields() {
    const restricted = scope.value === "restricted";
    for (const input of [countries, cities, locations]) {
      input.disabled = !restricted;
      input.parentElement.hidden = !restricted;
    }
    countries.required = restricted && !entries(cities.value, ";").length && !entries(locations.value, ";").length;
    scopeHelp.hidden = format.value === "remote" || !scope.value;
  }
  scope.onchange = format.onchange = updateScopeFields;
  cities.oninput = locations.oninput = updateScopeFields;
  updateScopeFields();
  return () => {
    const remoteScope = scope.value ? {kind: scope.value} : null;
    if (scope.value === "restricted") {
      const areas = {
        countries: entries(countries.value.toUpperCase(), /[\s,;]+/u),
        cities: entries(cities.value, ";"),
        locations: entries(locations.value, ";"),
      };
      for (const [key, values] of Object.entries(areas)) {
        if (values.length) remoteScope[key] = values;
      }
    }
    return {location: city.value.trim(), workFormat: format.value, remoteScope};
  };
}
export function editVacancyDetails(fields, item, lang, descriptionLabel) {
  const description = control("textarea", descriptionLabel, fields);
  description.parentElement.className = "vacancy-description-field";
  description.rows = 3;
  description.maxLength = 2000;
  description.value = item.customDescription ?? "";
  if (!description.value && item.description) description.placeholder = item.description;
  const readTerms = editVacancyTerms(fields, item, lang);
  return () => ({description: description.value.trim(), ...readTerms()});
}

export function editVacancyTerms(fields, item, lang) {
  const t = words[lang] ?? words.ru;
  const readLocation = locationFields(fields, item, t, lang);
  const employment = select(fields, text(lang, "vacancyEmployment"), employmentTypes, item.employmentType, t, lang);
  const readPay = payFields(fields, item, false, t, lang);
  return () => ({
    ...readLocation(),
    employmentType: employment.value || null,
    ...readPay()
  });
}

export function editRequirements(fields, container, item, lang, profile = false) {
  const t = words[lang] ?? words.ru;
  const months = numberField(fields, t.months, item.months);
  const seniority = select(fields, t.seniority, grades, item.seniority, t, lang);
  const languages = el("fieldset");
  languages.append(el("legend", t.languages));
  const rows = new Map();
  function addRow(language = {code: "", level: ""}) {
    const row = el("div");
    row.className = "workspace-fields";
    const code = control("input", t.code, row);
    code.required = true;
    code.pattern = "[A-Za-z]{2}";
    code.value = language.code;
    const level = select(row, t.level, levels, language.level, t, lang);
    row.append(button(t.remove, () => { rows.delete(row); row.remove(); }));
    let certificate;
    if (profile) {
      certificate = control("input", t.certificate, row);
      certificate.value = language.certificate ?? "";
    }
    rows.set(row, {code, level, certificate});
    languages.append(row);
  }
  for (const lang of item.languages ?? []) addRow(lang);
  languages.append(button(t.add, () => addRow()));
  container.append(languages);
  return (validate = true) => {
    const parsed = [...rows.values()].map(({code, level, certificate}) => ({
      code: code.value.trim().toLowerCase(),
      level: level.value,
      certificate: certificate?.value.trim() ?? "",
    }));
    if (validate && new Set(parsed.map(lang => lang.code)).size !== parsed.length) throw new Error(t.langError);
    return {months: numberValue(months), seniority: seniority.value, languages: parsed};
  };
}

function conditionsEditor(item, profile, t, lang, save) {
  const details = el("details");
  details.className = "fit-editor";
  details.append(el("summary", profile ? t.profile : t.vacancy));
  const form = el("form");
  form.className = "workspace-form";
  const fields = el("div");
  fields.className = "workspace-fields";
  form.append(fields);
  const readRequirements = editRequirements(fields, form, item, lang, profile);
  const readPay = payFields(fields, item, profile, t, lang);
  const readLocation = profile ? () => ({location: "", workFormat: ""}) : locationFields(fields, item, t, lang);
  let relocation;
  if (profile) {
    relocation = control("input", t.relocation, fields);
    relocation.type = "checkbox";
    relocation.checked = item.relocation;
    fields.append(el("p", t.cityHelp));
  }
  const status = el("p");
  status.setAttribute("role", "status");
  const submit = el("button", t.save);
  submit.type = "submit";
  submit.className = "primary";
  form.append(submit, status);
  status.setAttribute("aria-live", "polite");
  form.onsubmit = async event => {
    event.preventDefault();
    if (submit.disabled) return;
    form.inert = true;
    submit.disabled = true;
    status.textContent = "";
    try {
      await save({
        ...readRequirements(),
        ...readPay(),
        ...readLocation(),
        relocation: relocation?.checked ?? false,
      });
      status.textContent = t.saved;
    } catch (error) { status.textContent = error instanceof Error ? error.message : String(error); }
    finally { submit.disabled = false; form.inert = false; }
  };
  details.append(form);
  return details;
}

export async function renderFit({content, invoke, lang, isCurrent, id}) {
  const t = words[lang] ?? words.ru;
  const data = await invoke("get_fit", {id});
  if (!isCurrent()) return;
  if (data.description) {
    const description = el("section");
    description.className = "card vacancy-report-description";
    description.append(el("h2", t.description), vacancyText("p", data.description, {invoke, lang}));
    const reportSummary = content.querySelector(".summary") ?? content.querySelector("h1");
    if (reportSummary) reportSummary.after(description);
    else content.prepend(description);
  }
  const scores = el("section");
  scores.className = "card fit-scores";
  showScores(scores, data, t, lang);
  content.append(scores);
  const editors = el("div");
  editors.className = "fit-editors";
  content.append(editors);
  let revision = 0;
  for (const profile of [true, false]) {
    editors.append(conditionsEditor(profile ? data.profile : data.vacancy, profile, t, lang, async item => {
      await invoke("save_fit", {id: profile ? null : id, item});
      if (isCurrent()) {
        const current = ++revision;
        const updated = await invoke("get_fit", {id});
        if (isCurrent() && current === revision) showScores(scores, updated, t, lang);
      }
    }));
  }
}
