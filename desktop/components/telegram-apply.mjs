import {providerError} from "./ai-draft.mjs";
import {element, button, field, choiceField, generalResumeField, resumeCatalog} from "./application-fields.mjs";

function accountSetup(tr, lang, invoke, isCurrent) {
  const section = element("details");
  section.append(element("summary", tr("Подключить аккаунт Telegram", "Connect a Telegram account")));
  const feedback = element("p");
  feedback.setAttribute("role", "status");
  const exportScript = button(tr("Сохранить скрипт настройки", "Save setup script"), async () => {
    exportScript.disabled = true;
    feedback.textContent = "";
    try {
      const saved = await invoke("telegram_apply_export_login");
      if (isCurrent() && saved) feedback.textContent = tr("Скрипт сохранён. Запустите команду ниже из его папки.", "Script saved. Run the command below from its folder.");
    } catch (cause) {
      if (isCurrent()) feedback.textContent = providerError(cause, lang);
    } finally {
      if (isCurrent()) exportScript.disabled = false;
    }
  });
  const verify = button(tr("Проверить подключение", "Check connection"), async () => {
    verify.disabled = true;
    feedback.textContent = tr("Проверяем аккаунт…", "Checking account…");
    try {
      const id = await invoke("telegram_apply_account");
      if (isCurrent()) feedback.textContent = tr(`Подключён аккаунт Telegram №${id}`, `Connected Telegram account #${id}`);
    } catch (cause) {
      if (isCurrent()) feedback.textContent = providerError(cause, lang);
    } finally {
      if (isCurrent()) verify.disabled = false;
    }
  });
  section.append(element("p", tr("Для первого входа сохраните скрипт и запустите его из терминала в папке, куда он сохранён. Нужен Python 3.9 или новее.",
    "For first-time sign-in, save the script and run it in a terminal from the folder where you saved it. Python 3.9 or newer is required.")),
    exportScript, element("pre", "Linux / macOS   python3 telegram-account.py setup\nWindows         py -3 telegram-account.py setup"),
    element("p", tr("Скрипт установит Telethon в локальное окружение CareerAssist. Введите свой API ID и API hash с my.telegram.org, номер телефона, код Telegram и при необходимости пароль двухэтапной проверки в терминале.",
      "The script installs Telethon in CareerAssist’s local environment. Enter your API ID and API hash from my.telegram.org, phone number, Telegram code, and any two-step verification password in the terminal.")),
    verify, feedback);
  return section;
}

