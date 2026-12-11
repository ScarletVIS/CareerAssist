import {parseVacancies} from "./vacancy-parser.mjs";

const providers = {
  paste: ["Текст или CSV", "Text or CSV"],
  hh: ["hh.ru", "hh.ru"],
  telegram: ["Telegram", "Telegram"],
  linkedin: ["LinkedIn через Apify", "LinkedIn via Apify"],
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

function review(rows, panel, {tr, lang, invoke, isCurrent, refresh, setBusy}, notify) {
  const summary = node("h2", tr("Предпросмотр", "Preview") + " · " + rows.length);
  panel.replaceChildren(summary);
  if (!rows.length) {
    panel.append(node("p", tr("Вакансий по этому запросу нет.", "No vacancies matched this request.")));
    return;
  }
  const controls = node("div", null, "actions");
  const cards = node("div");
  panel.append(controls, cards);
  const entries = rows.map(item => {
    const card = node("article", null, "card intake-card");
    const label = node("label", null, "intake-choice");
    const checked = node("input");
    checked.type = "checkbox";
    checked.checked = true;
    label.append(checked, document.createTextNode(item.title));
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
    const skills = field(card, tr("Обязательные навыки через запятую", "Required skills, comma-separated"));
    skills.value = item.skills.join(", ");
    const state = node("p");
    card.append(detail,state);
    cards.append(card);
    return {checked,title,company,url,description,skills,state,card,metadata:item.metadata,done:false};
  });
  const selectAll = checked => entries.forEach(e => { if (!e.done) e.checked.checked = checked; });
  button(controls, tr("Выбрать все", "Select all"), () => selectAll(true));
  button(controls, tr("Снять выбор", "Clear selection"), () => selectAll(false));
  const common = field(controls, tr("Общий навык для выбранных", "Shared skill for selected vacancies"));
  button(controls, tr("Добавить навык", "Add skill"), () => {
    const name = common.value.trim();
    if (!name) return;
    for (const entry of entries.filter(e => e.checked.checked && !e.done)) {
      const names = entry.skills.value.split(",").map(s => s.trim()).filter(Boolean);
      if (!names.some(s => s.toLowerCase() === name.toLowerCase())) names.push(name);
      entry.skills.value = names.join(", ");
    }
    common.value = "";
  });
  let saving = false;
  const save = button(panel, tr("Сохранить выбранные", "Save selected"), async () => {
    if (saving) return;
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
    saving = true;
    setBusy(true);
    panel.inert = true;
    let added = 0, existing = 0, failed = 0;
    try {
      for (const entry of selected) {
        if (!isCurrent()) break;
        const item = {title:entry.title.value, company:entry.company.value, url:entry.url.value,
          description:entry.description.value, skills:entry.skills.value.split(",").map(s => s.trim()).filter(Boolean)};
        if (entry.metadata) item.metadata = entry.metadata;
        try {
          const result = await invoke("save_intake", {item});
          if (result.existing) existing++; else added++;
          entry.state.textContent = result.existing ? tr("Уже в коллекции", "Already in collection") : tr("Сохранено", "Saved");
          entry.checked.checked = false;
          entry.checked.disabled = entry.done = true;
          for (const control of [entry.title,entry.company,entry.url,entry.description,entry.skills]) control.disabled = true;
        } catch (cause) {
          entry.state.textContent = errorText(cause,lang);
          failed++;
        }
      }
      if (added || existing) await refresh();
      if (isCurrent()) notify(tr("Добавлено", "Added") + " · " + added + ", " + tr("уже было", "already present") + " · " + existing +
        ", " + tr("ошибок", "failed") + " · " + failed);
      save.disabled = entries.every(e => e.done);
    } catch (cause) { if (isCurrent()) notify(errorText(cause,lang)); }
    finally { saving = false; setBusy(false); panel.inert = false; }
  }, "primary");
}

const savedKey = "careerassist.publicFeeds";
function readFeeds() {
  try {
    const data = JSON.parse(localStorage.getItem(savedKey) || "[]");
    return Array.isArray(data) ? data.filter(s => typeof s?.name === "string" && typeof s.url === "string") : [];
  } catch { return []; }
}

export function renderIntake({content,toolbar,lang,invoke,back,isCurrent,refresh}) {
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
  form.append(config,action);
  const status = node("p");
  status.setAttribute("role","status");
  const panel = node("section",null,"workspace-form intake-review");
  content.replaceChildren(form,status,panel);
  const notify = message => { status.textContent = message; };
  let generation = 0, busy = false, load;
  function setBusy(value) { busy = value; form.inert = value; }
  function resetPreview() { ++generation; panel.replaceChildren(); notify(""); }
  function configure() {
    resetPreview();
    config.replaceChildren();
    const id = provider.value;
    action.textContent = tr("Загрузить предпросмотр","Load preview");
    const run = (cmd,args) => invoke(cmd,args);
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
      greenhouse: ["https://job-boards.greenhouse.io/company",tr("Страница компании или вакансии Greenhouse","Greenhouse board or job URL")],
      lever: ["https://jobs.lever.co/company",tr("Страница компании или вакансии Lever","Lever board or posting URL")],
      ashby: ["https://jobs.ashbyhq.com/company",tr("Страница компании или вакансии Ashby","Ashby board or posting URL")],
      wwr: ["https://weworkremotely.com/remote-jobs.rss",tr("Лента We Work Remotely","We Work Remotely feed")],
      himalayas: ["https://himalayas.app/jobs/rss",tr("Лента Himalayas","Himalayas feed")],
      custom: ["https://example.org/jobs.xml",tr("Публичная HTTPS-ссылка на RSS, Atom или страницу JobPosting","Public HTTPS URL of an RSS feed, Atom feed or JobPosting page")],
    };
    const input = field(config,hints[id][1],id === "custom" ? "textarea" : "input");
    input.placeholder = hints[id][0]; input.required = true;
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
    if (id === "hh" || id === "linkedin") {
      const contact = id === "hh" ? field(config,tr("Почта разработчика приложения hh.ru","hh.ru application developer email")) : null;
      if (contact) { contact.type="email"; contact.required=true; }
      const token = field(config,id === "hh" ? tr("Токен hh.ru","hh.ru token") : tr("Токен Apify","Apify token"));
      token.type="password"; token.autocomplete="off"; token.required=id==="linkedin";
      config.append(node("small",id === "hh" ? tr("Поиск возвращает выдержки из объявлений. Для полного описания вставьте ссылку на вакансию. При отказе API укажите действующий токен.",
        "Search returns posting snippets. Paste a vacancy URL for its full description. Supply a valid token if the API denies access.") :
        tr("Запуск fast-linkedin-job-scraper расходует средства или кредиты Apify. Предел оплаты событий — 1 USD за запуск. Токен действует только в этой форме.",
        "Running fast-linkedin-job-scraper uses your Apify account funds or credits. The event charge cap is USD 1 per run. The token is used only in this form.")));
      if (id==="linkedin") action.textContent=tr("Запустить сбор в Apify","Run scraper on Apify");
      load = () => run(id==="hh"?"headhunter_vacancies":"linkedin_vacancies",{input:input.value,token:token.value,limit:Number(limit.value),...(contact?{contact:contact.value}:{})});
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
  form.onsubmit = async event => {
    event.preventDefault();
    if (busy) return;
    resetPreview();
    const serial = generation;
    setBusy(true); notify(tr("Готовим предпросмотр…","Preparing preview…"));
    try {
      const result = await load();
      if (!isCurrent() || generation!==serial) return;
      notify(result.message || "");
      review(result.rows ?? result,panel,{tr,lang,invoke,isCurrent,refresh,setBusy},notify);
    } catch (cause) { if (isCurrent() && generation===serial) notify(errorText(cause,lang)); }
    finally { setBusy(false); }
  };
  configure();
}
