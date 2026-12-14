export function bindTaskNotifications({trigger, dialog, getLanguage}) {
  const doc = dialog.ownerDocument;
  const label = doc.getElementById("task-notifications-label");
  const badge = doc.getElementById("task-notifications-count");
  const title = doc.getElementById("task-notifications-title");
  const empty = doc.getElementById("task-notifications-empty");
  const list = doc.getElementById("task-notifications-list");
  const close = doc.getElementById("task-notifications-close");
  let entries = [];
  let formatTime;

  function renderUnread() {
    const unread = entries.filter(entry => entry.unread).length;
    const en = getLanguage() === "en";
    const heading = en ? "Notifications" : "Уведомления";
    const count = en ? `${unread} unread` : `новых ${unread}`;
    label.textContent = heading;
    badge.hidden = unread === 0;
    badge.textContent = unread > 99 ? "99+" : String(unread);
    trigger.setAttribute("aria-label", unread ? `${heading}, ${count}` : heading);
  }

  function refreshLanguage() {
    const language = getLanguage();
    const en = language === "en";
    renderUnread();
    title.textContent = label.textContent;
    empty.textContent = en ? "No notifications yet." : "Пока нет уведомлений.";
    close.textContent = en ? "Close" : "Закрыть";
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
        dialog.close();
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
    empty.hidden = true;
    list.hidden = false;
    renderUnread();
  }

  function clear({keepGlobal = false} = {}) {
    entries = keepGlobal ? entries.filter(entry => !entry.collection) : [];
    list.replaceChildren(...entries.map(entry => entry.row));
    empty.hidden = entries.length > 0;
    list.hidden = !empty.hidden;
    renderUnread();
  }

  trigger.onclick = () => {
    if (dialog.open) return;
    dialog.showModal();
    for (const entry of entries) entry.unread = false;
    renderUnread();
  };
  close.onclick = () => dialog.close();
  refreshLanguage();
  return {push, clear, refreshLanguage};
}
