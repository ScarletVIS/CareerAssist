const words = {
  ru: {
    heading: "Соответствие вакансии",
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
    offeredPay: "Верхняя граница оплаты до налогов",
    currency: "Код валюты, например RUB",
    period: "Период оплаты",
    city: "Город или регион",
    format: "Формат работы",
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
    native: "Родной",
    note: "В общей оценке навыки имеют вес 40, стаж — 20, остальные компоненты — по 10. Требуемые навыки и языки без записи дают 0 за покрытие. Компоненты без сопоставимых условий исключаются. Оплата сравнивается при совпадении валюты, периода и способа учёта налогов.",
    facts: "из требований есть в профиле или опыте",
    required: "требований",
    langError: "Укажите разные двухбуквенные коды языков."
  },
  en: {
    heading: "Vacancy fit",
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
    offeredPay: "Maximum gross pay offered",
    currency: "Currency code, e.g. USD",
    period: "Pay period",
    city: "City or region",
    format: "Work arrangement",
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
    native: "Native",
    note: "Skills carry a weight of 40, experience 20, and the other components 10 each. Required skills and languages without a profile match contribute zero coverage. Components without comparable conditions are excluded. Pay is compared when currency, period and tax basis match.",
    facts: "required skills found in profile or experience",
    required: "required skills",
    langError: "Use distinct two-letter language codes."
  }
};
const levels = ["a1", "a2", "b1", "b2", "c1", "c2", "native"];
const grades = ["intern", "junior", "middle", "senior", "lead", "principal"];
const components = ["skills", "experience", "language", "location", "salary", "seniority"];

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
function select(parent, label, values, selected, t) {
  const input = control("select", label, parent);
  input.add(new Option(t.optional, ""));
  for (const value of values) input.add(new Option(t[value] ?? value.toUpperCase(), value));
  input.value = selected;
  return input;
}
function button(label, fn) {
  const input = el("button", label);
  input.type = "button";
  input.onclick = fn;
  return input;
}
function formatConditions(c, t) {
  return {
    experience: c.months == null ? "" : `${c.months} ${t.monthsUnit}`,
    language: c.languages.map(({code, level}) => [code.toUpperCase(), t[level] ?? level.toUpperCase()].filter(Boolean).join(" ")).join(", "),
    location: [t[c.workFormat] ?? c.workFormat, c.location, c.relocation ? t.relocation : ""].filter(Boolean).join(" · "),
    salary: c.salary == null ? "" : [String(c.salary), c.currency, t[c.period], c.salaryNet ? t.net : t.gross].filter(Boolean).join(" "),
    seniority: c.seniority,
  };
}
function showScores(container, data, t) {
  const mine = formatConditions(data.profile, t);
  const need = formatConditions(data.vacancy, t);
  mine.skills = `${data.coveredSkills} ${t.facts}`;
  need.skills = `${data.requiredSkills} ${t.required}`;
  const score = value => value == null ? t.unavailable : `${value}%`;
  const table = el("table");
  table.className = "fit-table";
  const header = table.createTHead().insertRow();
  for (const label of [t.component, t.mine, t.need, t.score]) header.append(el("th", label));
  const body = table.createTBody();
  for (const key of components) {
    const row = body.insertRow();
    const label = el("th", t[key]);
    label.scope = "row";
    row.append(label, el("td", mine[key] || t.unknown), el("td", need[key] || t.unknown), el("td", score(data.assessment[key])));
  }
  container.replaceChildren(el("h2", t.heading), el("p", `${t.overall} — ${score(data.assessment.overall)}`), table, el("p", t.note));
}

