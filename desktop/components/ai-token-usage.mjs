import {button, element} from "./application-fields.mjs";

const total = day => day.inputTokens + day.outputTokens;

export function tokenUsageCard({lang, invoke, isCurrent}) {
  const tr = (ru, en) => lang === "en" ? en : ru;
  const number = new Intl.NumberFormat(lang);
  const date = new Intl.DateTimeFormat(lang, {day: "numeric", month: "short", timeZone: "UTC"});
  const card = element("section", null, "card settings-section token-usage");
  const heading = element("div", null, "actions");
  const reload = button(tr("Обновить", "Refresh"), refresh);
  reload.setAttribute("aria-label", tr("Обновить расход токенов", "Refresh token usage"));
  heading.append(element("h2", tr("Расход токенов", "Token usage")), reload);
  const chart = element("div", null, "token-usage-chart");
  const status = element("p");
  status.setAttribute("role", "status");
  const help = element("p", tr(
    "Учитываются только данные от провайдеров по запросам из CareerAssist. Самая длинная полоса показывает максимум за 7 дней.",
    "Only usage reported by providers for requests from CareerAssist is included. The longest bar shows the 7-day peak."));
  card.append(heading, chart, status, help);
  let request = 0;

  function count(day) {
    const value = number.format(total(day));
    if (!day.unreported) return value;
    return total(day) ? tr(`Не менее ${value}`, `At least ${value}`) : tr("Нет данных", "No data");
  }

  function show(days) {
    const week = {inputTokens: 0, outputTokens: 0, unreported: 0};
    for (const day of days) {
      week.inputTokens += day.inputTokens;
      week.outputTokens += day.outputTokens;
      week.unreported += day.unreported;
    }
    const summary = element("dl", null, "token-usage-summary");
    for (const [label, period] of [
      [tr("Сегодня", "Today"), days.at(-1)],
      [tr("Последние 7 дней", "Last 7 days"), week],
    ]) {
      const row = element("div");
      const value = element("dd");
      value.append(element("strong", count(period)));
      if (!period.unreported || total(period)) {
        const input = number.format(period.inputTokens);
        const output = number.format(period.outputTokens);
        value.append(element("small", tr(`Входящие ${input} · Исходящие ${output}`, `Input ${input} · Output ${output}`)));
      }
      row.append(element("dt", label), value);
      summary.append(row);
    }
    const daily = element("dl", null, "token-usage-days");
    const peak = Math.max(...days.map(total));
    for (const day of days) {
      const row = element("div");
      const value = element("dd");
      const bar = element("progress");
      bar.setAttribute("aria-hidden", "true");
      bar.max = peak || 1;
      bar.value = total(day);
      value.append(bar, element("span", count(day)));
      row.append(element("dt", date.format(new Date(day.date))), value);
      daily.append(row);
    }
    chart.replaceChildren(summary, daily);
    const missing = number.format(week.unreported);
    status.textContent = week.unreported ? tr(
      `Запросов без данных о токенах за 7 дней — ${missing}. Они не включены в итог.`,
      `Requests without token counts in the last 7 days — ${missing}. These are excluded from the totals.`)
      : peak ? "" : tr("За последние 7 дней расхода пока нет.", "No usage recorded in the last 7 days.");
  }

  async function refresh() {
    const current = ++request;
    reload.disabled = true;
    status.className = "";
    status.textContent = tr("Загружаем статистику…", "Loading usage…");
    try {
      const days = await invoke("ai_token_usage");
      if (isCurrent() && current === request) show(days);
    } catch {
      if (!isCurrent() || current !== request) return;
      chart.replaceChildren();
      status.className = "workspace-error";
      status.textContent = tr("Не удалось загрузить расход токенов. Попробуйте ещё раз.",
        "Could not load token usage. Please try again.");
    } finally {
      if (isCurrent() && current === request) reload.disabled = false;
    }
  }

  return {card, refresh};
}
