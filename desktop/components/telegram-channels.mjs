import {displayTelegramFilter, saveTelegramFilter} from "./telegram-filter.mjs";
import {providerNames} from "./ai-draft.mjs";
import {localizeError} from "../i18n.mjs";
import {vacancyAnalysisOptions} from "./vacancy-analysis.mjs";

function node(tag, value, className) {
  const element = document.createElement(tag);
  if (value != null) element.textContent = value;
  if (className) element.className = className;
  return element;
}

function field(container, label, type) {
  const name = node("label", label);
  const input = node("input");
  input.type = type;
  name.append(input);
  container.append(name);
  return input;
}

function button(container, label, action, className) {
  const control = node("button", label, className);
  control.type = "button";
  control.onclick = action;
  container.append(control);
  return control;
}

export async function renderTelegramChannels({content, toolbar, lang, invoke, isCurrent, back, openSettings, settings,
  aiPreferences, refresh}) {
  const tr = (ru, en) => lang === "en" ? en : ru;
  const options = vacancyAnalysisOptions(aiPreferences);
  const heading = tr("Telegram-каналы", "Telegram channels");
  toolbar.replaceChildren(node("h1", heading));
  button(toolbar, tr("К вакансиям", "Back to vacancies"), back, "section-back");

  const form = node("form", null, "card workspace-form telegram-channel-form");
  const formHeading = node("h2");
  form.append(formHeading);
  const address = field(form, tr("Публичный канал", "Public channel"), "text");
  address.placeholder = "https://t.me/example_jobs";
  address.required = true;
  address.maxLength = 100;
  const fields = node("div", null, "workspace-fields");
  form.append(fields);
  const interval = field(fields, tr("Интервал проверки, минуты", "Check interval in minutes"), "number");
  interval.min = "5";
  interval.max = "10080";
  interval.required = true;
  const filter = field(fields, tr("Фраза в тексте поста (необязательно)", "Phrase in post text (optional)"), "text");
  filter.maxLength = 200;
  const checkLabel = node("label", null, "intake-choice");
  const enabled = node("input");
  enabled.type = "checkbox";
  checkLabel.append(enabled, node("span", tr("Проверять автоматически", "Check automatically")));
  const help = node("small", tr(
    "CareerAssist проверяет расписание, пока приложение открыто.",
    "CareerAssist checks on schedule while the app is open."
  ));
  const aiHelp = node("small", options
    ? tr(`При авторазборе текст постов обрабатывает ${providerNames[options.provider]}. Найденные вакансии сохраняются автоматически.`,
      `With automatic analysis, ${providerNames[options.provider]} analyzes posts and vacancies are saved automatically.`)
    : tr("Подключите ИИ в настройках и запустите проверку ещё раз, чтобы разобрать ожидающие посты.",
      "Set up AI in Settings, then run another check to analyze waiting posts."));
  const formActions = node("div", null, "actions import-decisions");
  const save = node("button", null, "primary");
  save.type = "submit";
  formActions.append(save);
  const cancel = button(formActions, tr("Отмена", "Cancel"), () => edit());
  if (!options) button(formActions, tr("Настроить ИИ", "Set up AI"), openSettings);
  const status = node("p");
  status.setAttribute("role", "status");
  form.append(checkLabel, help, aiHelp, formActions, status);

  const list = node("section", null, "telegram-channel-list");
  const listError = node("p", null, "workspace-error");
  listError.setAttribute("role", "alert");
  content.replaceChildren(form, listError, list);
  const formatDate = new Intl.DateTimeFormat(lang, {dateStyle: "short", timeStyle: "short"});
  let editChannel;
  let busy = false;
  let manuallyChecking;
  let listRequest = 0;
  let lastRows;
  const updates = new Map();

  function edit(channel) {
    editChannel = channel;
    formHeading.textContent = channel ? tr("Настройки канала", "Channel settings") : tr("Добавить канал", "Add channel");
    address.value = channel ? `https://t.me/${channel.channel}` : "";
    address.readOnly = Boolean(channel);
    interval.value = channel?.intervalMinutes ?? 60;
    filter.value = displayTelegramFilter(channel?.filter);
    enabled.checked = channel?.enabled ?? true;
    save.textContent = channel ? tr("Сохранить", "Save") : tr("Добавить канал", "Add channel");
    cancel.hidden = !channel;
    status.textContent = "";
  }
  edit();

  function renderRows(rows) {
    updates.clear();
    if (!rows.length) {
      list.replaceChildren(node("p", tr("Добавленных каналов пока нет.", "No channels yet.")));
      return;
    }
    const cards = rows.map(channel => {
      const card = node("article", null, "card telegram-channel");
      const title = node("h2", `@${channel.channel}`);
      const intervalText = channel.enabled
        ? tr(`Каждые ${channel.intervalMinutes} мин.`, `Every ${channel.intervalMinutes} min`)
        : tr("Автопроверка приостановлена", "Automatic checks paused");
      card.append(title, node("p", intervalText, "vacancy-muted"));
      const lastCheck = node("p");
      const error = node("p", null, "workspace-error");
      const waiting = node("p", null, "vacancy-muted");
      const progress = node("progress", null, "telegram-import-progress");
      const progressText = node("p", null, "vacancy-muted");
      progressText.id = `telegram-progress-${channel.channel}`;
      progress.setAttribute("aria-labelledby", progressText.id);
      progressText.setAttribute("role", "status");
      card.append(lastCheck, error, waiting, progressText, progress);
      const actions = node("div", null, "actions");
      const check = button(actions, null, () => mutate(async () => {
        if (options) settings.setTelegramAnalysis(channel.id, true);
        await scan(channel.channel);
      }));
      button(actions, tr("Настроить", "Edit settings"), () => {
        edit(channel);
        interval.focus();
        formHeading.scrollIntoView({block: "nearest"});
      });
      button(actions, tr("Убрать канал", "Remove channel"), () => mutate(async () => {
        await invoke("remove_telegram_channel", {channel: channel.channel});
        settings.setTelegramAnalysis(channel.id, false);
        if (!isCurrent()) return;
        if (editChannel?.channel === channel.channel) edit();
        status.textContent = tr(`Канал @${channel.channel} убран.`, `Removed @${channel.channel}.`);
      }));
      card.append(actions);
      updates.set(channel.channel, row => {
        const checked = new Date((row.lastChecked ?? NaN) * 1000);
        lastCheck.hidden = !Number.isFinite(checked.getTime());
        if (!lastCheck.hidden) lastCheck.textContent = tr("Последняя проверка", "Last checked") + ` · ${formatDate.format(checked)}`;
        error.textContent = row.lastError ? localizeError(lang, row.lastError) : "";
        const active = row.progress ?? (manuallyChecking === row.channel ? {total: null} : null);
        waiting.hidden = Boolean(active) || !row.pending;
        if (!waiting.hidden) waiting.textContent = tr(`Постов ждут разбора · ${row.pending}`, `Posts awaiting analysis · ${row.pending}`);
        progressText.hidden = progress.hidden = !active;
        check.disabled = Boolean(active);
        check.textContent = options && !settings.telegramAnalysisEnabled(row.id)
          ? tr("Проверить и включить авторазбор", "Check and enable AI analysis")
          : tr("Проверить сейчас", "Check now");
        if (!active) return;
        const label = active.total == null ? tr("Загружаем посты…", "Loading posts…")
          : tr(`Обработано постов · ${active.processed}/${active.total}`, `Posts processed · ${active.processed}/${active.total}`);
        if (progressText.textContent !== label) progressText.textContent = label;
        if (active.total == null || active.total === 0) {
          progress.removeAttribute("value");
        } else {
          progress.max = active.total;
          progress.value = active.processed;
        }
      });
      return card;
    });
    list.replaceChildren(...cards);
  }

  async function load() {
    const request = ++listRequest;
    try {
      const rows = await invoke("telegram_channels");
      if (!isCurrent() || request !== listRequest) return;
      listError.textContent = "";
      const snapshot = JSON.stringify(rows.map(({id, channel, intervalMinutes, filter, enabled}) =>
        [id, channel, intervalMinutes, filter, enabled]));
      if (snapshot !== lastRows) {
        lastRows = snapshot;
        renderRows(rows);
      }
      for (const row of rows) updates.get(row.channel)(row);
    } catch (cause) {
      if (isCurrent() && request === listRequest) listError.textContent = localizeError(lang, cause);
    }
  }

  async function mutate(action) {
    if (busy || !isCurrent()) return;
    busy = true;
    status.textContent = "";
    const inputs = [address, interval, filter, enabled, save, cancel];
    for (const input of inputs) input.disabled = true;
    list.inert = true;
    try {
      await action();
    } catch (cause) {
      if (isCurrent()) status.textContent = localizeError(lang, cause);
    } finally {
      if (isCurrent()) await load();
      busy = false;
      for (const input of inputs) input.disabled = false;
      list.inert = false;
    }
  }

  async function scan(channel) {
    if (isCurrent()) status.textContent = tr(`Проверяем @${channel}…`, `Checking @${channel}…`);
    manuallyChecking = channel;
    let result;
    try {
      const request = invoke("scan_telegram_channel", {channel, options, language: lang});
      if (isCurrent()) void load();
      result = await request;
    } finally {
      manuallyChecking = undefined;
    }
    if (result.imported) await refresh();
    if (!isCurrent()) return;
    const summary = options
      ? tr(`Добавлено вакансий · ${result.imported}. Пропущено постов · ${result.skipped}.`,
        `Vacancies added · ${result.imported}. Posts skipped · ${result.skipped}.`)
      : tr(`Новых постов · ${result.added}. Для разбора подключите ИИ.`,
        `New posts · ${result.added}. Connect AI to analyze them.`);
    status.textContent = result.error ? `${summary} ${localizeError(lang, result.error)}` : summary;
  }

  form.onsubmit = event => {
    event.preventDefault();
    return mutate(async () => {
      const creating = !editChannel;
      const saved = await invoke("save_telegram_channel", {input: address.value, intervalMinutes: Number(interval.value),
        filter: saveTelegramFilter(filter.value, editChannel?.filter), enabled: enabled.checked});
      if (isCurrent()) edit();
      if (creating) {
        settings.setTelegramAnalysis(saved.id, true);
        await scan(saved.channel);
      } else if (isCurrent()) status.textContent = tr(`Канал @${saved.channel} сохранён.`, `Saved @${saved.channel}.`);
    });
  };

  async function update() {
    if (!isCurrent()) return;
    await load();
    if (isCurrent()) setTimeout(update, 1_000);
  }
  await update();
}
