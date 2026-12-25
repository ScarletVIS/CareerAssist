import {providerError, providerNames} from "./ai-draft.mjs";
import {setSelectOptions, setSelectDisabled, setSelectValue} from "./paged-select.mjs";
import {vacancyAnalysisOptions} from "./vacancy-analysis.mjs";

const MAX_FILE_BYTES = 5 * 1024 * 1024;
const MAX_SOURCE_CHARS = 32_000;
const fields = {
  name:["Имя", "First name"], familyName:["Фамилия", "Last name"],
  role:["Роль", "Role"], location:["Город или регион", "City or region"],
  summary:["О себе", "About me", "textarea"], country:["Код страны", "Country code"],
  months:["Стаж в месяцах", "Months of experience", "number"],
  skills:["Навыки (по одному на строку)", "Skills (one per line)", "skills"],
  title:["Название", "Title"], company:["Компания", "Company"],
  description:["Описание", "Description", "textarea"],
  startMonth:["Месяц начала", "Start month", "month"], endMonth:["Месяц окончания", "End month", "month"],
  ongoing:["Продолжается", "Ongoing", "checkbox"],
  employment:["Занятость", "Employment", "employment"], workFormat:["Формат работы", "Work arrangement", "workFormat"],
  workplaceKey:["Место работы", "Workplace", "link"], projectKey:["Проект", "Project", "link"],
  teamSize:["Размер команды", "Team size", "number"],
  action:["Действия", "Actions", "textarea"], result:["Результат", "Outcome", "textarea"],
  problem:["Задача или проблема", "Task or problem", "textarea"],
  mistake:["Ошибка", "Mistake", "textarea"], lesson:["Вывод", "Lesson", "textarea"],
  kind:["Тип контакта", "Contact type", "contact"], value:["Адрес или номер", "Address or number"],
  primary:["Основной контакт", "Primary contact", "checkbox"],
  institution:["Учебное заведение", "Institution"], degree:["Степень", "Degree"],
  specialty:["Специальность", "Field of study"],
  startDate:["Дата начала", "Start date", "date"], endDate:["Дата окончания", "End date", "date"],
  code:["Код языка", "Language code"], languageLevel:["Уровень языка", "Language level", "language"],
  certificate:["Сертификат", "Certificate"], level:["Грейд", "Seniority", "grade"],
};
const options = {
  employment:[
    ["fullTime", "Полная", "Full-time"], ["partTime", "Частичная", "Part-time"],
    ["contract", "Контракт", "Contract"], ["freelance", "Фриланс", "Freelance"],
    ["internship", "Стажировка", "Internship"],
  ],
  workFormat:[["remote", "Удалённо", "Remote"], ["hybrid", "Гибрид", "Hybrid"], ["office", "Офис", "Office"]],
  contact:[
    ["email", "Эл. почта", "Email"], ["phone", "Телефон", "Phone"], ["telegram", "Telegram"], ["linkedin", "LinkedIn"],
    ["github", "GitHub"], ["website", "Сайт", "Website"], ["other", "Другое", "Other"],
  ],
  grade:[
    ["intern", "Стажёр", "Intern"], ["junior", "Junior"], ["middle", "Middle"], ["senior", "Senior"],
    ["lead", "Lead"], ["principal", "Principal"],
  ],
  language:[["native", "Родной", "Native"], ...["a1", "a2", "b1", "b2", "c1", "c2"].map(level => [level, level.toUpperCase()])],
};
const profileFields = ["name", "familyName", "role", "location", "country", "summary", "months", "skills"];
const profileLists = [
  ["contacts", "Контакты", "Contacts", ["kind", "value", "primary"], "value"],
  ["education", "Образование", "Education", ["institution", "degree", "specialty", "startDate", "endDate"], "institution"],
  ["languages", "Языки", "Languages", ["code", "languageLevel", "certificate"], "code"],
  ["positions", "Желаемые должности", "Target roles", ["title", "level"], "title"],
];
const dates = ["startMonth", "endMonth", "ongoing"];
const sections = [
  ["workplaces", "Места работы", "Workplaces", ["title", "company", "description", ...dates, "employment", "workFormat", "skills"]],
  ["projects", "Проекты", "Projects", ["title", "description", "role", "workplaceKey", ...dates, "teamSize", "skills"]],
  ["achievements", "Достижения", "Achievements", ["title", "description", "workplaceKey", "projectKey", "skills"]],
  ["cases", "Кейсы", "Cases", ["title", "problem", "action", "result", "mistake", "lesson", "workplaceKey", "projectKey", "skills"]],
];

