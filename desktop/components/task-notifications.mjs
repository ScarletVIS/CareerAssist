export function bindTaskNotifications({trigger, dialog, getLanguage}) {
  const doc = dialog.ownerDocument;
  const view = doc.defaultView;
  const label = doc.getElementById("task-notifications-label");
  const badge = doc.getElementById("task-notifications-count");
  const title = doc.getElementById("task-notifications-title");
  const empty = doc.getElementById("task-notifications-empty");
  const list = doc.getElementById("task-notifications-list");
  const update = doc.getElementById("update-notification");
  const announcement = doc.getElementById("update-announcement");
  const viewUpdate = doc.getElementById("view-update");
  const close = doc.getElementById("task-notifications-close");
  let entries = [];
  let release = null;
  let formatTime;

  function renderState() {
    const unread = entries.filter(entry => entry.unread).length + (release?.unread ? 1 : 0);
    const en = getLanguage() === "en";
    const heading = en ? "Notifications" : "Уведомления";
    const count = en ? `${unread} unread` : `новых ${unread}`;
    label.textContent = heading;
    badge.hidden = unread === 0;
    badge.textContent = unread > 99 ? "99+" : String(unread);
    trigger.setAttribute("aria-label", unread ? `${heading}, ${count}` : heading);
    empty.hidden = Boolean(release) || entries.length > 0;
    list.hidden = !entries.length;
    update.hidden = !release;
    const message = release
      ? (en ? "CareerAssist update available" : "Доступно обновление CareerAssist") + " " + release.version : "";
    if (announcement.textContent !== message) announcement.textContent = message;
  }

  function setUpdate(notice) {
    release = notice && {...notice, unread: !dialog.open};
    renderState();
  }

  viewUpdate.onclick = () => {
    if (!release) return;
    dismiss(true);
    release.open();
  };

  function refreshLanguage() {
    const language = getLanguage();
    const en = language === "en";
    renderState();
    title.textContent = label.textContent;
    empty.textContent = en ? "No notifications yet." : "Пока нет уведомлений.";
    close.setAttribute("aria-label", en ? "Close notifications" : "Закрыть уведомления");
    formatTime = new Intl.DateTimeFormat(language, {dateStyle: "short", timeStyle: "short"});
    for (const entry of entries) entry.updateCopy(en);
  }

  function push({title: titles, detail, open, collection = true}) {
    const date = new Date();
    const row = doc.createElement("li");
    const heading = doc.createElement("h3");
    const time = doc.createElement("time");
    time.dateTime = date.toISOString();
    const copy = doc.createElement("div");
    copy.append(heading);
    const context = detail ? doc.createElement("p") : null;
    if (context) copy.append(context);
    row.append(copy, time);
    let action;
    if (open) {
      action = doc.createElement("button");
      action.type = "button";
      action.onclick = () => {
        dismiss();
        open();
      };
      row.append(action);
    }
    function updateCopy(en) {
      heading.textContent = titles[en ? 1 : 0];
      if (context) context.textContent = Array.isArray(detail) ? detail[en ? 1 : 0] : detail;
      time.textContent = formatTime.format(date);
      if (action) {
        action.textContent = en ? "Open" : "Открыть";
        action.setAttribute("aria-label", [action.textContent, heading.textContent, context?.textContent].filter(Boolean).join(". "));
      }
    }
    entries.unshift({row, updateCopy, collection, unread: !dialog.open});
    updateCopy(getLanguage() === "en");
    list.prepend(row);
    renderState();
  }

  function clear({keepGlobal = false} = {}) {
    entries = keepGlobal ? entries.filter(entry => !entry.collection) : [];
    list.replaceChildren(...entries.map(entry => entry.row));
    if (!keepGlobal) release = null;
    renderState();
  }

  function position() {
    if (!dialog.open) return;
    const {top, bottom, left} = trigger.getBoundingClientRect();
    const above = top >= 160 || top >= view.innerHeight - bottom;
    const available = above ? top : view.innerHeight - bottom;
    dialog.style.left = Math.max(8, Math.min(left, view.innerWidth - dialog.offsetWidth - 8)) + "px";
    dialog.style.bottom = above ? view.innerHeight - top + 6 + "px" : "auto";
    dialog.style.top = above ? "auto" : bottom + 6 + "px";
    dialog.style.maxHeight = Math.max(0, available - 14) + "px";
  }

  function dismiss(returnFocus = false) {
    dialog.close();
    trigger.setAttribute("aria-expanded", "false");
    if (returnFocus) trigger.focus();
  }

  function outside(event) {
    if (dialog.open && !dialog.contains(event.target) && !trigger.contains(event.target)) dismiss();
  }

  doc.addEventListener("click", outside, true);
  doc.addEventListener("focusin", outside);
  doc.addEventListener("keydown", event => {
    if (dialog.open && event.key === "Escape") {
      event.preventDefault();
      dismiss(true);
    }
  });
  view.addEventListener("resize", position);
  trigger.closest(".sidebar-sections")?.addEventListener("scroll", position);
  if (view.ResizeObserver) new view.ResizeObserver(position).observe(trigger.parentElement);
  trigger.onclick = () => {
    if (dialog.open) return dismiss(true);
    dialog.show();
    trigger.setAttribute("aria-expanded", "true");
    list.scrollTop = 0;
    if (release) release.unread = false;
    for (const entry of entries) entry.unread = false;
    renderState();
    position();
  };
  close.onclick = () => dismiss(true);
  refreshLanguage();
  return {push, clear, refreshLanguage, setUpdate};
}

// Browser sessions and public searches are independent. Opening an alert must
// never trigger another request to the site or discard an import draft.
export function siteNotification({provider, action, event}, navigate) {
  const site = {hh: "hh.ru", linkedin: "LinkedIn"}[provider];
  if (!site || event !== "captcha") return;
  const title = [`${site} запрашивает CAPTCHA`, `${site} requires a CAPTCHA`];
  if (action === "search" || action === "description") {
    return {title, detail: [
      "Автопоиск для источника приостановлен. Пройдите проверку на сайте и возобновите поиск вручную.",
      "This source is paused. Complete verification on the site and resume the search manually.",
    ], open: () => navigate("scheduled-search")};
  }
  if (action === "import") {
    return {title, detail: [
      "Загрузка вакансий остановлена. Пройдите проверку на сайте и повторите загрузку вручную.",
      "Job loading stopped. Complete verification on the site and retry manually.",
    ]};
  }
  const detail = action === "connect" ? [
    "Пройдите проверку в окне входа. Если окно закрылось, повторите вход.",
    "Complete verification in the sign-in window. If it closed, sign in again.",
  ] : [
    "Операция остановлена. Повторите вход и пройдите проверку вручную.",
    "Operation stopped. Sign in again and complete verification manually.",
  ];
  return {title, detail, open: () => navigate("settings", provider)};
}
