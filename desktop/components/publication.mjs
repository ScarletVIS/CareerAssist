const words = {
  ru: {
    title: "Поделиться вакансиями", back: "К каталогу", empty: "В локальной коллекции пока нет вакансий.",
    all: "Выбрать все доступные", none: "Снять выбор", publish: "Опубликовать выбранные",
    pending: "Результат прошлой отправки неизвестен. Сначала проверьте каталог.",
    linked: "Уже в каталоге", ready: "Готова к публикации", sent: "Опубликована",
    verify: "Связать с существующей вакансией", remote: "ID вакансии на сайте",
    retry: "Я проверил каталог и хочу повторить отправку",
    audience: "Эти вакансии увидят все пользователи сайта. Проверьте описание и ссылку перед отправкой. jobAssist может запустить анализ текста. Изменить или удалить общую вакансию через CareerAssist нельзя.",
    finished: "Обработка завершена", description: "Описание для публикации", stop: "Остановить после текущей",
    failed: "Ошибок", ok: "Опубликовано", conflicts: "Возможных дублей",
  },
  en: {
    title: "Share vacancies", back: "Back to catalog", empty: "Your local vacancy collection is empty.",
    all: "Select all eligible", none: "Clear selection", publish: "Publish selected",
    pending: "The last request has an unknown outcome. Check the catalog first.",
    linked: "Already in catalog", ready: "Ready to publish", sent: "Published",
    verify: "Link to existing vacancy", remote: "Vacancy ID on site",
    retry: "I checked the catalog and want to retry",
    audience: "All users on this site can see shared vacancies. Review the description and link before publishing. jobAssist may analyze the text. CareerAssist cannot edit or delete a shared vacancy.",
    finished: "Finished", description: "Description to publish", stop: "Stop after this item",
    failed: "Failed", ok: "Published", conflicts: "Possible duplicates",
  },
};

function el(tag, text, className) {
  const node = document.createElement(tag);
  if (text != null) node.textContent = text;
  if (className) node.className = className;
  return node;
}

function btn(text, click, className) {
  const node = el("button", text, className);
  node.type = "button";
  node.onclick = click;
  return node;
}

function label(text, input) {
  const node = el("label");
  node.append(input, document.createTextNode(" " + text));
  return node;
}

