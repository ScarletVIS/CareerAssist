function node(tag, text, className) {
  const element = document.createElement(tag);
  if (text != null) element.textContent = text;
  if (className) element.className = className;
  return element;
}

export function publicationHistory(events, lang, today = new Date()) {
  const tr = (ru, en) => lang === "en" ? en : ru;
  const section = node("section", null, "publication-history");
  section.append(node("h2", tr("История публикаций", "Publication history")));
  if (!events.length) {
    section.append(node("p", tr("Пока нет данных о публикациях.", "No posting history yet."), "vacancy-muted"));
    return section;
  }

  const formatter = new Intl.DateTimeFormat(lang, {day:"numeric", month:"short", year:"numeric", timeZone:"UTC"});
  const rows = [...events].sort((a,b) => b.day.localeCompare(a.day));
  const first = rows.at(-1);
  const confirmed = rows.filter(row => row.confirmed).length;
  const now = Date.UTC(today.getFullYear(), today.getMonth(), today.getDate());
  const days = Math.max(0, Math.floor((now - Date.parse(first.day)) / 86400000));
  const duration = days === 0 ? tr("Сегодня", "Today") : tr(days + " дн. назад", days + (days === 1 ? " day ago" : " days ago"));
  const counts = node("p", null, "publication-count");
  counts.append(node("strong", tr("Публикаций", "Postings") + " · " + rows.length));
  section.append(counts, node("p", tr("Первая отметка", "First seen") + " · " + duration));
  const timeline = node("ol");
  const more = node("button", tr("Показать ещё", "Show more"));
  more.type = "button";
  let shown = 0;
  function appendPage() {
    const end = Math.min(shown + 8, rows.length);
    for (; shown < end; shown++) {
      const event = rows[shown];
      const entry = node("li");
      const date = node("time", formatter.format(new Date(event.day)));
      date.dateTime = event.day;
      const host = new URL(event.source).hostname.replace(/^www\./u, "");
      const label = event.confirmed ? tr("Опубликовано", "Published") : tr("Обнаружено", "First seen");
      const source = node("span", label + " · " + host);
      source.title = event.source;
      entry.append(date, source);
      timeline.append(entry);
    }
    more.hidden = shown >= rows.length;
  }
  more.onclick = appendPage;
  appendPage();
  section.append(timeline, more);
  if (confirmed < rows.length) {
    section.append(node("small", tr("«Обнаружено» — день, когда приложение впервые встретило ссылку без даты публикации.",
      "“First seen” is the first time CareerAssist found a link without a publication date.")));
  }
  if (rows.length > 1) {
    section.append(node("small", tr("Повторы могут означать длительный поиск или набор нескольких сотрудников. Сами по себе они не доказывают обман.",
      "Reposts may indicate a long search or several openings. They alone do not prove fraud.")));
  }
  return section;
}
