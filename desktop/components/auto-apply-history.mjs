import {providerError} from "./ai-draft.mjs";
import {button, element} from "./application-fields.mjs";
import {unifiedSources} from "./unified-apply.mjs";

function webLink(value) {
  try {
    const url = new URL(value);
    return url.protocol === "https:" && !url.username && !url.password && !url.port;
  } catch { return false; }
}

export function createAutoApplyHistory({lang, invoke, isCurrent}) {
  const tr = (ru, en) => lang === "en" ? en : ru;
  const channels = {all: tr("Все", "All"), external: tr("Сайты", "Websites"), telegram: "Telegram",
    unified: tr("Gmail и сайты", "Gmail and websites")};
  const statuses = {
    queued: tr("В очереди", "Queued"), review: tr("Ждёт подтверждения", "Awaiting approval"),
    manual: tr("Вручную", "Manual application"), tested: tr("Тест без отправки", "Tested without sending"),
    checking: tr("Проверка формы", "Checking form"), pending: tr("Отправка начата", "Submission started"),
    sent: tr("Отправлено", "Sent"), skipped: tr("Пропущено", "Skipped"),
    deferred: tr("Проверка отложена", "Check deferred"), paused: tr("Приостановлено", "Paused"),
    uncertain: tr("Отправка не подтверждена", "Submission unconfirmed"),
    hhOnly: tr("Отклик на hh.ru", "Apply on hh.ru"),
  };
  const date = new Intl.DateTimeFormat(lang, {dateStyle: "short", timeStyle: "short"});
  const history = element("section", null, "card application-summary-card");
  const header = element("div", null, "auto-apply-history-header");
  const filters = element("div", null, "actions auto-apply-filters");
  filters.setAttribute("role", "group");
  filters.setAttribute("aria-label", tr("Канал отправки", "Submission channel"));
  header.append(element("h2", tr("Журнал автооткликов", "Submission activity")), filters);
  const list = element("ul", null, "application-summary-list");
  const error = element("p", null, "workspace-error");
  error.setAttribute("role", "alert");
  history.append(header, error, list);

  const entries = {external: [], telegram: [], unified: []};
  let selected = "all";
  const buttons = Object.entries(channels).map(([channel, label]) => {
    const control = button(label, () => {
      if (selected === channel) return;
      selected = channel;
      error.textContent = "";
      render();
    });
    filters.append(control);
    return [channel, control];
  });

  function link(text, href, command, args) {
    const anchor = element("a", text);
    anchor.href = href;
    anchor.target = "_blank";
    anchor.rel = "noopener noreferrer";
    anchor.onclick = async event => {
      event.preventDefault();
      error.textContent = "";
      try {
        await invoke(command, args);
      } catch (cause) {
        if (isCurrent()) error.textContent = providerError(cause, lang);
      }
    };
    return anchor;
  }

  function row(entry) {
    const item = element("li");
    const title = element("div", null, "auto-apply-entry-title");
    title.append(element("span", channels[entry.channel], "auto-apply-channel"));
    const telegram = entry.channel === "telegram";
    const unified = entry.channel === "unified";
    const vacancyId = entry.channel === "external" && /^https:\/\/hh\.ru\/vacancy\/([1-9]\d*)$/u.exec(entry.hhUrl)?.[1];
    const name = telegram ? entry.title : [entry.title, entry.company].filter(Boolean).join(" · ");
    if (vacancyId) {
      title.append(link(name || tr("Открыть вакансию на hh.ru", "Open vacancy on hh.ru"),
        entry.hhUrl, "external_apply_open_hh", {vacancyId, response: false}));
    } else if (telegram && /^https:\/\/t\.me\/[a-z][a-z0-9_]{4,31}\/[1-9]\d*$/iu.test(entry.postUrl)) {
      title.append(link(name || tr("Открыть публикацию", "Open post"),
        entry.postUrl, "telegram_apply_open_post", {url: entry.postUrl}));
    } else if (unified && webLink(entry.url)) {
      title.append(link(name || tr("Открыть вакансию", "Open job posting"), entry.url, "unified_apply_open", {url: entry.url}));
    } else title.append(element("strong", name));
    const recipient = unified ? entry.recipient : telegram && entry.recipient ? "@" + entry.recipient.replace(/^@/u, "") : "";
    const details = [unified && unifiedSources[entry.provider], statuses[entry.status] ?? entry.status, recipient, date.format(entry.attemptedAt * 1000)];
    item.append(title, element("small", details.filter(Boolean).join(" · ")));
    if (entry.message) item.append(element("p", providerError(entry.message, lang)));
    if (unified && entry.status === "manual" && webLink(recipient)) {
      item.append(link(tr("Открыть сайт для отклика", "Open application website"),
        recipient, "unified_apply_open", {url: recipient}));
    }
    if (vacancyId && entry.status === "hhOnly") {
      item.append(link(tr("Открыть отклик на hh.ru", "Open application on hh.ru"),
        "https://hh.ru/applicant/vacancy_response?vacancyId=" + vacancyId, "external_apply_open_hh", {vacancyId, response: true}));
    }
    return item;
  }

  function render() {
    for (const [channel, control] of buttons) control.setAttribute("aria-pressed", String(channel === selected));
    const visible = selected === "all" ? Object.values(entries).flat() : [...entries[selected]];
    visible.sort((a, b) => b.attemptedAt - a.attemptedAt);
    list.replaceChildren(...visible.map(row));
    if (!visible.length) list.append(element("li", tr("В журнале пока нет записей.", "No activity yet.")));
  }

  const previous = {};
  function update(channel, items) {
    const key = JSON.stringify(items);
    if (previous[channel] === key) return;
    previous[channel] = key;
    entries[channel] = items.map(entry => ({...entry, channel}));
    filters.hidden = Object.values(entries).every(items => !items.length);
    if (selected === "all" || selected === channel) render();
  }
  render();
  return {element: history, update};
}
