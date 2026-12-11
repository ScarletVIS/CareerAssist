import {localizeError} from "../i18n.mjs";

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

export async function renderTelegramChannels({content, toolbar, lang, invoke, isCurrent, back, openInbox}) {
  const tr = (ru, en) => lang === "en" ? en : ru;
  const heading = tr("Telegram-каналы", "Telegram channels");
  toolbar.replaceChildren(node("h1", heading));
  button(toolbar, tr("К вакансиям", "Back to vacancies"), back);

  const form = node("form", null, "workspace-form telegram-channel-form");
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
    "Пока CareerAssist открыт, новые посты попадают в очередь на просмотр.",
    "New posts go to the review queue while CareerAssist is open."
  ));
  const formActions = node("div", null, "actions");
  const save = node("button", null, "primary");
  save.type = "submit";
  formActions.append(save);
  const cancel = button(formActions, tr("Отмена", "Cancel"), () => edit());
  const status = node("p");
  status.setAttribute("role", "status");
  form.append(checkLabel, help, formActions, status);

  const list = node("section", null, "telegram-channel-list");
  const listError = node("p", null, "workspace-error");
  listError.setAttribute("role", "alert");
  content.replaceChildren(form, listError, list);
  const formatDate = new Intl.DateTimeFormat(lang, {dateStyle: "short", timeStyle: "short"});
  let editChannel;
  let busy = false;
  let listRequest = 0;
  let lastRows;

  function edit(channel) {
    editChannel = channel;
    formHeading.textContent = channel ? tr("Настройки канала", "Channel settings") : tr("Добавить канал", "Add channel");
    address.value = channel ? `https://t.me/${channel.channel}` : "";
    address.readOnly = Boolean(channel);
    interval.value = channel?.intervalMinutes ?? 60;
    filter.value = channel?.filter ?? "";
    enabled.checked = channel?.enabled ?? true;
    save.textContent = channel ? tr("Сохранить", "Save") : tr("Добавить канал", "Add channel");
    cancel.hidden = !channel;
    status.textContent = "";
  }
  edit();

  function renderRows(rows) {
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
      const checked = new Date((channel.lastChecked ?? NaN) * 1000);
      if (Number.isFinite(checked.getTime())) {
        card.append(node("p", tr("Последняя проверка", "Last checked") + " · " + formatDate.format(checked)));
      }
      if (channel.lastError) card.append(node("p", localizeError(lang, channel.lastError), "workspace-error"));
      const actions = node("div", null, "actions");
      const inbox = button(actions, tr("К просмотру", "Review posts") + ` · ${channel.pending}`, () => openInbox(channel.channel));
      inbox.disabled = channel.pending === 0;
      button(actions, tr("Проверить сейчас", "Check now"), () => mutate(async () => {
        status.textContent = tr(`Проверяем @${channel.channel}…`, `Checking @${channel.channel}…`);
        const result = await invoke("scan_telegram_channel", {channel: channel.channel});
        if (isCurrent()) status.textContent = tr("Новых постов", "New posts") + ` · ${result.added}, ` +
          tr("уже обработано", "already known") + ` · ${result.existing}`;
      }));
      button(actions, tr("Настроить", "Edit settings"), () => {
        edit(channel);
        interval.focus();
        formHeading.scrollIntoView({block: "nearest"});
      });
      button(actions, tr("Убрать канал", "Remove channel"), () => mutate(async () => {
        await invoke("remove_telegram_channel", {channel: channel.channel});
        if (!isCurrent()) return;
        if (editChannel?.channel === channel.channel) edit();
        status.textContent = tr(`Канал @${channel.channel} убран.`, `Removed @${channel.channel}.`);
      }));
      card.append(actions);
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
      const snapshot = JSON.stringify(rows);
      if (snapshot === lastRows) return;
      lastRows = snapshot;
      renderRows(rows);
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
  form.onsubmit = event => {
    event.preventDefault();
    return mutate(async () => {
      const saved = await invoke("save_telegram_channel", {input: address.value, intervalMinutes: Number(interval.value),
        filter: filter.value, enabled: enabled.checked});
      if (!isCurrent()) return;
      edit();
      status.textContent = tr(`Канал @${saved.channel} сохранён.`, `Saved @${saved.channel}.`);
    });
  };

  async function update() {
    if (!isCurrent()) return;
    if (!busy) await load();
    if (isCurrent()) setTimeout(update, 30_000);
  }
  await update();
}
