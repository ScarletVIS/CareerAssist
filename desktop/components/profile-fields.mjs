import {setSelectOptions} from "./paged-select.mjs";

const words = {
  ru: {
    identity: "Личные данные", name: "Имя", familyName: "Фамилия", role: "Профессиональный заголовок",
    summary: "Коротко о себе", country: "Страна (две латинские буквы)", location: "Город или регион",
    years: "Полных лет опыта", months: "Дополнительно месяцев", writingForm: "Как писать о вас по-русски",
    masculine: "Мужской род", feminine: "Женский род", neutral: "Без указания рода",
    search: "Что ищу", workFormat: "Предпочитаемые форматы работы", employment: "Занятость",
    remote: "Удалённо", hybrid: "Гибрид", office: "Офис",
    fullTime: "Полная", partTime: "Частичная", contract: "Контракт", freelance: "Фриланс", internship: "Стажировка",
    searchCountries: "Страны поиска (коды через запятую)", visaStatus: "Визовый статус",
    relocation: "Готовность к переезду", pay: "Оплата", salary: "Минимальная сумма", desiredSalary: "Желаемая сумма",
    currency: "Валюта", period: "Период", hour: "В час", month: "В месяц", year: "В год", salaryNet: "Суммы на руки",
    positions: "Желаемые должности", title: "Должность", level: "Уровень", seniority: "Грейд для сравнения с вакансиями",
    contacts: "Контакты", kind: "Тип контакта", value: "Адрес или номер", primary: "Основной контакт",
    email: "Эл. почта", phone: "Телефон", website: "Сайт", other: "Другое",
    languages: "Языки", code: "Код языка", native: "Родной", certificate: "Сертификат",
    education: "Образование", institution: "Учебное заведение", degree: "Степень", specialty: "Специальность",
    startDate: "Начало обучения", endDate: "Окончание обучения", add: "Добавить", remove: "Удалить", optional: "Не указано",
  },
  en: {
    identity: "Personal details", name: "First name", familyName: "Last name", role: "Professional headline",
    summary: "About me", country: "Country (two-letter code)", location: "City or region",
    years: "Full years of experience", months: "Additional months", writingForm: "Preferred wording in Russian",
    masculine: "Masculine", feminine: "Feminine", neutral: "Gender-neutral",
    search: "Job preferences", workFormat: "Preferred work arrangements", employment: "Employment",
    remote: "Remote", hybrid: "Hybrid", office: "Office",
    fullTime: "Full-time", partTime: "Part-time", contract: "Contract", freelance: "Freelance", internship: "Internship",
    searchCountries: "Search countries (comma-separated codes)", visaStatus: "Visa status",
    relocation: "Willing to relocate", pay: "Pay expectations", salary: "Minimum pay", desiredSalary: "Desired pay",
    currency: "Currency", period: "Pay period", hour: "Hourly", month: "Monthly", year: "Yearly", salaryNet: "Amounts are take-home pay",
    positions: "Desired positions", title: "Job title", level: "Level", seniority: "Seniority for vacancy comparison",
    contacts: "Contacts", kind: "Contact type", value: "Address or number", primary: "Primary contact",
    email: "Email", phone: "Phone", website: "Website", other: "Other",
    languages: "Languages", code: "Language code", native: "Native", certificate: "Certificate",
    education: "Education", institution: "Institution", degree: "Degree", specialty: "Field of study",
    startDate: "Start date", endDate: "End date", add: "Add", remove: "Remove", optional: "Unspecified",
  },
};
const grades = ["intern", "junior", "middle", "senior", "lead", "principal"];
const labels = {telegram: "Telegram", linkedin: "LinkedIn", github: "GitHub"};
const employmentTypes = ["fullTime", "partTime", "contract", "freelance", "internship"];
const number = input => input.value === "" ? null : input.valueAsNumber;

