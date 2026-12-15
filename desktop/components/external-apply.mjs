import {providerError} from "./ai-draft.mjs";

import {element, button, field, choiceField, generalResumeField, resumeCatalog} from "./application-fields.mjs";

export async function renderExternalApply({content, toolbar, lang, invoke, isCurrent, openSources, openResumes}) {
  const tr = (ru, en) => lang === "en" ? en : ru;
  toolbar.append(element("h1", tr("Автоотклики", "Automatic applications")));
  const [snapshot, sources] = await Promise.all([
    invoke("external_apply_state"), invoke("scheduled_sources"),
  ]);
  if (!isCurrent()) return;
  const rule = snapshot.rule;
  const documents = await resumeCatalog(invoke, rule.resumeId);
  if (!isCurrent()) return;
  let active = rule.enabled;
  let activeSourceId = rule.searchId;
  let writing = false;
  let read = 0;
  const form = element("form", null, "card workspace-form");
  const heading = element("h2", tr("Отправка работодателям", "Apply on employer websites"));
  const state = element("p");
  state.setAttribute("role", "status");
  form.append(heading, state);

  const searches = sources.filter(item => item.provider === "hh" && item.mode === "active");
  const prompt = searches.length ? tr("Выберите поиск", "Choose a search") : tr("Нет активного поиска hh.ru", "No active hh.ru search");
  const search = choiceField(form, tr("Поиск hh.ru", "Scheduled hh.ru search"),
    [["", prompt], ...searches.map(source => [String(source.id), source.name || source.query])],
    {lang, required: true, value: searches.some(source => source.id === rule.searchId) ? rule.searchId : ""});
  form.append(button(tr("Настроить фильтры и расписание поиска", "Manage search filters and schedule"), openSources));

  const resume = generalResumeField(form, documents, rule.resumeId, lang, tr, openResumes);
  form.append(element("p", tr("Выбранная версия заполняет поле резюме или прикрепляется как TXT или DOCX по требованиям формы.",
    "The selected version fills the résumé field or is attached as TXT or DOCX, depending on the form."), "application-summary-note"));

  const contacts = element("div", null, "workspace-fields");
  const name = field(contacts, tr("Имя для отклика", "Applicant name"), "input", {required: true, autocomplete: "name", value: rule.name});
  const email = field(contacts, tr("Электронная почта", "Email address"), "input", {type: "email", required: true, autocomplete: "email", value: rule.email});
  form.append(contacts);
  const limit = field(form, tr("Дневной лимит отправок", "Daily submission limit"), "input", {
    type: "number", min: "1", max: "200", step: "1", required: true, value: String(rule.dailyLimit),
  });
  const origins = field(form, tr("Ограничить отправку сайтами (по одному адресу HTTPS в строке)",
    "Restrict submissions to these sites (one HTTPS origin per line)"), "textarea", {
    rows: 2, placeholder: "https://careers.example.com", value: rule.origins.join("\n"),
  });
  const letter = field(form, tr("Сопроводительное письмо (по желанию)", "Cover letter (optional)"), "textarea", {
    rows: 3, value: rule.letter,
  });
  form.append(element("p", tr("Пока CareerAssist запущен, он отправляет выбранное резюме и контакты через формы по ссылкам из новых вакансий. Пустой список сайтов разрешает любой сайт работодателя, указанный для отклика. Вакансии без подходящей формы попадают в журнал.",
    "While CareerAssist is running, it submits the selected résumé and contact details through forms linked from new vacancies. An empty site list allows any linked employer application site. Vacancies without a supported form appear in the activity log.")));

  const error = element("p", null, "workspace-error");
  error.setAttribute("role", "alert");
  const actions = element("div", null, "actions");
  const saved = element("span");
  saved.setAttribute("role", "status");
  const submit = element("button", null, "primary");
  submit.type = "submit";
  const pause = button(tr("Приостановить", "Pause submissions"), () => update(false));
  actions.append(submit, pause, saved);
  form.oninput = () => { saved.textContent = ""; };
  form.append(error, actions);
  form.onsubmit = event => {
    event.preventDefault();
    return update(true);
  };

  const history = element("section", null, "card application-summary-card");
  history.append(element("h2", tr("Журнал автооткликов", "Submission activity")));
  const list = element("ul", null, "application-summary-list");
  history.append(list);
  const page = element("div", null, "application-summary");
  page.append(form, history);
  content.append(page);
  const statuses = {
    checking: tr("Проверка формы", "Checking form"), pending: tr("Отправка начата", "Submission started"),
    sent: tr("Отправлено", "Sent"), skipped: tr("Пропущено", "Skipped"),
    deferred: tr("Проверка отложена", "Check deferred"),
    uncertain: tr("Отправка не подтверждена", "Submission unconfirmed"),
    hhOnly: tr("Отклик на hh.ru", "Apply on hh.ru"),
  };
  const date = new Intl.DateTimeFormat(lang, {dateStyle: "short", timeStyle: "short"});
  let lastHistory;
  const openError = element("p", null, "workspace-error");
  openError.setAttribute("role", "alert");
  history.append(openError);
  function hhLink(title, vacancyId, response) {
    const link = element("a", title);
    link.href = response ? `https://hh.ru/applicant/vacancy_response?vacancyId=${vacancyId}`
      : `https://hh.ru/vacancy/${vacancyId}`;
    link.target = "_blank";
    link.rel = "noopener noreferrer";
    link.onclick = async event => {
      event.preventDefault();
      openError.textContent = "";
      try {
        await invoke("external_apply_open_hh", {vacancyId, response});
      } catch (cause) {
        if (isCurrent()) openError.textContent = providerError(cause, lang);
      }
    };
    return link;
  }
  function showHistory(entries) {
    const key = JSON.stringify(entries);
    if (key === lastHistory) return;
    lastHistory = key;
    list.replaceChildren();
    if (!entries.length) list.append(element("li", tr("Пока нет проверенных вакансий.", "No vacancies checked yet.")));
    for (const entry of entries) {
      const row = element("li");
      const title = [entry.title, entry.company].filter(Boolean).join(" · ");
      const vacancy = /^https:\/\/hh\.ru\/vacancy\/([1-9]\d*)$/u.exec(entry.hhUrl);
      if (vacancy) {
        row.append(hhLink(title || tr("Открыть вакансию на hh.ru", "Open vacancy on hh.ru"), vacancy[1], false));
      } else row.append(element("strong", title));
      row.append(element("small", `${statuses[entry.status] ?? entry.status} · ${date.format(entry.attemptedAt * 1000)}`));
      if (entry.message) row.append(element("p", providerError(entry.message, lang)));
      if (vacancy && entry.status === "hhOnly") {
        row.append(hhLink(tr("Открыть отклик на hh.ru", "Open application on hh.ru"), vacancy[1], true));
      }
      list.append(row);
    }
  }
  function showMode() {
    const sourceActive = searches.some(source => source.id === activeSourceId);
    state.textContent = !active ? tr("Автоотклики выключены", "Automatic submissions off")
      : sourceActive ? tr("Автоотклики включены", "Automatic submissions enabled")
      : tr("Отправка ожидает включения поиска hh.ru", "Submissions are waiting for the hh.ru search to resume");
    pause.hidden = !active;
    pause.disabled = writing;
    submit.disabled = writing || !searches.length || !resume.available;
    submit.textContent = active ? tr("Сохранить изменения", "Save changes") : tr("Включить автоотклики", "Enable automatic submissions");
  }
  async function update(enable) {
    if (writing || !isCurrent()) return;
    writing = true;
    read++;
    showMode();
    error.textContent = "";
    saved.textContent = "";
    try {
      if (enable) {
        const rule = {enabled: true, searchId: Number(search.value), resumeId: Number(resume.select.value),
          origins: origins.value.split(/\r?\n/u).map(origin => origin.trim()).filter(Boolean),
          dailyLimit: Number(limit.value), name: name.value.trim(), email: email.value.trim(), letter: letter.value.trim()};
        await invoke("external_apply_save", {rule});
        activeSourceId = rule.searchId;
      } else await invoke("external_apply_pause");
      active = enable;
      if (isCurrent() && enable) saved.textContent = tr("Настройки сохранены", "Settings saved");
    } catch (cause) {
      if (isCurrent()) error.textContent = providerError(cause, lang);
    } finally {
      writing = false;
      if (isCurrent()) showMode();
    }
  }
  showMode();
  showHistory(snapshot.history);
  return async () => {
    if (writing || !isCurrent()) return;
    const request = ++read;
    const snapshot = await invoke("external_apply_state");
    if (writing || !isCurrent() || read !== request) return;
    active = snapshot.rule.enabled;
    activeSourceId = snapshot.rule.searchId;
    showMode();
    showHistory(snapshot.history);
  };
}
