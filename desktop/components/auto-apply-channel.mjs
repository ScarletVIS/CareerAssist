import {button, element, field} from "./application-fields.mjs";
import {providerError} from "./ai-draft.mjs";
import {directoryIcon} from "./directory-icon.mjs";
import {telegramCategories, telegramDirectory} from "./telegram-directory-data.mjs";
import {telegramCategorySelect, telegramDirectoryRow} from "./telegram-directory.mjs";
import {displayTelegramFilter} from "./telegram-filter.mjs";
import {providerIcon} from "./vacancy-cards.mjs";

const normalize = text => text.toLowerCase().trim().replaceAll("ё", "е");
const handle = source => normalize(source.query ?? "").replace(/^https:\/\/t\.me\//, "");
const active = source => source?.mode === "active";
const selectable = row => !row.source || active(row.source);

function channelRows(sources) {
  const directory = new Map(telegramDirectory.map(item => [item.channel, item]));
  const rows = new Map();
  for (const source of sources) {
    const channel = handle(source);
    if (!channel) continue;
    rows.set(channel, {channel, item: directory.get(channel), source});
    directory.delete(channel);
  }
  for (const item of directory.values()) rows.set(item.channel, {channel: item.channel, item});
  return rows;
}

export function telegramChannelPicker(ctx, form, sources, selectedIds, onChange) {
  const {tr, lang, invoke, isCurrent} = ctx;
  const telegram = source => source.provider === "telegram";
  let connected = sources.filter(telegram);
  let rows = channelRows(connected);
  const ids = new Set(selectedIds);
  const selected = new Set(connected.filter(s => ids.has(s.id)).map(handle).filter(Boolean));
  const selection = () => [...selected].map(channel => rows.get(channel));
  let saving = false, group = "all";
  const checks = new Map();

  const panel = element("div", null, "directory-layout apply-directory");
  const browse = element("div", null, "directory-browse");
  const searchBox = element("div", null, "directory-search");
  const search = Object.assign(element("input"), {type: "search", value: "",
    placeholder: tr("Название канала или @адрес", "Channel name or @handle")});
  search.setAttribute("aria-label", tr("Поиск по каталогу", "Search directory"));
  searchBox.append(directoryIcon("search"), search);
  const tabs = element("div", null, "directory-filters");
  const groups = {all: tr("Все", "All"), connected: tr("Подключённые", "Connected"), new: tr("Новые", "New")};
  const buttons = Object.entries(groups).map(([key, title]) => {
    const tab = button(title, () => { group = key; refilter(); });
    tabs.append(tab);
    return {key, tab};
  });
  const tools = element("div", null, "directory-telegram-tools");
  const category = telegramCategorySelect(lang);
  const select = button(null, () => {
    for (const [channel, check] of checks) {
      if (!check.disabled) selected.add(channel);
    }
    changed();
  });
  select.className = "directory-minor";
  tools.append(category, select);
  const list = element("div", null, "directory-rows directory-telegram-results");
  list.setAttribute("role", "group");
  list.setAttribute("aria-label", tr("Каналы Telegram", "Telegram channels"));
  const previewError = element("p", null, "workspace-error");
  previewError.setAttribute("role", "alert");
  const skipResults = button(tr("Перейти к выбранным каналам", "Skip to selected channels"), () => count.focus());
  skipResults.className = "apply-directory-skip";
  browse.append(searchBox, tabs, tools, previewError, skipResults, list);

  const detail = element("div", null, "apply-directory-detail");
  const header = element("div", null, "directory-channel-line");
  const count = element("h3");
  count.setAttribute("role", "status");
  count.tabIndex = -1;
  const clear = button(tr("Снять выбор", "Clear selection"), () => {
    selected.clear();
    changed();
    search.focus();
  });
  clear.className = "directory-minor";
  header.append(providerIcon("telegram"), count, clear);
  const summary = element("div", null, "apply-directory-selection");
  const note = element("p", tr("Выберите один или несколько каналов. Фильтры вакансий, резюме и дневной лимит будут общими.",
    "Select one or more channels. They share the same job filters, résumé and daily limit."), "application-summary-note");
  const schedule = element("div", null, "apply-directory-schedule");
  const filter = field(schedule, tr("Фразы в тексте поста", "Phrases in post text"), "input",
    {type: "text", maxLength: 200, placeholder: "PHP | Laravel | Symfony", value: ""});
  const interval = field(schedule, tr("Интервал, мин", "Interval, min"), "input",
    {type: "number", min: 5, max: 10080, value: "60", required: true});
  const add = button(null, connect);
  add.className = "primary";
  schedule.append(element("small", tr(
    "Для новых каналов запустится поиск без ИИ-разбора. Подойдёт любая из фраз. Без фильтра попадут все посты. Автоотклики включаются на последнем шаге.",
    "New channels start scheduled search without AI analysis. Any phrase can match. Leave blank for all posts. Enable applications at the final step.")), add);
  const error = element("p", null, "workspace-error");
  error.setAttribute("role", "alert");
  const inactiveNote = element("p", tr("Включите неактивные каналы в расписании или уберите их из выбора.",
    "Enable inactive channels in your schedule or remove them from your selection."), "workspace-error");
  const skipSelection = button(tr("Перейти к настройкам", "Skip to settings"), () => {
    if (schedule.hidden) form.querySelector(".apply-criteria input").focus();
    else filter.focus();
  });
  skipSelection.className = "apply-directory-skip";
  detail.append(header, note, inactiveNote, skipSelection, summary, schedule, error);
  panel.append(browse, detail);
  form.append(panel);

  function label({channel, source, item}) {
    const interval = source?.interval;
    return [source?.name || item?.name, "@" + channel, displayTelegramFilter(source?.filter),
      interval && tr(`каждые ${interval} мин.`, `every ${interval} min`)].filter(Boolean).join(" · ");
  }

  function changed() {
    error.textContent = "";
    update();
    onChange();
  }

  function update() {
    const chosen = selection();
    const pending = chosen.filter(row => !row.source).length;
    inactiveNote.hidden = !chosen.some(row => !selectable(row));
    updateChecks();
    clear.disabled = saving || !chosen.length;
    count.textContent = tr(`Выбрано каналов · ${chosen.length}`, `Channels selected · ${chosen.length}`);
    summary.hidden = !chosen.length;
    const entries = chosen.map((row, index) => {
      const entry = element("div");
      const remove = button("×", () => {
        selected.delete(row.channel);
        changed();
        (summary.children[index] ?? summary.children[index - 1])?.lastElementChild.focus();
        if (!selected.size) search.focus();
      });
      remove.setAttribute("aria-label", tr("Убрать @", "Remove @") + row.channel);
      remove.disabled = saving;
      const text = !row.source ? "@" + row.channel + tr(" · Новый", " · New")
        : active(row.source) ? label(row) : "@" + row.channel + tr(" · Расписание неактивно", " · Schedule inactive");
      entry.append(element("span", text), remove);
      return entry;
    });
    summary.replaceChildren(...entries);
    schedule.hidden = !pending;
    filter.disabled = interval.disabled = !pending || saving;
    add.textContent = tr(`Подключить каналы · ${pending}`, `Connect channels · ${pending}`);
    add.disabled = saving;
    browse.inert = saving;
  }

  function updateChecks() {
    for (const [channel, check] of checks) check.checked = selected.has(channel);
    select.disabled = ![...checks.values()].some(check => !check.disabled && !check.checked);
  }

  function render() {
    const query = normalize(search.value);
    for (const {key, tab} of buttons) tab.setAttribute("aria-pressed", String(group === key));
    select.textContent = query || category.value || group !== "all"
      ? tr("Выбрать найденные", "Select results") : tr("Выбрать все", "Select all");
    checks.clear();
    const results = [];
    for (const row of rows.values()) {
      const {channel, item, source} = row;
      if ((group === "connected" && !source) || (group === "new" && source)) continue;
      if (category.value && item?.category !== category.value) continue;
      const categoryName = item ? telegramCategories[item.category][lang] : "";
      if (query && !normalize([source?.name, item?.name, "@" + channel, categoryName].join(" ")).includes(query)) continue;
      const status = !source ? "" : active(source) ? tr("Подключён", "Connected") : tr("Расписание неактивно", "Schedule inactive");
      const {row: choice, check} = telegramDirectoryRow({
        channel, name: source?.name || item?.name || "@" + channel,
        detail: [item ? categoryName : "@" + channel, status].filter(Boolean).join(" · "),
        checked: selected.has(channel), disabled: !selectable(row), preview: Boolean(item),
      }, {invoke, isCurrent, lang, previewError});
      checks.set(channel, check);
      check.onchange = () => {
        if (saving || check.disabled) return;
        if (check.checked) selected.add(channel);
        else selected.delete(channel);
        changed();
      };
      results.push(choice);
    }
    if (!results.length) results.push(element("p", tr("Каналы не найдены.", "No channels found."), "directory-empty"));
    list.replaceChildren(...results);
    updateChecks();
  }

  async function connect() {
    const channels = selection().filter(row => !row.source).map(({item: {channel, name}}) => ({channel, name}));
    if (saving || !channels.length || !isCurrent() || !interval.reportValidity()) return;
    saving = true;
    error.textContent = "";
    update();
    try {
      const added = await invoke("add_telegram_sources", {
        channels, filter: filter.value.trim(), interval: Number(interval.value), limit: 20,
      });
      for (const source of added) ctx.settings.setTelegramAnalysis(source.id, false);
      if (added.length) ctx.onSourceAdded();
      // A concurrent add can return only part of the batch. Keep existing schedules unchanged.
      connected = added.length === channels.length ? connected.concat(added)
        : (await invoke("scheduled_sources")).filter(telegram);
      if (!isCurrent()) return;
      rows = channelRows(connected);
      for (const channel of selected) {
        if (!rows.has(channel)) selected.delete(channel);
      }
      filter.value = "";
      if (group === "new") group = "connected";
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

  function refilter() {
    previewError.textContent = "";
    render();
    list.scrollTop = 0;
  }
  search.onkeydown = event => { if (event.key === "Enter") event.preventDefault(); };
  search.oninput = category.onchange = refilter;
  render();
  update();
  return {
    get ready() { return !saving && selected.size > 0 && selection().every(row => active(row.source)); },
    get channelIds() { return selection().map(row => row.source.id); },
    get label() { return selection().map(label).join("\n"); },
    get activeSources() { return connected.filter(active); },
  };
}
