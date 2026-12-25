import {button, element} from "./application-fields.mjs";
import {providerError, providerNames} from "./ai-draft.mjs";
import {clock} from "./rehearsal-voice.mjs";

// Keep only in-flight analyses across navigation. Completed reports live in SQLite.
const analyses = new Map();

export function createDelivery({id, lang, tr, invoke, isCurrent, options, openSettings, playFrom}) {
  const root = element("section", null, "take-delivery");
  root.id = "take-delivery";
  const label = tr("Подача речи", "Speech delivery");
  root.setAttribute("aria-label", label);
  const toggle = button(label, expand);
  toggle.setAttribute("aria-controls", root.id);
  const stats = element("div", null, "delivery-stats");
  const report = element("div", null, "delivery-report");
  const actions = element("div", null, "delivery-actions");
  const analyze = button("", () => request(true));
  const notice = element("small");
  notice.id = "delivery-notice";
  analyze.setAttribute("aria-describedby", notice.id);
  const setup = button(tr("Настроить ИИ", "Set up AI"), () => openSettings?.());
  const retry = button(tr("Повторить измерение", "Retry measurement"), () => request(false));
  const status = element("small");
  status.id = "delivery-status";
  status.setAttribute("role", "status");
  actions.append(analyze, setup, notice, retry, status);
  root.append(stats, report, actions);

  // A take's audio and transcript are immutable. Requests may outlive its selection.
  const cache = new Map();
  let row, state, markers = [], locked = false;
  const decimal = new Intl.NumberFormat(lang, {maximumFractionDigits: 1});
  const seconds = ms => decimal.format(ms / 1000) + tr(" с", " s");

  function measurements(m) {
    const grid = element("div", null, "delivery-numbers");
    function metric(name, value, hint) {
      const cell = element("div");
      cell.append(element("small", name), element("strong", value), element("small", hint));
      grid.append(cell);
    }
    if (m.reliable) {
      metric(tr("Средний темп", "Average pace"), m.wordsPerMinute + tr(" слов/мин", " wpm"),
        tr("С учётом пауз", "Including pauses"));
      metric(tr("Паузы от 0,5 с", "Pauses ≥ 0.5 s"), m.pauseCount,
        tr("Всего ", "Total ") + seconds(m.pauseMs));
    } else {
      grid.append(element("small", tr("Для оценки темпа и пауз не удалось выделить достаточно речи. Попробуйте записать более длинный ответ в тихом месте.",
        "Too little clear speech to estimate pace or pauses. Try a longer answer in a quiet place.")));
    }
    metric(tr("Возможные слова-паразиты", "Possible fillers"), m.fillers.reduce((n, f) => n + f.count, 0),
      m.fillers.map(f => tr("«" + f.phrase + "»", "“" + f.phrase + "”") + " × " + f.count).join(" · ")
        || tr("Нет совпадений", "No matches"));
    stats.append(grid);
    if (m.reliable && m.longestPauses.length) {
      const pauses = element("div", null, "delivery-pauses");
      pauses.append(element("small", tr("Прослушать паузы", "Replay pauses")));
      markers = m.longestPauses.map(({startMs, durationMs}) => {
        const stamp = clock(Math.floor(startMs / 1000)) + " · " + seconds(durationMs);
        const marker = button("▶ " + stamp, () => playFrom(Math.max(0, startMs / 1000 - 1)));
        marker.setAttribute("aria-label", tr("Прослушать паузу ", "Replay pause ") + stamp);
        marker.title = tr("Воспроизвести за секунду до паузы", "Play from one second before the pause");
        return marker;
      });
      pauses.append(...markers);
      stats.append(pauses);
    }
    stats.append(element("small", tr("Оценки приблизительные. Расшифровка может пропустить слова-паразиты, а найденные выражения могут быть уместны.",
      "Estimates are approximate. Transcription can miss fillers, and matches may be meaningful in context.")));
  }

  function feedback(f, reliable) {
    const list = element("ol");
    for (const text of f.recommendations) list.append(element("li", text));
    report.append(element("strong", tr("Что попробовать в следующем ответе", "What to try in your next answer")), list);
    const notes = reliable ? [[tr("Темп", "Pace"), f.pace], [tr("Паузы", "Pauses"), f.pauses]] : [];
    notes.push([tr("Слова-паразиты", "Fillers"), f.fillers]);
    for (const [name, text] of notes) {
      const line = element("p");
      line.append(element("strong", name + ". "), element("span", text));
      report.append(line);
    }
  }

  function sync(disabled) {
    locked = disabled;
    toggle.disabled = setup.disabled = retry.disabled = locked;
    analyze.disabled = locked || !!state?.pending;
    for (const marker of markers) marker.disabled = locked;
  }

  function render() {
    toggle.setAttribute("data-reviewed", String(!!state?.feedback));
    if (root.hidden) return;
    const {metrics, feedback: result, pending, error} = state;
    const provider = providerNames[options?.()?.provider];
    markers = [];
    stats.replaceChildren();
    report.replaceChildren();
    if (metrics) measurements(metrics);
    if (result) feedback(result, metrics.reliable);
    analyze.hidden = !metrics || !provider;
    analyze.textContent = result ? tr("Оценить ещё раз", "Analyze again") : tr("Оценить подачу с ИИ", "Analyze delivery with AI");
    setup.hidden = !metrics || !!provider || !openSettings;
    retry.hidden = !!metrics || !!pending;
    notice.hidden = !metrics;
    notice.textContent = provider
      ? tr(`В ${provider} отправятся исходная расшифровка и показатели речи. Аудио останется на устройстве.`,
        `${provider} receives the original transcript and speech metrics. Audio stays on this device.`)
      : tr("Для рекомендаций подключите ИИ в настройках.", "Connect AI in settings for recommendations.");
    if (provider && [...row.transcript].length > 20000) {
      notice.textContent += tr(" Отправим первые 20 000 символов.", " Only the first 20,000 characters will be sent.");
    }
    status.className = error ? "workspace-error" : "";
    status.textContent = error || (pending ? (metrics ? tr("ИИ оценивает подачу…", "Analyzing delivery…")
      : tr("Измеряем темп и паузы…", "Measuring pace and pauses…")) : result ? tr("Разбор сохранён", "Feedback saved") : "");
    sync(locked);
  }

  function refresh(task) {
    if (task !== state || !isCurrent()) return;
    render();
    if (root.hidden || locked) return;
    const top = toggle.getBoundingClientRect?.().top;
    if (top >= -40 && top < window.innerHeight) root.scrollIntoView({block: "nearest"});
  }

  async function request(withAI) {
    if (locked || !state || state.pending || !isCurrent()) return;
    const task = state;
    const args = {id, recordingId: row.recordingId};
    if (withAI) {
      const config = options?.();
      if (!config) return render();
      Object.assign(args, config, {language: lang});
    }
    task.pending = true;
    task.error = "";
    render();
    try {
      if (withAI) {
        const job = invoke("interview_take_analyze", args);
        analyses.set(args.recordingId, {id, task, job});
        const result = await job;
        task.metrics = result.metrics;
        task.feedback = result.feedback;
      } else {
        task.metrics = await invoke("interview_take_metrics", args);
      }
    } catch (cause) {
      task.error = providerError(cause, lang);
    } finally {
      task.pending = false;
      if (withAI) analyses.delete(args.recordingId);
      refresh(task);
    }
  }

  function expand() {
    if (!state || locked) return;
    root.hidden = !root.hidden;
    toggle.setAttribute("aria-expanded", String(!root.hidden));
    if (root.hidden) return;
    const loading = !state.metrics && !state.pending ? request(false) : render();
    root.scrollIntoView?.({block: "nearest"});
    return loading;
  }

  function bind(take) {
    row = take;
    root.hidden = true;
    toggle.setAttribute("aria-expanded", "false");
    state = row && cache.get(row.recordingId);
    if (row && !state) {
      state = {...row.delivery};
      cache.set(row.recordingId, state);
    }
    render();
  }
  for (const [recordingId, running] of analyses) {
    if (running.id !== id) continue;
    const {task, job} = running;
    cache.set(recordingId, task);
    const update = () => refresh(task);
    job.then(update, update);
  }
  bind();
  return {root, toggle, bind, sync};
}