export async function renderTelegramApply({content, toolbar, lang, invoke, isCurrent, openSources, openResumes}) {
  const tr = (ru, en) => lang === "en" ? en : ru;
  toolbar.append(element("h1", tr("Автоотклики Telegram", "Telegram applications")));
  const [snapshot, sources] = await Promise.all([
    invoke("telegram_apply_state"), invoke("scheduled_sources"),
  ]);
  if (!isCurrent()) return;
  const {rule} = snapshot;
  const documents = await resumeCatalog(invoke, rule.resumeId);
  if (!isCurrent()) return;
  let active = rule.enabled;
  let activeChannel = rule.channelId;
  let saving = false;
  let generation = 0;

  const form = element("form", null, "card workspace-form");
  const state = element("p");
  state.setAttribute("role", "status");
  form.append(element("h2", tr("Отправка резюме", "Résumé delivery")), state, accountSetup(tr, lang, invoke, isCurrent));
  const channels = sources.filter(s => s.provider === "telegram" && s.mode === "active");
  const prompt = channels.length ? tr("Выберите канал", "Choose a channel") : tr("Нет активных Telegram-каналов", "No active Telegram channels");
  const choices = channels.map(source => {
    const interval = source.interval && tr(`каждые ${source.interval} мин.`, `every ${source.interval} min`);
    return [String(source.id), [source.name || source.query, source.filter, interval].filter(Boolean).join(" · ")];
  });
  const channel = choiceField(form, tr("Канал с вакансиями", "Job channel"), [["", prompt], ...choices],
    {lang, required: true, value: channels.some(s => s.id === activeChannel) ? activeChannel : ""});
  form.append(button(tr("Настроить каналы, фильтры и расписание", "Manage channels, filters, and schedule"), openSources));
  const resume = generalResumeField(form, documents, rule.resumeId, lang, tr, openResumes);
  const limit = field(form, tr("Дневной лимит отправок в Telegram", "Daily Telegram submission limit"), "input", {
    type: "number", min: "1", max: "200", step: "1", required: true, value: String(rule.dailyLimit),
  });
  const caption = field(form, tr("Сопроводительное сообщение (необязательно, до 800 символов)", "Accompanying message (optional, up to 800 characters)"),
    "textarea", {rows: 4, maxLength: 800, value: rule.message});
  form.append(element("p", tr("Пока CareerAssist запущен, он проверяет новые публикации по фильтру канала. Если в объявлении прямо указано, кому присылать отклики, приложение отправит на этот личный аккаунт выбранное резюме файлом TXT. К сообщению добавятся название вакансии и ссылка на публикацию.",
    "While CareerAssist is running, it checks new posts matching the channel filter. When a post explicitly identifies a personal Telegram account for applications, it sends the selected résumé as a TXT file. The message includes the job title and a link to the post.")));
  const error = element("p", null, "workspace-error");
  error.setAttribute("role", "alert");
  const saved = element("span");
  saved.setAttribute("role", "status");
  const submit = element("button", null, "primary");
  submit.type = "submit";
  const pause = button(tr("Приостановить отправку", "Pause submissions"), () => save(false));
  const actions = element("div", null, "actions");
  actions.append(submit, pause, saved);
  form.append(error, actions);
  form.oninput = () => { saved.textContent = ""; };
  form.onsubmit = event => {
    event.preventDefault();
    return save(true);
  };

  const history = element("section", null, "card application-summary-card");
  history.append(element("h2", tr("Журнал Telegram", "Telegram activity")));
  const list = element("ul", null, "application-summary-list");
  const openError = element("p", null, "workspace-error");
  openError.setAttribute("role", "alert");
  history.append(list, openError);
  const page = element("div", null, "application-summary");
  page.append(form, history);
  content.append(page);

  const statuses = {
    pending: tr("Отправка начата", "Submission started"),
    sent: tr("Отправлено", "Sent"), skipped: tr("Пропущено", "Skipped"),
    paused: tr("Приостановлено", "Paused"), uncertain: tr("Отправка не подтверждена", "Submission unconfirmed"),
  };
  const dates = new Intl.DateTimeFormat(lang, {dateStyle: "short", timeStyle: "short"});
  let lastHistory;
  function showHistory(entries) {
    const key = JSON.stringify(entries);
    if (key === lastHistory) return;
    lastHistory = key;
    list.replaceChildren();
    if (!entries.length) list.append(element("li", tr("Пока нет проверенных публикаций.", "No posts checked yet.")));
    for (const entry of entries) {
      const row = element("li");
      if (/^https:\/\/t\.me\/[a-z][a-z0-9_]{4,31}\/[1-9]\d*$/iu.test(entry.postUrl)) {
        const link = element("a", entry.title || tr("Открыть публикацию", "Open post"));
        link.href = entry.postUrl;
        link.target = "_blank";
        link.rel = "noopener noreferrer";
        link.onclick = async event => {
          event.preventDefault();
          openError.textContent = "";
          try {
            await invoke("telegram_apply_open_post", {url: entry.postUrl});
          } catch (cause) {
            if (isCurrent()) openError.textContent = providerError(cause, lang);
          }
        };
        row.append(link);
      } else row.append(element("strong", entry.title));
      const recipient = entry.recipient ? `@${entry.recipient.replace(/^@/u, "")}` : "";
      row.append(element("small", [statuses[entry.status] ?? entry.status, recipient, dates.format(entry.attemptedAt * 1000)].filter(Boolean).join(" · ")));
      if (entry.message) row.append(element("p", providerError(entry.message, lang)));
      list.append(row);
    }
  }
  function showMode() {
    state.textContent = !active ? tr("Автоотклики выключены", "Automatic submissions off")
      : channels.some(ch => ch.id === activeChannel) ? tr("Автоотклики включены", "Automatic submissions enabled")
      : tr("Отправка ожидает включения канала", "Waiting for the channel schedule to resume");
    submit.textContent = active ? tr("Сохранить изменения", "Save changes") : tr("Включить автоотклики", "Enable automatic submissions");
    submit.disabled = saving || !channels.length || !resume.available;
    pause.hidden = !active;
    pause.disabled = saving;
  }
  async function save(enable) {
    if (saving || !isCurrent()) return;
    saving = true;
    generation++;
    showMode();
    error.textContent = "";
    saved.textContent = "";
    try {
      if (enable) {
        const rule = {enabled: true, channelId: Number(channel.value), resumeId: Number(resume.select.value),
          dailyLimit: Number(limit.value), message: caption.value.trim()};
        await invoke("telegram_apply_save", {rule});
        activeChannel = rule.channelId;
      } else await invoke("telegram_apply_pause");
      active = enable;
      if (isCurrent() && enable) saved.textContent = tr("Настройки сохранены", "Settings saved");
    } catch (cause) {
      if (isCurrent()) error.textContent = providerError(cause, lang);
    } finally {
      saving = false;
      if (isCurrent()) showMode();
    }
  }
  showMode();
  showHistory(snapshot.history);
  return async () => {
    if (saving || !isCurrent()) return;
    const read = ++generation;
    const next = await invoke("telegram_apply_state");
    if (saving || !isCurrent() || read !== generation) return;
    active = next.rule.enabled;
    activeChannel = next.rule.channelId;
    showMode();
    showHistory(next.history);
  };
}