function node(tag, text, className) {
  const el = document.createElement(tag);
  if (text != null) el.textContent = text;
  if (className) el.className = className;
  return el;
}

function action(text, className) {
  const button = node("button", text, className);
  button.type = "button";
  return button;
}

function label(text, control, className) {
  const el = node("label", text, className);
  el.append(control);
  return el;
}

function choice(text, checked = true) {
  const checkbox = node("input");
  checkbox.type = "checkbox";
  checkbox.checked = checked;
  const control = label(null, checkbox, "intake-choice");
  control.append(node("span", text));
  return {control, checkbox};
}

function group(parent, title) {
  const section = node("fieldset", null, "profile-section");
  section.append(node("legend", title));
  parent.append(section);
  return section;
}

function recordName(item) {
  return [item.title, item.company, item.startMonth].filter(Boolean).join(" · ");
}

function field(parent, key, value, tr, links, compact = false) {
  const [ru, en, type = "text"] = fields[key];
  const name = key === "languageLevel" ? "level" : key;
  let input, read;
  if (type === "textarea" || type === "skills") {
    input = node("textarea");
    input.rows = type === "skills" ? 2 : 3;
    input.value = type === "skills" ? (value ?? []).join("\n") : value ?? "";
    read = type === "skills"
      ? () => input.value.split(/\r?\n/u).map(s => s.trim()).filter(Boolean)
      : () => input.value.trim();
  } else if (type === "link" || options[type]) {
    input = node("select");
    read = () => input.value;
  } else {
    input = node("input");
    input.type = type;
    if (type === "checkbox") {
      input.checked = Boolean(value);
      read = () => input.checked;
    } else {
      input.value = value ?? "";
      read = () => input.value.trim();
      if (type === "number") {
        input.min = name === "teamSize" ? "1" : "0";
        input.step = "1";
        input.max = "4294967295";
        read = () => input.value === "" ? undefined : input.valueAsNumber;
      }
    }
  }
  if (compact) {
    input.setAttribute("aria-label", tr(ru, en));
    parent.append(input);
  } else if (type === "checkbox") {
    const control = label(null, input, "intake-choice");
    control.append(node("span", tr(ru, en)));
    parent.append(control);
  } else {
    parent.append(label(tr(ru, en), input));
  }
  if (type === "link" || options[type]) {
    const entries = type === "link" ? links.entriesFor(value)
      : options[type].map(([id, ru, en = ru]) => [id, tr(ru, en)]);
    setSelectOptions(input, [["", tr("Не указано", "Unspecified")], ...entries],
      {label:tr(ru, en), lang:tr("ru", "en"), value:value ?? "", source:links?.source});
  }
  return {name, input, read};
}

function record(parent, item, keys, title, required, tr, {links = {}, expanded = false, projectOwner, syncLinks} = {}) {
  const container = node("article", null, "cv-import-record");
  const {control, checkbox} = choice(title);
  container.append(control);
  parent.append(container);
  const details = node("details");
  details.open = expanded;
  details.append(node("summary", tr("Просмотреть и исправить", "Review and edit"), "detail-disclosure"));
  const inputs = keys.map(key => field(details, key, item[key === "languageLevel" ? "level" : key], tr, links[key]));
  for (const binding of inputs) binding.input.required = required.includes(binding.name);
  const project = inputs.find(({name}) => name === "projectKey")?.input;
  const workplace = inputs.find(({name}) => name === "workplaceKey")?.input;
  let directWorkplace = workplace?.value;
  const syncLink = project && workplace ? () => {
    if (!workplace.disabled) directWorkplace = workplace.value;
    const owner = projectOwner(project.value);
    setSelectDisabled(workplace, owner !== undefined);
    const key = owner ?? directWorkplace;
    setSelectValue(workplace, key, links.workplaceLabel(key, project.value));
  } : undefined;
  if (syncLink) project.onchange = syncLink;
  else if (workplace) workplace.onchange = syncLinks;
  container.append(details);
  return {
    checkbox, workplace, syncLink, read() {
      if (!checkbox.checked) return null;
      const itemValues = {};
      for (const {name, input, read} of inputs) {
        const value = read();
        if (!input.validity.valid || (input.required && !value)) {
          details.open = true;
          input.reportValidity();
          if (input.validity.valid) input.focus();
          return undefined;
        }
        if (value !== undefined) itemValues[name] = value;
      }
      if (item.key !== undefined) itemValues.key = item.key;
      return itemValues;
    },
  };
}