function el(tag, text, cls) {
  const node = document.createElement(tag);
  if (text != null) node.textContent = text;
  if (cls) node.className = cls;
  return node;
}

export function profileFields(personalColumn, preferenceColumn, profile, fit, lang) {
  const t = words[lang] ?? words.ru;
  const details = profile.details ?? {};
  function group(key, parent) {
    const section = el("fieldset", null, "profile-section");
    section.append(el("legend", t[key]));
    parent.append(section);
    return section;
  }
  function grid(parent) {
    const fields = el("div", null, "workspace-fields");
    parent.append(fields);
    return fields;
  }
  function field(parent, key, node) {
    const label = el("label", t[key]);
    label.append(node);
    parent.append(label);
    return node;
  }
  function input(parent, key, value, attrs = {}) {
    const node = field(parent, key, el("input"));
    Object.assign(node, attrs);
    node.value = value ?? "";
    return node;
  }
  function quantity(parent, key, value, max = 4294967295) {
    return input(parent, key, value, {type: "number", min: "0", max: String(max), step: "1"});
  }
  function select(parent, key, value, options, optional = true) {
    const node = field(parent, key, el("select"));
    const entries = options.map(opt => {
      const title = t[opt] ?? labels[opt] ?? (grades.includes(opt) ? opt[0].toUpperCase() + opt.slice(1) : opt.toUpperCase());
      return [opt, title];
    });
    if (optional) entries.unshift(["", t.optional]);
    setSelectOptions(node, entries, {label: t[key], lang, value: value ?? ""});
    return node;
  }
  function check(parent, key, checked) {
    const label = el("label", null, "profile-check");
    const box = el("input");
    box.type = "checkbox";
    box.checked = Boolean(checked);
    label.append(box, document.createTextNode(t[key]));
    parent.append(label);
    return box;
  }
  function rows(parent, key, items, createRow) {
    const section = group(key, parent);
    const list = el("div", null, "profile-rows");
    const readers = new Map();
    const add = el("button", t.add);
    add.type = "button";
    add.setAttribute("aria-label", t[key] + " — " + t.add);
    function insert(item = {}, focus = false) {
      const row = el("div", null, "profile-row");
      const fields = grid(row);
      const read = createRow(fields, item);
      const remove = el("button", t.remove);
      remove.type = "button";
      remove.setAttribute("aria-label", t[key] + " — " + t.remove);
      remove.onclick = () => {
        readers.delete(row);
        row.remove();
        add.focus();
      };
      readers.set(row, read);
      row.append(remove);
      list.append(row);
      if (focus) fields.querySelector("input,select")?.focus();
    }
    add.onclick = () => insert({}, true);
    for (const item of items ?? []) insert(item);
    section.append(list, add);
    return () => [...readers.values()].map(read => read());
  }

  const identity = group("identity", personalColumn);
  const names = grid(identity);
  const name = input(names, "name", profile.name);
  const family = input(names, "familyName", details.familyName);
  const role = input(identity, "role", profile.role);
  const summary = field(identity, "summary", el("textarea"));
  summary.rows = 3;
  summary.value = profile.summary;
  const personal = grid(identity);
  const country = input(personal, "country", details.country, {pattern: "[A-Za-z]{2}", placeholder: "DE"});
  const city = input(personal, "location", profile.location);
  const years = quantity(personal, "years", fit.months == null ? null : Math.floor(fit.months / 12), Math.floor(4294967295 / 12));
  const months = quantity(personal, "months", fit.months == null ? null : fit.months % 12, 11);
  const writing = select(identity, "writingForm", details.writingForm, ["masculine", "feminine", "neutral"]);

  const search = group("search", preferenceColumn);
  const preferences = grid(search);
  const work = input(preferences, "workFormat", profile.workFormat, {placeholder: [t.remote, t.hybrid, t.office].join(", ")});
  const seniority = select(preferences, "seniority", fit.seniority, grades);
  const countries = input(preferences, "searchCountries", details.searchCountries?.join(", "), {placeholder: "DE, NL"});
  const visa = input(preferences, "visaStatus", details.visaStatus);
  const employment = group("employment", search);
  const choices = el("div", null, "actions");
  employment.append(choices);
  const types = employmentTypes.map(key => [key, check(choices, key, details.employment?.includes(key))]);
  const relocation = check(search, "relocation", fit.relocation);

  const pay = group("pay", preferenceColumn);
  const amounts = grid(pay);
  const minimum = quantity(amounts, "salary", fit.salary);
  const desired = quantity(amounts, "desiredSalary", details.desiredSalary);
  const currency = input(amounts, "currency", fit.currency, {pattern: "[A-Za-z]{3}", placeholder: "USD"});
  const period = select(amounts, "period", fit.period, ["hour", "month", "year"]);
  const net = check(pay, "salaryNet", fit.salaryNet);

  const positions = rows(preferenceColumn, "positions", details.positions, (row, item) => {
    const title = input(row, "title", item.title, {required: true});
    const level = select(row, "level", item.level, grades);
    return () => ({title: title.value.trim(), level: level.value});
  });
  const contacts = rows(personalColumn, "contacts", details.contacts, (row, item) => {
    const kind = select(row, "kind", item.kind ?? "email", ["telegram", "linkedin", "github", "email", "phone", "website", "other"], false);
    const value = input(row, "value", item.value, {required: true});
    const primary = check(row, "primary", item.primary);
    primary.name = "primaryContact";
    primary.onchange = () => {
      if (primary.checked) {
        for (const box of personalColumn.querySelectorAll('input[name="primaryContact"]')) box.checked = box === primary;
      }
    };
    return () => ({kind: kind.value, value: value.value.trim(), primary: primary.checked});
  });
  const languages = rows(preferenceColumn, "languages", fit.languages, (row, item) => {
    const code = input(row, "code", item.code, {required: true, pattern: "[A-Za-z]{2}", placeholder: "en"});
    const level = select(row, "level", item.level, ["a1", "a2", "b1", "b2", "c1", "c2", "native"]);
    const certificate = input(row, "certificate", item.certificate, {placeholder: "IELTS 7.0"});
    return () => ({code: code.value.trim().toLowerCase(), level: level.value, certificate: certificate.value.trim()});
  });
  const education = rows(personalColumn, "education", details.education, (row, item) => {
    const school = input(row, "institution", item.institution, {required: true});
    const degree = input(row, "degree", item.degree);
    const specialty = input(row, "specialty", item.specialty);
    const start = input(row, "startDate", item.startDate, {type: "date"});
    const end = input(row, "endDate", item.endDate, {type: "date", min: start.value});
    start.oninput = () => { end.min = start.value; };
    return () => ({institution: school.value.trim(), degree: degree.value.trim(), specialty: specialty.value.trim(),
      startDate: start.value, endDate: end.value});
  });

  return () => ({
    item: {
      name: name.value, role: role.value, summary: summary.value, location: city.value, workFormat: work.value,
      details: {
        familyName: family.value.trim(), country: country.value.trim().toUpperCase(), writingForm: writing.value,
        employment: types.filter(([, box]) => box.checked).map(([key]) => key),
        searchCountries: countries.value.toUpperCase().split(",").map(s => s.trim()).filter(Boolean),
        visaStatus: visa.value.trim(), desiredSalary: number(desired), positions: positions(), contacts: contacts(), education: education(),
      },
    },
    conditions: {
      months: years.value === "" && months.value === "" ? null : Number(years.value) * 12 + Number(months.value),
      seniority: seniority.value, languages: languages(), relocation: relocation.checked,
      salary: number(minimum), currency: currency.value.trim().toUpperCase(), period: period.value, salaryNet: net.checked,
      location: "", workFormat: "",
    },
  });
}
