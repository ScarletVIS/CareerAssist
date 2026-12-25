import {providerError} from "./ai-draft.mjs";
import {button, element, field} from "./application-fields.mjs";
import {browserConfirmation} from "./browser-settings.mjs";
import {setSelectDisabled, setSelectOptions} from "./paged-select.mjs";
import {localizeError, text} from "../i18n.mjs";

export function diagnosticLogsCard({lang, invoke, isCurrent}) {
  const tr = (ru, en) => lang === "en" ? en : ru;
  const browserStages = {
    python: tr("Подготовка Python", "Python setup"),
    playwright: tr("Установка Playwright", "Playwright installation"),
    chromium: tr("Установка Chromium", "Chromium installation"),
    probe: tr("Проверка запуска браузера", "Browser launch check"),
    worker: tr("Работа браузера", "Browser operation"),
  };
  const sections = {
    browser: tr("Браузер", "Browser"),
    ai: tr("ИИ", "AI"),
    search: tr("Поиск вакансий", "Vacancy search"),
    telegram: "Telegram", linkedin: "LinkedIn", hh: "hh.ru", gmail: "Gmail",
    catalog: text(lang, "catalog"),
    applications: text(lang, "applications"),
    vacancies: text(lang, "vacancies"),
    profile: text(lang, "profile"),
    documents: text(lang, "documents"),
    interview: text(lang, "interview"),
    import: tr("Импорт", "Import"),
    backup: text(lang, "backups"),
    updates: text(lang, "updates"),
    settings: text(lang, "settings"),
    storage: tr("Хранилище данных", "Data storage"),
    interface: tr("Интерфейс", "Interface"),
    app: tr("Приложение", "Application"),
  };
  const date = new Intl.DateTimeFormat(lang, {dateStyle: "medium", timeStyle: "medium"});
  const card = element("section", null, "card settings-section diagnostic-logs");
  const heading = element("div", null, "actions");
  const reload = button(tr("Обновить", "Refresh"), () => update(false));
  const confirm = browserConfirmation({
    id: "clear-diagnostic-logs", lang, destructive: true,
    title: tr("Очистить логи?", "Clear logs?"),
    description: tr("Все записи журнала на этом устройстве будут удалены. Восстановить их не получится.",
      "This will permanently delete all log entries on this device."),
    accept: tr("Удалить записи", "Delete entries"), onConfirm: () => update(true),
  });
  const clear = button(tr("Очистить логи", "Clear logs"), confirm.ask);
  clear.disabled = true;
  heading.append(element("h2", tr("Логи приложения", "Application logs")), reload, clear);
  const filters = element("div", null, "workspace-form diagnostic-filters");
  filters.hidden = true;
  const section = field(filters, tr("Раздел", "Section"), "select", {});
  const search = field(filters, tr("Поиск по логам", "Search logs"), "input", {
    type: "search", placeholder: tr("Сообщение или технические подробности", "Message or technical details"),
  });
  section.onchange = search.oninput = filter;
  const status = element("p");
  status.setAttribute("role", "status");
  const entries = element("div");
  card.append(heading, element("p", tr("CareerAssist хранит на этом устройстве последние 100 записей журнала.",
    "CareerAssist stores the last 100 log entries on this device.")), filters, status, entries, confirm.dialog);

  let rows = [];
  function filter() {
    const query = search.value.trim().toLowerCase();
    const visible = rows.filter(({group, keywords}) =>
      (!section.value || group === section.value) && keywords.includes(query));
    entries.replaceChildren(...visible.map(item => item.row));
    if (status.className === "workspace-error") return;
    if (!rows.length) status.textContent = tr("Записей пока нет.", "No log entries yet.");
    else if (!visible.length) status.textContent = tr("Совпадений нет. Измените раздел или запрос.",
      "No matches. Try another section or search term.");
    else status.textContent = section.value || query
      ? tr(`Показано ${visible.length} из ${rows.length}`, `Showing ${visible.length} of ${rows.length}`) : "";
  }

  function entry({timestamp, stage, level, message, details}) {
    const row = element("details");
    const summary = element("summary");
    const heading = element("span");
    const time = element("time", date.format(timestamp));
    time.dateTime = new Date(timestamp).toISOString();
    const browser = Object.hasOwn(browserStages, stage);
    const group = browser ? "browser" : Object.hasOwn(sections, stage) ? stage : "app";
    const title = browser ? browserStages[stage] : sections[group];
    const description = providerError(localizeError(lang, message), lang);
    const warning = level === "warning";
    const label = warning ? tr("Предупреждение", "Warning") : tr("Ошибка", "Error");
    heading.append(time, element("b", label, warning ? "warning" : "error"),
      element("strong", title), element("span", description));
    summary.append(heading);
    const actions = element("div", null, "actions");
    const copied = element("span");
    copied.setAttribute("role", "status");
    const copy = button(tr("Скопировать подробности", "Copy details"), async () => {
      try {
        await navigator.clipboard.writeText([time.dateTime, label, title, description, details].join("\n"));
        copied.textContent = tr("Скопировано", "Copied");
      } catch {
        copied.textContent = tr("Не удалось скопировать. Выделите текст и скопируйте вручную.",
          "Could not copy. Select the text and copy it manually.");
      }
    });
    actions.append(copy, copied);
    row.append(summary, element("pre", details), actions);
    const keywords = [sections[group], label, title, description, details, time.textContent].join("\n").toLowerCase();
    return {row, group, keywords, description, stage, warning};
  }

  let request = 0;
  let clearing = false;
  async function update(remove, errorMessage) {
    if (clearing || !isCurrent()) return;
    const current = ++request;
    clearing = remove;
    reload.disabled = clear.disabled = search.disabled = true;
    setSelectDisabled(section, true);
    status.className = "";
    status.textContent = remove ? tr("Удаляем записи…", "Deleting entries…") : tr("Загружаем логи…", "Loading logs…");
    try {
      if (remove) await invoke("clear_diagnostic_logs");
      const data = remove ? [] : await invoke("diagnostic_logs");
      if (!isCurrent() || current !== request) return;
      rows = data.map(entry);
      const groups = [...new Set(rows.map(item => item.group))]
        .map(id => [id, sections[id]]).sort((a, b) => a[1].localeCompare(b[1], lang));
      if (errorMessage != null || !rows.length) section.value = search.value = "";
      setSelectOptions(section, [["", tr("Все разделы", "All sections")], ...groups], {lang, label:tr("Раздел", "Section")});
      filters.hidden = !rows.length;
      filter();
      if (errorMessage != null) {
        // Successful Chrome fallback supplies an empty message. Never expand an unrelated error.
        const index = rows.findIndex(item => item.group === "browser" && (errorMessage
          ? !item.warning && item.description === errorMessage : item.warning && item.stage === "probe"));
        if (index >= 0) {
          rows[index].row.open = true;
          if (index > 0 && !card.parentElement?.hidden) rows[index].row.scrollIntoView({block: "nearest"});
        }
      }
      clear.disabled = !rows.length;
    } catch (cause) {
      if (!isCurrent() || current !== request) return;
      status.className = "workspace-error";
      status.textContent = providerError(cause, lang);
      // A damaged log can still be cleared even if the first read failed.
      clear.disabled = false;
    } finally {
      if (isCurrent() && current === request) {
        clearing = false;
        reload.disabled = search.disabled = false;
        setSelectDisabled(section, false);
      }
    }
  }
  return {card, refresh: errorMessage => update(false, errorMessage)};
}