function chatRecords(draft, matches, saved) {
  const savedKey = (kind, key) => key && saved.get(matches[kind]?.[key])?.key;
  const records = {};
  for (const [kind] of sections) {
    // Suggestions use the original indices, before matched cards are removed.
    records[kind] = (draft[kind] ?? []).flatMap((item, index) => {
      if (savedKey(kind, item.key)) return [];
      const suggested = matches.suggestedLinks?.[kind]?.[index];
      const workplace = item.workplaceKey || suggested?.workplaceKey;
      const project = item.projectKey || suggested?.projectKey;
      return [{
        ...item,
        workplaceKey:savedKey("workplaces", workplace) ?? workplace,
        projectKey:savedKey("projects", project) ?? project,
      }];
    });
  }
  return records;
}

export async function buildChatReview(parent, draft, tr, onSelectionChange, matches, load) {
  const pinned = new Map(matches.choices.map(item => [item.id, item]));
  const cards = chatRecords(draft, matches, pinned);
  const hasProjectField = cards.achievements.length || cards.cases.length;
  const [workplace, project] = await Promise.all([
    (hasProjectField || cards.projects.length) && load("workplace", "", null),
    hasProjectField && load("project", "", null),
  ]);
  return buildImportReview(parent, cards, tr, onSelectionChange, {matches, pinned, load, workplace, project});
}

function linkCatalog(kind, local, chat, saved) {
  const draft = local.map(item => [item.key, recordName(item)]);
  const entry = item => [item.key, recordName(kind === "project"
    ? {...item, company:item.ownerCompany ?? chat.pinned.get(item.workplaceId)?.company ?? item.company}
    : item)];
  const first = chat?.[kind];
  for (const item of first?.items ?? []) {
    if (!saved.has(item.key)) saved.set(item.key, item);
  }
  // Pin only this field's selection. Other matches belong to the draft and
  // could otherwise duplicate an entire later page of the dropdown.
  const entries = [...draft, ...(first?.items ?? []).map(entry)];
  function entriesFor(value) {
    const selected = saved.get(value);
    if (selected?.kind !== kind || entries.some(([key]) => key === value)) return entries;
    return [entry(selected), ...entries];
  }
  if (!first?.more) return {entriesFor};
  // Keep the record for a later page only while visible or explicitly selected.
  const records = new WeakMap();
  const source = {
    before:first.before,
    async load(query, before) {
      const page = await chat.load(kind, query, before);
      const rows = page.items.map(item => {
        const row = entry(item);
        records.set(row, item);
        return row;
      });
      if (query && before == null) {
        const normalize = text => text.normalize("NFKC").toLowerCase().trim().replace(/\s+/gu, " ");
        const term = normalize(query);
        rows.unshift(...draft.filter(([, label]) => normalize(label).includes(term)));
      }
      return {entries:rows, before:page.before, more:page.more};
    },
    remember(row) {
      const item = records.get(row);
      if (item) saved.set(item.key, item);
    },
  };
  return {entriesFor, source};
}

