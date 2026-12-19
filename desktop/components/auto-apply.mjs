import {telegramChannelPicker} from "./auto-apply-channel.mjs";
import {applicationLetter} from "./auto-apply-letter.mjs";
import {applicationCriteria} from "./auto-apply-criteria.mjs";
import {configuredProviderOptions, providerError} from "./ai-draft.mjs";
import {element, button, field, choiceField, generalResumeField, resumeCatalog} from "./application-fields.mjs";
import {createAutoApplyHistory} from "./auto-apply-history.mjs";
import {externalFields} from "./external-apply.mjs";
import {telegramFields} from "./telegram-apply.mjs";

export async function renderAutoApply(ctx) {
  const {toolbar, content, lang, invoke, isCurrent} = ctx;
  const tr = (ru, en) => lang === "en" ? en : ru;
  toolbar.append(element("h1", tr("Автоотклики", "Automatic applications")));
  const page = element("div", null, "application-summary auto-apply");
  const wizard = element("section", null, "card auto-apply-wizard");
  const steps = element("ol", null, "auto-apply-steps");
  const titles = [tr("Канал", "Channel"), tr("Резюме и лимит", "Résumé and limit"), tr("Проверка", "Review")];
  const markers = titles.map((title, i) => element("li", (i + 1) + ". " + title));
  steps.append(...markers);
  const heading = element("h2");
  heading.tabIndex = -1;
  const choices = element("div", null, "auto-apply-choices");
  const notice = element("p", null, "auto-apply-notice");
  notice.setAttribute("role", "status");
  const history = createAutoApplyHistory(ctx);
  wizard.append(steps, heading, choices, notice);
  page.append(wizard, history.element);
  content.append(page);

  const channels = ["external", "telegram"];
  const views = new Map();
  let selected;
  let step = 0;
  function show(channel, next, focus = true) {
    selected = channel;
    step = next;
    notice.textContent = "";
    markers.forEach((marker, i) => {
      if (i === step) marker.setAttribute("aria-current", "step");
      else marker.removeAttribute("aria-current");
    });
    heading.textContent = step === 0 ? tr("Куда отправлять отклики?", "Where should applications go?")
      : step === 1 ? channel.title : tr("Проверьте настройки", "Review your settings");
    choices.hidden = step !== 0;
    for (const view of views.values()) {
      view.choose.setAttribute("aria-pressed", String(view === selected));
      view.flow.hidden = view !== selected;
      view.panels.forEach((panel, i) => { panel.hidden = i !== step; });
      view.error.textContent = "";
    }
    if (focus) heading.focus();
  }

  show(null, 0, false);
  const profile = Promise.resolve().then(() => invoke("get_profile")).catch(() => null);
  const sources = Promise.resolve().then(() => invoke("scheduled_sources")).then(items => ({items}), cause => ({cause}));
  await Promise.all(channels.map(async key => {
    const telegram = key === "telegram";
    const title = telegram ? "Telegram" : tr("Сайты работодателей", "Employer websites");
    const card = element("div", null, "auto-apply-choice");
    choices.append(card);
    try {
      const snapshot = await invoke(key + "_apply_state");
      if (!isCurrent()) return;
      history.update(key, snapshot.history);
      const catalog = await sources;
      if (!isCurrent()) return;
      const view = createChannel(key, title, snapshot, catalog.items);
      views.set(key, view);
      view.choose.setAttribute("aria-pressed", "false");
      card.append(view.choose, view.pause, view.pauseError);
      wizard.append(view.flow);
      if (!catalog.items) throw catalog.cause;
      const [documents, candidate] = await Promise.all([resumeCatalog(invoke, snapshot.rule.resumeId), profile]);
      if (isCurrent()) view.setup(documents, candidate);
    } catch (cause) {
      if (!isCurrent()) return;
      const error = element("p", providerError(cause, lang), "workspace-error");
      error.setAttribute("role", "alert");
      if (!views.has(key)) card.append(element("strong", title));
      card.append(error);
    }
  }));
  if (!isCurrent()) return;
  return key => views.get(key)?.refresh();

  function createChannel(key, title, {rule, contacts}, catalog) {
    const telegram = key === "telegram";
    let available = catalog?.filter(s => s.provider === (telegram ? "telegram" : "hh") && s.mode === "active");
    const sourceTitle = telegram ? tr("Каналы с вакансиями", "Job channels") : tr("Поиск hh.ru", "Scheduled hh.ru search");
    const flow = element("section", null, "auto-apply-flow");
    flow.id = "auto-apply-" + key;
    flow.hidden = true;
    const choose = button(null, () => show(view, 0, false));
    choose.disabled = true;
    choose.setAttribute("aria-label", title);
    choose.setAttribute("aria-controls", flow.id);
    const status = element("span", null, "auto-apply-state");
    status.setAttribute("role", "status");
    const description = element("span", null, "auto-apply-description");
    status.id = flow.id + "-status";
    description.id = flow.id + "-summary";
    choose.setAttribute("aria-describedby", status.id + " " + description.id);
    choose.append(element("strong", title), status, description);
    const pauseLabel = tr("Приостановить", "Pause submissions");
    const pause = button(pauseLabel, () => save(false));
    pause.setAttribute("aria-label", pauseLabel + " · " + title);
    const pauseError = element("p", null, "workspace-error");
    pauseError.setAttribute("role", "alert");

    const error = element("p", null, "workspace-error");
    error.setAttribute("role", "alert");
    const view = {title, flow, choose, pause, pauseError, panels: [], error, refresh, setup};
    let pendingRule;
    let writing = false;
    let generation = 0;

    function setup(documents, profile) {
      const context = {...ctx, tr, profile, contacts};
      const sourceForm = element("form", null, "workspace-form");
      const prompt = available.length ? tr("Выберите поиск", "Choose a search") : tr("Нет активного поиска hh.ru", "No active hh.ru search");
      const source = telegram
        ? telegramChannelPicker(context, sourceForm, catalog, rule.channelIds, () => {
          available = source.activeSources;
          update();
        })
        : choiceField(sourceForm, sourceTitle, [["", prompt], ...available.map(s => [String(s.id), s.name || s.query])],
          {lang, required: true, value: rule.searchId});
      const criteria = applicationCriteria(context, sourceForm, rule.filters);
      const manage = button(tr("Настроить источники и расписание", "Manage sources and schedule"), ctx.openSources);
      const next = element("button", tr("Далее", "Next"), "primary");
      next.type = "submit";
      const sourceActions = element("div", null, "actions");
      const collapse = button(tr("Свернуть", "Collapse"), () => show(null, 0));
      sourceActions.append(collapse, manage, next);

      const details = element("form", null, "workspace-form");
      const fields = element("div", null, "auto-apply-fields");
      const resume = generalResumeField(fields, documents, rule.resumeId, lang, tr, ctx.openResumes);
      const limitTitle = telegram ? tr("Общий дневной лимит", "Shared daily limit")
        : tr("Дневной лимит отправок", "Daily submission limit");
      const limit = field(fields, limitTitle, "input", {
        type: "number", min: "1", max: "200", step: "1", required: true, value: String(rule.dailyLimit),
      });
      details.append(fields);
      const review = element("button", tr("Проверить настройки", "Review settings"), "primary");
      review.type = "submit";
      const extra = telegram ? telegramFields(context, sourceForm) : externalFields(context, details, rule);
      const letter = applicationLetter(context, details, telegram, !rule.letterProvider || !!rule.filters?.includeCases);
      review.disabled = !resume.available || !letter.ready || (!telegram && !contacts);
      sourceForm.append(sourceActions);
      const back = tr("Назад", "Back");
      const detailActions = element("div", null, "actions");
      detailActions.append(button(back, () => show(view, 0)), review);
      details.append(detailActions);

      const confirmation = element("div", null, "workspace-form");
      const summary = element("dl", null, "auto-apply-review");
      const explanation = element("p", null, "application-summary-note");
      const confirm = button(null, () => save(true));
      confirm.className = "primary";
      const change = button(back, () => show(view, 1));
      const actions = element("div", null, "actions");
      actions.append(change, confirm);
      confirmation.append(summary, explanation, error, actions);
      view.panels = [sourceForm, details, confirmation];
      flow.append(...view.panels);
      choose.disabled = false;
      view.updateControls = () => {
        letter.update?.(rule.letterProvider);
        confirm.disabled = change.disabled = writing;
        next.disabled = writing || (telegram ? !source.ready : !available.length);
        confirm.textContent = rule.enabled ? tr("Сохранить изменения", "Save changes") : tr("Включить автоотклики", "Enable automatic submissions");
      };
      view.updateControls();

      sourceForm.onsubmit = event => {
        event.preventDefault();
        if (view === selected && step === 0 && (telegram ? source.ready : source.value) && !writing) show(view, 1);
      };
      details.onsubmit = event => {
        event.preventDefault();
        if (selected !== view || step !== 1 || !resume.select.value || review.disabled || writing) return;
        const target = telegram ? {channelIds: source.channelIds} : {searchId: Number(source.value)};
        pendingRule = {enabled: true, ...target, resumeId: Number(resume.select.value),
          dailyLimit: Number(limit.value), filters: {...criteria.values(), includeCases: letter.includeCases},
          letterProvider: letter.provider, ...extra.values()};
        summary.replaceChildren();
        const add = (label, value) => summary.append(element("dt", label), element("dd", value));
        add(titles[0], title);
        if (telegram) {
          const channels = element("dd", source.label, "auto-apply-review-channels");
          channels.tabIndex = 0;
          summary.append(element("dt", sourceTitle + " · " + pendingRule.channelIds.length), channels);
        } else add(sourceTitle, source.selectedOptions[0].textContent);
        criteria.review(pendingRule.filters, add);
        add(tr("Резюме", "Résumé"), resume.select.selectedOptions[0].textContent);
        add(limitTitle, String(pendingRule.dailyLimit));
        letter.review(add);
        explanation.textContent = extra.review(pendingRule, add) + " " +
          tr("Отправка работает для новых вакансий, пока CareerAssist запущен.",
            "Only new vacancies are processed while CareerAssist is running.");
        show(view, 2);
      };
    }

    function update() {
      const ids = new Set(telegram ? rule.channelIds : [rule.searchId]);
      const current = available?.filter(source => ids.has(source.id));
      const name = current?.length > 1 ? tr(`Каналов · ${current.length}`, `Channels · ${current.length}`)
        : current?.[0]?.name || current?.[0]?.query;
      const provider = configuredProviderOptions(ctx.aiPreferences)?.provider;
      const waiting = rule.enabled && (!provider || rule.letterProvider !== provider);
      status.textContent = !rule.enabled ? tr("Выключено", "Off")
        : waiting ? tr("Требуется настройка ИИ", "AI setup needed")
        : name || !available ? tr("Включено", "On")
        : tr("Ожидает запуска расписания", "Waiting for schedule");
      status.className = "auto-apply-state" + (rule.enabled && !waiting && (name || !available) ? " is-active" : "");
      description.textContent = name ? name + " · " + tr(`до ${rule.dailyLimit} в день`, `up to ${rule.dailyLimit} per day`)
        : telegram ? tr("Личные сообщения по объявлениям в канале", "Direct messages for channel posts")
        : tr("Формы по ссылкам из вакансий hh.ru", "Application forms linked from hh.ru");
      pause.hidden = !rule.enabled;
      pause.disabled = writing;
      view.updateControls?.();
    }
    async function save(enable) {
      if (writing || !isCurrent() || (enable && (selected !== view || step !== 2 || !pendingRule))) return;
      writing = true;
      generation++;
      const feedback = enable ? error : pauseError;
      feedback.textContent = "";
      update();
      try {
        if (enable) await invoke(key + "_apply_save", telegram ? {rule: pendingRule} : {rule: pendingRule, reviewedContacts: contacts});
        else await invoke(key + "_apply_pause");
        if (!isCurrent()) return;
        rule = enable ? pendingRule : {...rule, enabled: false};
        if (enable) show(null, 0);
        notice.textContent = title + " · " + (enable ? tr("Настройки сохранены", "Settings saved") : tr("Отправка приостановлена", "Submissions paused"));
      } catch (cause) {
        if (isCurrent()) feedback.textContent = providerError(cause, lang);
      } finally {
        writing = false;
        if (isCurrent()) update();
      }
    }
    async function refresh() {
      if (writing || !isCurrent()) return;
      const read = ++generation;
      const snapshot = await invoke(key + "_apply_state");
      if (writing || !isCurrent() || read !== generation) return;
      rule = snapshot.rule;
      update();
      history.update(key, snapshot.history);
    }
    update();
    return view;
  }
}