function conditionsEditor(item, profile, t, save) {
  const details = el("details");
  details.className = "fit-editor";
  details.append(el("summary", profile ? t.profile : t.vacancy));
  const form = el("form");
  form.className = "workspace-form";
  const fields = el("div");
  fields.className = "workspace-fields";
  function number(label, value) {
    const input = control("input", label, fields);
    input.type = "number";
    input.min = "0";
    input.max = "4294967295";
    input.step = "1";
    input.value = value ?? "";
    return input;
  }
  const months = number(t.months, item.months);
  const seniority = select(fields, t.seniority, grades, item.seniority, t);
  const salary = number(profile ? t.wantedPay : t.offeredPay, item.salary);
  const currency = control("input", t.currency, fields);
  currency.value = item.currency;
  currency.pattern = "[A-Za-z]{3}";
  const period = select(fields, t.period, ["hour", "month", "year"], item.period, t);
  let city, format, relocation, net;
  if (profile) {
    net = control("input", t.salaryNet, fields);
    net.type = "checkbox";
    net.checked = item.salaryNet ?? false;
    relocation = control("input", t.relocation, fields);
    relocation.type = "checkbox";
    relocation.checked = item.relocation;
    fields.append(el("p", t.cityHelp));
  } else {
    city = control("input", t.city, fields);
    city.value = item.location;
    format = select(fields, t.format, ["remote", "office", "hybrid"], item.workFormat, t);
  }
  const languages = el("fieldset");
  languages.append(el("legend", t.languages));
  const rows = new Map();
  function addRow(lang = {code: "", level: ""}) {
    const row = el("div");
    row.className = "workspace-fields";
    const code = control("input", t.code, row);
    code.required = true;
    code.pattern = "[A-Za-z]{2}";
    code.value = lang.code;
    const level = select(row, t.level, levels, lang.level, t);
    row.append(button(t.remove, () => { rows.delete(row); row.remove(); }));
    let certificate;
    if (profile) {
      certificate = control("input", t.certificate, row);
      certificate.value = lang.certificate ?? "";
    }
    rows.set(row, {code, level, certificate});
    languages.append(row);
  }
  for (const lang of item.languages) addRow(lang);
  languages.append(button(t.add, () => addRow()));
  const status = el("p");
  status.setAttribute("role", "status");
  const submit = el("button", t.save);
  submit.type = "submit";
  submit.className = "primary";
  form.append(fields, languages, submit, status);
  status.setAttribute("aria-live", "polite");
  form.onsubmit = async event => {
    event.preventDefault();
    if (submit.disabled) return;
    const parsed = [...rows.values()].map(({code, level, certificate}) => ({
      code: code.value.trim().toLowerCase(),
      level: level.value,
      certificate: certificate?.value.trim() ?? "",
    }));
    if (new Set(parsed.map(lang => lang.code)).size !== parsed.length) {
      status.textContent = t.langError;
      return;
    }
    form.inert = true;
    submit.disabled = true;
    status.textContent = "";
    try {
      await save({
        months: months.value === "" ? null : months.valueAsNumber,
        languages: parsed,
        salaryNet: net?.checked ?? false,
        salary: salary.value === "" ? null : salary.valueAsNumber,
        currency: currency.value.trim().toUpperCase(),
        period: period.value,
        seniority: seniority.value,
        location: city?.value.trim() ?? "",
        workFormat: format?.value ?? "",
        relocation: relocation?.checked ?? false,
      });
      status.textContent = t.saved;
    } catch (error) { status.textContent = String(error); }
    finally { submit.disabled = false; form.inert = false; }
  };
  details.append(form);
  return details;
}

export async function renderFit({content, invoke, lang, isCurrent, id}) {
  const t = words[lang] ?? words.ru;
  const data = await invoke("get_fit", {id});
  if (!isCurrent()) return;
  const scores = el("section");
  scores.className = "fit-scores";
  showScores(scores, data, t);
  content.append(scores);
  let revision = 0;
  for (const profile of [true, false]) {
    content.append(conditionsEditor(profile ? data.profile : data.vacancy, profile, t, async item => {
      await invoke("save_fit", {id: profile ? null : id, item});
      if (isCurrent()) {
        const current = ++revision;
        const updated = await invoke("get_fit", {id});
        if (isCurrent() && current === revision) showScores(scores, updated, t);
      }
    }));
  }
}