function buildImportReview(parent, cards, tr, onSelectionChange, chat) {
  const profile = cards.profile ?? {};
  const settings = Object.keys(profile).some(key => Array.isArray(profile[key]) ? profile[key].length : profile[key] != null && profile[key] !== "");
  const saved = new Map((chat?.matches.choices ?? []).map(item => [item.key, item]));
  const links = {
    workplaceKey:linkCatalog("workplace", cards.workplaces ?? [], chat, saved),
    projectKey:linkCatalog("project", cards.projects ?? [], chat, saved),
    workplaceLabel(key, project) {
      return saved.has(key) ? recordName(saved.get(key)) : saved.get(project)?.ownerLabel;
    },
  };
  const checks = [];
  const linkedRecords = [];
  const workplaces = new Map();
  const projects = new Map();
  const workplaceSelected = key => saved.get(key)?.kind === "workplace" || workplaces.get(key)?.checked;
  function projectOwner(key) {
    const item = saved.get(key);
    if (item?.kind === "project") return item.ownerKey ?? chat.pinned.get(item.workplaceId)?.key ?? "";
    const project = projects.get(key);
    if (!project?.checkbox.checked) return undefined;
    const owner = project.workplace.value;
    return workplaceSelected(owner) ? owner : "";
  }
  const syncLinks = () => { for (const syncLink of linkedRecords) syncLink(); };
  const bind = reader => {
    checks.push(reader.checkbox);
    if (reader.syncLink) linkedRecords.push(reader.syncLink);
    reader.checkbox.onchange = () => { syncLinks(); onSelectionChange(); };
    return reader;
  };
  const basic = [];
  const lists = [];
  if (settings) {
    const identity = group(parent, tr("Профиль", "Profile"));
    identity.append(node("small", tr(
      "Импорт заполнит пустые поля профиля и добавит новые записи в списки.",
      "Import fills in blank profile fields and adds new entries to lists.",
    )));
    for (const key of profileFields) {
      const value = profile[key];
      if (value == null || value === "" || (Array.isArray(value) && !value.length)) continue;
      const [ru, en] = fields[key];
      const wrapper = node("div");
      const {checkbox, control} = choice(tr(ru, en));
      checkbox.setAttribute("aria-label", tr(`Импортировать поле «${ru}»`, `Import ${en.toLowerCase()}`));
      wrapper.append(control);
      const binding = field(wrapper, key, value, tr, undefined, true);
      basic.push(bind({checkbox, ...binding}));
      identity.append(wrapper);
    }
    for (const [key, ru, en, keys, required] of profileLists) {
      const items = profile[key] ?? [];
      if (!items.length) continue;
      const section = group(identity, tr(ru, en));
      lists.push([key, items.map(item => bind(record(section, item, keys, item[required], [required], tr)))]);
    }
  }
  const entries = [];
  const expand = chat && sections.reduce((count, [key]) => count + (cards[key]?.length ?? 0), 0) === 1;
  for (const [key, ru, en, keys] of sections) {
    const items = cards[key] ?? [];
    if (!items.length) continue;
    const section = group(parent, tr(ru, en));
    const required = key === "workplaces" ? ["title", "company"] : ["title"];
    const records = items.map(item => {
      const entry = bind(record(section, item, keys, recordName(item), required, tr, {
        links, expanded:expand, projectOwner, syncLinks,
      }));
      if (key === "workplaces") workplaces.set(item.key, entry.checkbox);
      if (key === "projects") projects.set(item.key, entry);
      return entry;
    });
    entries.push([key, records]);
  }
  syncLinks();

  return {
    empty:checks.length === 0,
    hasSelection: () => checks.some(check => check.checked),
    matches(selected) {
      const used = new Set([...selected.projects, ...selected.achievements, ...selected.cases]
        .flatMap(item => [item.workplaceKey, item.projectKey]));
      const {workplaces, projects} = chat.matches;
      const choices = [...saved.values()].filter(item => used.has(item.key))
        .map(({ownerKey, ownerLabel, ownerCompany, ...item}) => item);
      return {workplaces, projects, choices};
    },
    read() {
      const result = {profile:{}, workplaces:[], projects:[], achievements:[], cases:[]};
      for (const {checkbox, name, input, read} of basic) {
        if (!checkbox.checked) continue;
        if (!input.reportValidity()) return null;
        const value = read();
        if (value !== undefined) result.profile[name] = value;
      }
      for (const [target, collections] of [[result.profile, lists], [result, entries]]) {
        for (const [key, records] of collections) {
          const values = records.map(entry => entry.read());
          if (values.includes(undefined)) return null;
          target[key] = values.filter(Boolean);
        }
      }
      for (const item of result.projects) {
        if (!workplaceSelected(item.workplaceKey)) delete item.workplaceKey;
      }
      for (const item of [...result.achievements, ...result.cases]) {
        if (projectOwner(item.projectKey) === undefined) delete item.projectKey;
        if (item.projectKey || !workplaceSelected(item.workplaceKey)) delete item.workplaceKey;
      }
      return result;
    },
  };
}

