import {button, element} from "./application-fields.mjs";
import {directoryIcon} from "./directory-icon.mjs";
import {createFeedPanel} from "./intake.mjs";
import {createSourceForm} from "./scheduled-sources.mjs";
import {createTelegramDirectory} from "./telegram-directory.mjs";
import {telegramDirectory} from "./telegram-directory-data.mjs";
import {providerIcon} from "./vacancy-cards.mjs";
import {companyBoardExamples, scheduledProviderNames} from "./vacancy-providers.mjs";

function logo(id) {
  const mark = element("span", null, "directory-logo directory-logo-" + id);
  mark.setAttribute("aria-hidden", "true");
  if (id === "own" || id === "custom") mark.append(directoryIcon("link"));
  else if (id === "himalayas") mark.append(directoryIcon(id));
  else if (id === "wwr") mark.textContent = "W";
  else if (companyBoardExamples[id]) mark.textContent = scheduledProviderNames[id][0];
  else mark.append(providerIcon(id));
  return mark;
}

export function renderSourceDirectory(context) {
  const {content, toolbar, lang, mode, initialProvider, isCurrent} = context;
  const tr = (ru, en) => lang === "en" ? en : ru;
  const groups = {all: tr("Все", "All"), sites: tr("Сайты", "Sites"), telegram: "Telegram",
    companies: tr("Компании", "Companies"), feeds: tr("Ленты", "Feeds")};
  const feedLabel = tr("RSS-лента", "RSS feed");
  const count = telegramDirectory.length;
  const providers = [
    ...["hh", "linkedin", "geekjob", "getmatch", "talanto"].map(id =>
      ({id, group: "sites", name: scheduledProviderNames[id], type: tr("Сайт вакансий", "Job site")})),
    {id: "telegram", group: "telegram", name: "Telegram", type: tr("Каналов · " + count, count + " channels")},
    {id: "wwr", group: "feeds", name: "We Work Remotely", type: feedLabel},
    {id: "himalayas", group: "feeds", name: "Himalayas", type: feedLabel},
    {id: "custom", group: "feeds", name: tr("Своя лента", "Custom feed"), type: "RSS, Atom, JobPosting"},
    ...Object.keys(companyBoardExamples).map(id =>
      ({id, group: "companies", name: scheduledProviderNames[id], type: tr("Страницы компаний", "Company job boards")})),
    {id: "own", group: "telegram", name: tr("Свой канал", "Custom channel"), type: tr("По ссылке", "By URL")},
  ];
  const title = element("h1", tr("Поиск по расписанию", "Scheduled search"));
  toolbar.replaceChildren(title);
  const wrapper = element("div", null, "source-directory");
  const layout = element("div", null, "directory-layout");
  const left = element("div", null, "directory-left");
  const browse = element("section", null, "card directory-browse");
  const searchBox = element("div", null, "directory-search");
  const search = element("input");
  search.type = "search";
  search.setAttribute("aria-label", tr("Поиск по каталогу", "Search directory"));
  searchBox.append(directoryIcon("search"), search);
  const filters = element("div", null, "directory-filters");
  filters.setAttribute("role", "group");
  filters.setAttribute("aria-label", tr("Тип источника", "Source type"));
  const tools = element("div", null, "directory-tools");
  const rows = element("div", null, "directory-rows");
  const empty = element("p", tr("Ничего не найдено. Измените запрос или фильтр.",
    "No results. Try another search or filter."), "directory-empty");
  const detail = element("section", null, "card directory-detail");
  detail.setAttribute("aria-label", tr("Настройки выбранного источника", "Selected source settings"));
  browse.append(searchBox, filters, tools, rows, empty);
  const previews = element("div", null, "directory-previews");
  left.append(browse, previews);
  layout.append(left, detail);
  wrapper.append(layout);
  content.replaceChildren(wrapper);

  let group, active, lastProvider = initialProvider ?? "hh";
  const panels = new Map();
  const setBusy = value => { browse.inert = value; };
  function openProvider(id) {
    selectProvider(id);
    if (detail.offsetTop > browse.offsetTop) detail.scrollIntoView({block: "start"});
  }
  const telegram = createTelegramDirectory({...context,
    selectProvider: id => id === "own" ? openProvider(id) : selectProvider(id),
    showTelegram: () => choose("telegram"),
    setBusy(value) { layout.inert = value; }});
  const tabs = Object.entries(groups).map(([key, label]) => {
    const control = button(label, () => choose(key));
    control.dataset.group = key;
    filters.append(control);
    return control;
  });

  function renderRows() {
    const query = search.value.trim().toLowerCase().replaceAll("ё", "е");
    const telegramTab = group === "telegram";
    tools.replaceChildren();
    rows.replaceChildren();
    rows.scrollTop = 0;
    empty.hidden = telegramTab;
    if (!telegramTab) {
      for (const {id, group: kind, name, type} of providers) {
        if (group !== "all" && group !== kind || id === "own" && !query) continue;
        if (![name, type, groups[kind]].join(" ").toLowerCase().replaceAll("ё", "е").includes(query)) continue;
        const row = button(null, () => {
          if (id === "telegram") {
            choose("telegram");
            tabs.find(tab => tab.dataset.group === "telegram").focus({preventScroll: true});
          } else openProvider(id);
        });
        row.className = "directory-row";
        row.dataset.provider = id;
        row.setAttribute("aria-pressed", String(id === active));
        row.append(logo(id), element("strong", name), element("span", type, "directory-row-type"), directoryIcon("right"));
        rows.append(row);
      }
    }
    if (telegramTab || group === "all" && query) telegram.render({tools, rows, query, active, telegramTab});
  }

  function choose(key) {
    group = key;
    search.value = "";
    search.placeholder = key === "telegram" ? tr("Название канала или @адрес", "Channel name or @handle")
      : tr("Найти сайт, канал или ленту", "Find a site, channel or feed");
    for (const tab of tabs) tab.setAttribute("aria-pressed", String(tab.dataset.group === key));
    selectProvider(key === "all" ? lastProvider : providers.find(item => item.group === key).id);
    renderRows();
  }

  function selectProvider(id) {
    if (!isCurrent() || browse.inert || layout.inert || id === active) return;
    active = id;
    const item = providers.find(item => item.id === id);
    const feed = item.group === "feeds";
    if (item.group !== "telegram") lastProvider = id;
    for (const row of rows.querySelectorAll("[data-provider]")) {
      row.setAttribute("aria-pressed", String(row.dataset.provider === id));
    }
    const heading = element("div", null, "directory-heading");
    const caption = element("div");
    caption.append(element("h2", id === "telegram" ? tr("Каналы Telegram", "Telegram channels") : item.name),
      element("small", item.type));
    const badge = element("span", null, feed ? "directory-mode directory-import" : "directory-mode");
    badge.append(directoryIcon(feed ? "box" : "clock"),
      element("span", feed ? tr("Разовый импорт", "One-time import") : tr("По расписанию", "Scheduled")));
    heading.append(logo(id), caption, badge);

    // Retain the actual controls, including unsaved edits and reviewed feed results.
    if (!panels.has(id)) {
      const options = {...context, provider: id, setBusy};
      panels.set(id, feed ? createFeedPanel(options) : {
        form: item.group === "telegram" ? telegram.panel(id === "own") : createSourceForm(options),
      });
    }
    const {form, preview} = panels.get(id);
    previews.replaceChildren(...(preview ? [preview] : []));
    detail.replaceChildren(heading, form);
  }

  search.oninput = renderRows;
  choose(mode ? "telegram" : "all");
  if (mode || initialProvider) {
    title.tabIndex = -1;
    title.focus();
  }
}