export async function renderPublication({site, email, token, lang, invoke, content, isCurrent, back, expired, drafts = new Map()}) {
  const t = words[lang] ?? words.ru;
  function message(cause) {
    const [ru, en] = (cause instanceof Error ? cause.message : String(cause)).split(" / ");
    return lang === "en" && en ? en : ru;
  }

  const section = el("section", null, "publication-panel");
  content.replaceChildren(section);
  const active = () => isCurrent() && section.isConnected;
  let busy = false, stopped = false, changed = false;
  const goBack = btn(t.back, () => back(changed), "section-back");
  function setBusy(state) {
    busy = state;
    goBack.disabled = state;
    controls.inert = list.inert = state;
  }
  const heading = el("div", null, "catalog-connection");
  heading.append(el("h2", t.title), goBack);
  section.append(heading, el("p", [email, site].filter(Boolean).join(" · "), "page-context"));
  const rows = await invoke("publication_preview", {site});
  if (!active()) return;

  const status = el("p");
  status.setAttribute("role", "status");
  const items = [];
  const list = el("div", null, "import-cards");
  const controls = el("div", null, "actions");
  const publish = btn(t.publish, async () => {
    if (busy || !active()) return;
    const chosen = items.filter(row => row.pick.checked && !row.pick.disabled);
    if (!chosen.length) return;
    setBusy(true);
    changed = true;
    stopped = false;
    stop.hidden = false;
    let ok = 0, existing = 0, conflicts = 0, errors = 0;
    const totals = () => [t.ok + " · " + ok, t.linked + " · " + existing, t.conflicts + " · " + conflicts, t.failed + " · " + errors].join("  /  ");
    try {
      for (const row of chosen) {
        if (stopped || !active()) break;
        try {
          const result = await invoke("publish_vacancy", {site, token, item:row.item(), retry:row.retry.checked});
          if (!active()) return;
          row.markLinked(result.remoteId, result.existing);
          if (result.existing) existing++; else ok++;
        } catch (cause) {
          if (!active() || expired?.(cause)) return;
          const reason = message(cause);
          row.note.textContent = reason;
          if (/^(Сайт обнаружил дубликат\.|The site found a duplicate)/u.test(reason)) {
            row.configureRecovery(false);
            conflicts++;
          } else {
            if (/^(Сайт мог сохранить вакансию\.|The site may have saved)/u.test(reason)) row.configureRecovery(true);
            errors++;
          }
        }
        status.textContent = totals();
      }
      status.textContent = t.finished + " · " + totals();
    } finally {
      setBusy(false);
      stop.hidden = true;
      update();
    }
  }, "primary");
  const stop = btn(t.stop, () => { stopped = true; });
  stop.hidden = true;
  function update() {
    const count = items.filter(row => row.pick.checked && !row.pick.disabled).length;
    publish.textContent = t.publish + " (" + count + ")";
    publish.disabled = count === 0 || busy;
  }
  controls.append(
    btn(t.all, () => { for (const row of items) if (!row.pick.disabled) row.pick.checked = true; update(); }),
    btn(t.none, () => { for (const row of items) row.pick.checked = false; update(); }),
    publish
  );
  section.append(el("p", t.audience), controls, stop, status, list);
  if (!rows.length) list.append(el("p", t.empty, "empty"));
  for (const row of rows) {
    const card = el("article", null, "card publication-entry");
    const pick = el("input");
    pick.type = "checkbox";
    pick.onchange = update;
    const note = el("p", t.ready);
    const detail = el("details");
    const description = el("textarea");
    description.setAttribute("aria-label", t.description + " · " + row.title);
    description.value = drafts.get(row.id) ?? row.description;
    description.oninput = () => drafts.set(row.id, description.value);
    description.rows = 4;
    detail.append(el("summary", t.description), description);
    const retry = el("input");
    retry.type = "checkbox";
    const retryLabel = label(t.retry, retry);
    const recovery = el("div", null, "publication-recovery");
    recovery.hidden = true;
    const remote = el("input");
    remote.type = "number";
    remote.min = "1";
    remote.setAttribute("aria-label", t.remote);
    remote.placeholder = t.remote;
    const item = () => ({id:row.id, title:row.title, company:row.company, description:description.value, url:row.url ?? null});

    function markLinked(id, existing = true) {
      note.textContent = (existing ? t.linked : t.sent) + " #" + id;
      pick.checked = false;
      pick.disabled = description.readOnly = recovery.hidden = true;
      drafts.delete(row.id);
    }
    function configureRecovery(uncertain) {
      recovery.hidden = false;
      retryLabel.hidden = !uncertain;
      retry.checked = pick.checked = false;
      pick.disabled = true;
      update();
    }
    retry.onchange = () => { pick.disabled = !retry.checked; pick.checked = retry.checked; update(); };
    const link = btn(t.verify, async () => {
      if (busy || !active()) return;
      const id = Number(remote.value);
      if (!Number.isSafeInteger(id) || id < 1) { remote.focus(); return; }
      setBusy(true);
      try {
        const linked = await invoke("resolve_publication", {site, token, item:item(), remoteId:id});
        if (active()) {
          changed = true;
          markLinked(linked);
        }
      } catch (cause) {
        if (active() && !expired?.(cause)) note.textContent = message(cause);
      } finally {
        setBusy(false);
        update();
      }
    });
    const remoteLabel = el("label", t.remote);
    remoteLabel.append(remote);
    recovery.append(retryLabel, remoteLabel, link);
    card.append(label([row.title, row.company].filter(Boolean).join(" · "), pick));
    if (row.url) card.append(el("small", row.url));
    card.append(detail, note, recovery);
    list.append(card);
    items.push({pick, retry, item, markLinked, configureRecovery, note});
    if (row.remoteId != null) markLinked(row.remoteId);
    else if (row.pending) { note.textContent = t.pending; configureRecovery(true); }
  }
  update();
}
