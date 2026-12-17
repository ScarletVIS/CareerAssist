import {button, element, field} from "./application-fields.mjs";
import {providerError} from "./ai-draft.mjs";
import {telegramCategories, telegramDirectory} from "./telegram-directory-data.mjs";
import {displayTelegramFilter} from "./telegram-filter.mjs";

const normalize = text => text.toLowerCase().trim().replaceAll("ё", "е");
const handle = source => normalize(source.query ?? "").replace(/^https:\/\/t\.me\//, "");
const active = source => source?.mode === "active";

function channelRows(sources) {
  const directory = new Map(telegramDirectory.map(item => [item.channel, item]));
  const rows = [];
  for (const source of sources) {
    const channel = handle(source);
    const item = directory.get(channel);
    directory.delete(channel);
    if (item || active(source)) rows.push({channel, item, source});
  }
  for (const item of directory.values()) rows.push({channel: item.channel, item});
  return rows;
}

export function telegramChannelPicker(ctx, form, sources, selectedId, onChange) {
  const {tr, lang, invoke, isCurrent} = ctx;
  let connected = sources.filter(source => source.provider === "telegram");
  let rows = channelRows(connected);
  let selected = rows.find(row => row.source?.id === selectedId && active(row.source));
  let saving = false;

  const panel = element("div", null, "apply-directory");
  const tools = element("div", null, "workspace-fields");
  const search = field(tools, tr("Канал с вакансиями", "Job channel"), "input", {
    type: "search", placeholder: tr("Название или @адрес", "Name or @handle"), value: "",
  });
  const category = field(tools, tr("Категория", "Category"), "select");
  category.append(Object.assign(element("option", tr("Все категории", "All categories")), {value: ""}));
  for (const [value, names] of Object.entries(telegramCategories)) {
    category.append(Object.assign(element("option", names[lang]), {value}));
  }
  const list = element("div", null, "apply-directory-list");
  list.setAttribute("role", "radiogroup");
  list.setAttribute("aria-label", tr("Каналы Telegram", "Telegram channels"));
  const selection = element("div", null, "apply-directory-selection");
  const summary = element("strong");
  summary.setAttribute("role", "status");
  const preview = button(tr("Открыть канал", "Preview channel"), async () => {
    const row = selected;
    if (!row?.item || !isCurrent()) return;
    error.textContent = "";
    try {
      await invoke("open_telegram_directory_channel", {channel: row.channel});
    } catch (cause) {
      if (isCurrent() && selected === row) error.textContent = providerError(cause, lang);
    }
  });
  selection.append(summary, preview);

  const schedule = element("div", null, "apply-directory-schedule");
  const fields = element("div", null, "workspace-fields");
  const filter = field(fields, tr("Фразы в тексте поста", "Phrases in post text"), "input",
    {type: "text", maxLength: 200, placeholder: "PHP | Laravel | Symfony", value: ""});
  const interval = field(fields, tr("Интервал, мин", "Interval, min"), "input",
    {type: "number", min: 5, max: 10080, value: "60", required: true});
  const add = button(tr("Подключить канал", "Connect channel"), connect);
  schedule.append(fields, element("small", tr(
    "Подойдёт любая из фраз. Без фильтра попадут все посты. Подключение запустит поиск по расписанию без ИИ-разбора. Автоотклики включаются отдельно на последнем шаге.",
    "Any phrase can match. Leave blank to include all posts. Connecting starts scheduled search without AI analysis. Enable applications separately at the final step.")), add);
  const error = element("p", null, "workspace-error");
  error.setAttribute("role", "alert");
  panel.append(tools, list, selection, schedule, error);
  form.append(panel);

  function label(row) {
    const {channel, source, item} = row;
    const interval = source?.interval;
    return [source?.name || item?.name, channel && "@" + channel, displayTelegramFilter(source?.filter),
      interval && tr(`каждые ${interval} мин.`, `every ${interval} min`)].filter(Boolean).join(" · ");
  }

  function update() {
    selection.hidden = !selected;
    summary.textContent = selected ? label(selected) : "";
    preview.hidden = !selected?.item;
    schedule.hidden = !selected || Boolean(selected.source);
    filter.disabled = interval.disabled = schedule.hidden || saving;
    add.disabled = search.disabled = category.disabled = saving;
  }

  function render() {
    const query = normalize(search.value);
    const results = [];
    for (const row of rows) {
      const {channel, item, source} = row;
      if (category.value && item?.category !== category.value) continue;
      const group = item ? telegramCategories[item.category][lang] : "";
      if (query && !normalize([source?.name, item?.name, "@" + channel, group].join(" ")).includes(query)) continue;
      const choice = element("label");
      const radio = Object.assign(element("input"), {
        type: "radio", name: "applyChannel", value: channel, checked: selected === row,
        disabled: saving || Boolean(source && !active(source)),
      });
      radio.onchange = () => {
        if (!radio.checked || radio.disabled) return;
        selected = row;
        error.textContent = "";
        update();
        onChange();
      };
      const info = element("span");
      info.append(element("strong", source?.name || item?.name || "@" + channel),
        element("small", [channel && "@" + channel, group].filter(Boolean).join(" · ")));
      choice.append(radio, info);
      if (source) choice.append(element("small", active(source) ? tr("Подключён", "Connected")
        : tr("Расписание неактивно", "Schedule inactive")));
      results.push(choice);
    }
    if (!results.length) results.push(element("p", tr("Каналы не найдены.", "No channels found.")));
    list.replaceChildren(...results);
  }

  async function connect() {
    if (saving || !selected?.item || selected.source || !isCurrent() || !interval.reportValidity()) return;
    const {channel, name} = selected.item;
    saving = true;
    error.textContent = "";
    update();
    render();
    try {
      const added = await invoke("add_telegram_sources", {
        channels: [{channel, name}], filter: filter.value.trim(), interval: Number(interval.value), limit: 20,
      });
      if (added.length) {
        ctx.settings.setTelegramAnalysis(added[0].id, false);
        connected.push(added[0]);
        ctx.onSourceAdded();
      } else {
        // Another view may have connected or paused the channel since the wizard opened.
        connected = (await invoke("scheduled_sources")).filter(source => source.provider === "telegram");
      }
      if (!isCurrent()) return;
      rows = channelRows(connected);
      selected = rows.find(row => row.channel === channel && active(row.source));
      if (!selected) error.textContent = tr("Включите канал в настройках расписания.",
        "Enable the channel in your schedule settings.");
      filter.value = "";
    } catch (cause) {
      if (isCurrent()) error.textContent = providerError(cause, lang);
    } finally {
      saving = false;
      if (isCurrent()) {
        render();
        update();
        onChange();
      }
    }
  }

  // Searching the directory must not advance the wizard with a previous selection.
  search.onkeydown = event => { if (event.key === "Enter") event.preventDefault(); };
  search.oninput = category.onchange = () => { render(); list.scrollTop = 0; };
  render();
  update();
  return {
    get value() { return active(selected?.source) ? String(selected.source.id) : ""; },
    get label() { return selected ? label(selected) : ""; },
    get activeSources() { return connected.filter(active); },
  };
}
