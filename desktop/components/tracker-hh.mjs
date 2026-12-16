import {button, element} from "./application-fields.mjs";
import {providerError} from "./ai-draft.mjs";

// The tracker owns local tasks. A site observation can be displayed even when
// there is no matching vacancy, without synthesizing a local application ID.
export function trackerRows(applications, jobs, threads) {
  const local = new Map();
  for (const item of applications) {
    const job = jobs.get(item.vacancyId);
    if (job) local.set(item.vacancyId, {...item, key: item.vacancyId, job, threads: []});
  }
  const rows = [...local.values()];
  for (const entry of threads) {
    const linked = local.get(entry.vacancyId);
    if (linked) linked.threads.push(entry);
    else rows.push({key: entry.externalId, job: entry, threads: [entry], external: true});
  }
  return rows;
}

export function findTrackerRow(rows, key) {
  const direct = rows.find(row => row.key === key);
  if (direct || typeof key !== "string") return direct;
  // A site-only thread may acquire either a local task or a topic ID on refresh.
  // The fallback vacancy ID is usable only if it identifies exactly one thread.
  const previous = /^vacancy:(\d+)$/.exec(key)?.[1];
  let candidate;
  let matches = 0;
  for (const row of rows) {
    for (const entry of row.threads) {
      if (entry.externalId === key) return row;
      if (previous && entry.hhVacancyId === previous) {
        candidate = row;
        matches++;
      }
    }
  }
  return matches === 1 ? candidate : undefined;
}

export function trackerHhTools(ctx, refresh) {
  const tr = (ru, en) => ctx.lang === "en" ? en : ru;
  const actions = element("div", null, "page-actions");
  const status = element("p", "", "tracker-hh-status");
  status.setAttribute("role", "status");
  const error = element("p", "", "workspace-error");
  error.setAttribute("role", "alert");
  const settings = button("", ctx.openHhSettings);
  const check = button(tr("Обновить hh.ru", "Refresh hh.ru"), async () => {
    if (check.disabled) return;
    check.disabled = true;
    status.textContent = tr("Проверяем отклики на hh.ru…", "Checking hh.ru applications…");
    error.textContent = "";
    try {
      await refresh(await ctx.syncHh());
    } catch (cause) {
      // A failed check can expire the session while retaining its last good data.
      const cached = await ctx.loadHhState().catch(() => null);
      await refresh(cached, cause);
    } finally {
      check.disabled = false;
    }
  });
  if (ctx.syncHh) actions.append(check);
  if (ctx.openHhSettings) actions.append(settings);

  function update(state, cause) {
    settings.textContent = state?.connected || cause
      ? tr("Настроить hh.ru", "Manage hh.ru") : tr("Подключить hh.ru", "Connect hh.ru");
    check.hidden = !state?.connected || state.needsLogin;
    error.textContent = cause ? providerError(cause, ctx.lang) : "";
    const info = [];
    if (state?.connected) {
      if (state.needsLogin) info.push(tr("Войдите в hh.ru повторно в настройках.", "Sign in to hh.ru again in Settings."));
      else if (state.lastSync) {
        const time = new Date(state.lastSync * 1000).toLocaleString(ctx.lang, {dateStyle: "short", timeStyle: "short"});
        info.push(tr(`Последняя проверка hh.ru — ${time}.`, `Last hh.ru check — ${time}.`));
      }
      if (state.partial) info.push(tr("Проверена только часть данных.", "Only part of the data was checked."));
    }
    status.textContent = info.join(" ");
    status.className = state?.needsLogin || state?.partial ? "tracker-hh-status warning" : "tracker-hh-status";
  }
  return {actions, status, error, update};
}

export function threadDetails(ctx, state, entry) {
  const tr = (ru, en) => ctx.lang === "en" ? en : ru;
  const section = element("section", null, "tracker-hh-thread");
  const top = element("div", null, "application-inspector-heading");
  const error = element("p", "", "workspace-error");
  error.setAttribute("role", "alert");
  const open = button(tr("Вакансия на hh.ru", "View job on hh.ru"), async () => {
    open.disabled = true;
    error.textContent = "";
    try { await ctx.invoke("browser_open_hh", {vacancyId: entry.hhVacancyId}); }
    catch (cause) { error.textContent = providerError(cause, ctx.lang); }
    finally { open.disabled = false; }
  });
  top.append(element("h3", "hh.ru · " + entry.status, "application-status"), open);
  const history = element("details", null, "application-history");
  history.append(element("summary", tr("История статусов hh.ru", "hh.ru status history")));
  const timeline = element("ol");
  for (const event of entry.history) {
    const when = new Date(event.observedAt * 1000).toLocaleString(ctx.lang);
    timeline.append(element("li", `${when} · ${event.status}`));
  }
  history.append(timeline);
  section.append(top, error, history, element("h3", tr("Переписка", "Conversation")));
  if (!state.readMessages) section.append(element("small",
    tr("Загрузка новых сообщений отключена в настройках hh.ru.", "New message downloads are off in hh.ru settings.")));
  else if (!entry.messages.length) section.append(element("small", tr("Нет загруженных сообщений.", "No messages downloaded.")));
  if (entry.messages.length) {
    const chat = element("ol", null, "tracker-hh-messages");
    for (const message of entry.messages) {
      const row = element("li");
      const author = message.author === "Вы" ? tr("Вы", "You") : message.author;
      row.append(element("small", [author, message.time].filter(Boolean).join(" · ")), element("p", message.text));
      chat.append(row);
    }
    section.append(chat);
  }
  return section;
}