export function openCvImport({lang, invoke, aiPreferences, afterImport, notice}) {
  const tr = (ru, en) => lang === "en" ? en : ru;
  const t = {
    heading:tr("Импорт CV", "Import CV"),
    source:tr("Резюме", "CV source"),
    file:tr("Файл PDF, DOCX, TXT или Markdown", "PDF, DOCX, TXT or Markdown file"),
    input:tr("Текст резюме", "CV text"),
    placeholder:tr("Вставьте текст или загрузите файл", "Paste text or choose a file"),
    setup:tr("Подключите провайдера ИИ в настройках.", "Connect an AI provider in Settings."),
    analyze:tr("Разобрать резюме", "Analyze CV"),
    save:tr("Импортировать выбранное", "Import selected"),
    close:tr("Закрыть", "Close"),
    reading:tr("Извлекаем текст из файла…", "Extracting text from the file…"),
    analyzing:tr("Разбираем резюме…", "Analyzing the CV…"),
    saving:tr("Сохраняем выбранные данные…", "Saving selected data…"),
    ready:tr("Проверьте поля и отметьте данные для импорта.", "Review the fields and select what to import."),
    empty:tr("Модель не нашла данных для импорта. Проверьте текст и попробуйте ещё раз.", "The model found no data to import. Check the text and try again."),
    required:tr("Добавьте текст резюме.", "Enter the CV text."),
    tooLong:tr("Сократите текст до 32 000 символов.", "Shorten the text to 32,000 characters."),
    tooBig:tr("Выберите файл размером до 5 МБ.", "Choose a file up to 5 MB."),
    incomplete:tr("Заполните обязательные поля выбранных записей.", "Fill in the required fields of the selected records."),
  };
  const dialog = node("dialog");
  dialog.id = "cv-import-dialog";
  dialog.className = "import-review-dialog";
  dialog.setAttribute("aria-labelledby", "cv-import-heading");
  const heading = node("h2", t.heading);
  heading.id = "cv-import-heading";
  const source = node("details", null, "cv-import-source");
  source.open = true;
  const sourcePanel = node("div", null, "workspace-form");
  const file = node("input");
  file.type = "file";
  file.accept = ".pdf,.docx,.txt,.md,.markdown";
  const input = node("textarea");
  input.rows = 8;
  input.placeholder = t.placeholder;
  const prefs = typeof aiPreferences === "function" ? aiPreferences() : aiPreferences;
  const provider = vacancyAnalysisOptions(prefs);
  const hint = node("small", !provider ? t.setup : provider.provider === "ollama"
    ? tr("Текст резюме, включая контакты, получит локальная модель Ollama.",
      "The local Ollama model receives the CV text, including any contact details.")
    : tr(`Текст резюме, включая контакты, будет отправлен в ${providerNames[provider.provider]}.`,
      `The CV text, including any contact details, is sent to ${providerNames[provider.provider]}.`));
  const analyze = action(t.analyze, "primary");
  const sourceActions = node("div", null, "actions");
  sourceActions.append(analyze);
  sourcePanel.append(label(t.file, file), label(t.input, input), hint, sourceActions);
  source.append(node("summary", t.source), sourcePanel);
  const errors = node("p", null, "workspace-error");
  errors.setAttribute("role", "alert");
  const status = node("p", null, "cv-import-status");
  status.setAttribute("role", "status");
  const review = node("section", null, "cv-import-review workspace-form");
  review.tabIndex = -1;
  review.setAttribute("aria-label", tr("Данные для импорта", "Data to import"));
  review.hidden = true;
  const save = action(t.save, "primary");
  const close = action(t.close);
  const footer = node("footer");
  footer.append(close, save);
  const body = node("div", null, "import-dialog-content");
  body.append(source, status, review);
  dialog.append(heading, body, errors, footer);
  document.body.append(dialog);

  let revision = 0, reading = false, analyzing = false, saving = false, proposal;
  function sync() {
    analyze.disabled = !provider || reading || analyzing || saving;
    save.hidden = !proposal;
    save.disabled = saving || reading || analyzing || !proposal?.hasSelection();
    close.disabled = saving;
    source.inert = saving;
    review.inert = saving;
  }
  function clearReview() {
    proposal = undefined;
    review.replaceChildren();
    review.hidden = true;
    status.textContent = "";
    errors.textContent = "";
  }
  input.oninput = () => {
    revision++;
    reading = false;
    clearReview();
    sync();
  };
  file.onchange = async () => {
    const selected = file.files[0];
    file.value = "";
    if (!selected || !dialog.open || saving) return;
    const current = ++revision;
    errors.textContent = "";
    if (selected.size > MAX_FILE_BYTES) {
      reading = false;
      if (!proposal) status.textContent = "";
      errors.textContent = t.tooBig;
      sync();
      return;
    }
    reading = true;
    clearReview();
    status.textContent = t.reading;
    sync();
    try {
      const bytes = Array.from(new Uint8Array(await selected.arrayBuffer()));
      if (!dialog.open || current !== revision) return;
      const extracted = await invoke("read_cv_file", {name:selected.name, bytes});
      if (!dialog.open || current !== revision) return;
      input.value = extracted;
      input.focus();
    } catch (cause) {
      if (dialog.open && current === revision) errors.textContent = providerError(cause, lang);
    } finally {
      if (dialog.open && current === revision) {
        reading = false;
        status.textContent = "";
        sync();
      }
    }
  };
  analyze.onclick = async () => {
    if (analyze.disabled || !dialog.open) return;
    const text = input.value.trim();
    clearReview();
    if (!text || Array.from(text).length > MAX_SOURCE_CHARS) {
      errors.textContent = text ? t.tooLong : t.required;
      input.focus();
      return;
    }
    const current = revision;
    analyzing = true;
    status.textContent = t.analyzing;
    sync();
    try {
      const draft = await invoke("ai_parse_cv", {...provider, text});
      if (!dialog.open || current !== revision) return;
      proposal = buildImportReview(review, draft, tr, sync);
      if (!proposal.hasSelection()) {
        clearReview();
        errors.textContent = t.empty;
        return;
      }
      review.hidden = false;
      source.open = false;
      status.textContent = t.ready;
      review.focus();
    } catch (cause) {
      if (dialog.open && current === revision) {
        clearReview();
        errors.textContent = providerError(cause, lang);
      }
    } finally {
      analyzing = false;
      if (dialog.open) sync();
    }
  };
  save.onclick = async () => {
    if (save.disabled || !dialog.open) return;
    errors.textContent = "";
    const draft = proposal.read();
    if (!draft) {
      errors.textContent = t.incomplete;
      return;
    }
    saving = true;
    status.textContent = t.saving;
    sync();
    let result;
    try {
      result = await invoke("apply_cv_import", {draft});
    } catch (cause) {
      errors.textContent = providerError(cause, lang);
      status.textContent = "";
      saving = false;
      sync();
      return;
    }
    dialog.close();
    notice?.([
      tr(`Добавлено записей — ${result.added}`, `Records added — ${result.added}`),
      result.existing ? tr(`уже есть — ${result.existing}`, `already present — ${result.existing}`) : "",
      result.profileUpdated ? tr("профиль дополнен", "profile updated") : "",
    ].filter(Boolean).join(" · "));
    try {
      await afterImport?.(result);
    } catch (cause) {
      notice?.(providerError(cause, lang));
    }
  };
  close.onclick = () => { if (!saving) dialog.close(); };
  dialog.oncancel = event => { if (saving) event.preventDefault(); };
  dialog.onclose = () => dialog.remove();
  sync();
  dialog.showModal();
}
