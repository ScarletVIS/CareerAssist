import {providerIcon} from "./vacancy-cards.mjs";
import {applicationLetter} from "./auto-apply-letter.mjs";
import {applicationCriteria} from "./auto-apply-criteria.mjs";
import {configuredProviderOptions, providerError} from "./ai-draft.mjs";
import {element, button, field, generalResumeField, resumeCatalog} from "./application-fields.mjs";
import {createApplyReviews} from "./auto-apply-review.mjs";
import {createAutoApplyHistory} from "./auto-apply-history.mjs";
import {externalFields} from "./external-apply.mjs";
import {telegramFields} from "./telegram-apply.mjs";

function mark(provider) {
  const logo = element("span", null, "directory-logo");
  logo.append(providerIcon(provider));
  return logo;
}

export async function renderAutoApply(ctx) {
  const {toolbar, content, lang, invoke, isCurrent} = ctx;
  const tr = (ru, en) => lang === "en" ? en : ru;
  toolbar.append(element("h1", tr("Автоотклики", "Automatic applications")));
  const page = element("div", null, "application-summary source-directory auto-apply");
  const layout = element("div", null, "directory-layout");
  const choices = element("section", null, "card auto-apply-sources");
  choices.append(element("h2", tr("Источник вакансий", "Job source")));
  const history = createAutoApplyHistory(ctx);
  const views = new Map();
  const refreshChannel = key => views.get(key)?.refresh();
  const reviews = createApplyReviews({...ctx, tr}, refreshChannel);
  layout.append(choices);
  page.append(layout);
  content.append(page);

  let selected;
  function show(view) {
    selected = view;
    for (const item of views.values()) {
      item.choose.setAttribute("aria-pressed", String(item === view));
      item.flow.hidden = item !== view;
    }
  }

  const profile = invoke("get_profile").catch(() => null);
  const sources = invoke("scheduled_sources").then(items => ({items}), cause => ({cause}));
  const keys = ["external", "telegram"];
  await Promise.all(keys.map(async key => {
    const title = key === "telegram" ? "Telegram" : "hh.ru";
    const row = element("div");
    choices.append(row);
    try {
      const snapshot = await invoke(key + "_apply_state");
      if (!isCurrent()) return;
      history.update(key, snapshot.history);
      reviews.update(key, snapshot.reviews);
      const view = createChannel(key, title, snapshot);
      views.set(key, view);
      row.append(view.choose);
      layout.append(view.flow);
      const catalog = await sources;
      if (!catalog.items) throw catalog.cause;
      const [documents, candidate] = await Promise.all([resumeCatalog(invoke, snapshot.rule.resumeId), profile]);
      if (isCurrent()) view.setup(catalog.items, documents, candidate);
    } catch (cause) {
      if (!isCurrent()) return;
      const view = views.get(key);
      const failure = element("p", providerError(cause, lang), "workspace-error");
      failure.setAttribute("role", "alert");
      if (view) view.flow.append(failure);
      else row.append(element("strong", title), failure);
    }
  }));
  if (!isCurrent()) return;
  const activity = element("div", null, "directory-left");
  activity.append(reviews.section, history.element);
  layout.append(activity);
  page.append(reviews.dialog);
  const ready = keys.map(key => views.get(key)).filter(Boolean);
  if (!selected && ready.length) show(ready.find(view => view.enabled()) ?? ready[0]);
  return refreshChannel;

  function createChannel(key, title, {rule, contacts}) {
    const telegram = key === "telegram";
    const provider = telegram ? "telegram" : "hh";
    const scope = telegram ? "channelIds" : "searchIds";
    const flow = element("section", null, "card directory-detail auto-apply-editor");
    flow.id = "auto-apply-" + key;
    flow.hidden = true;
    const choose = button(null, () => show(view));
    choose.className = "directory-row";
    choose.setAttribute("aria-label", title);
    choose.setAttribute("aria-controls", flow.id);
    choose.setAttribute("aria-pressed", "false");
    const status = element("span", null, "auto-apply-state");
    status.setAttribute("role", "status");
    status.id = flow.id + "-status";
    choose.setAttribute("aria-describedby", status.id);
    choose.append(mark(provider), element("strong", title), status);

    const header = element("div", null, "directory-heading");
    const caption = element("div");
    const count = element("small");
    caption.append(element("h2", title), count);
    const pauseLabel = tr("Приостановить", "Pause submissions");
    const pause = button(pauseLabel, () => save(null));
    pause.setAttribute("aria-label", pauseLabel + " · " + title);
    header.append(mark(provider), caption, pause);
    const error = element("p", null, "workspace-error");
    error.setAttribute("role", "alert");
    const notice = element("p", null, "auto-apply-notice");
    notice.setAttribute("role", "status");
    flow.append(header, error, notice);

    let ids;
    let writing = false;
    let generation = 0;
    const view = {choose, flow, refresh, setup, enabled: () => rule.enabled};

    function updateSources(catalog) {
      ids = catalog.filter(s => s.provider === provider && s.mode === "active").map(s => s.id);
    }
    function setup(catalog, documents, profile) {
      updateSources(catalog);
      const configure = button(tr("Настроить поиск", "Manage scheduled search"), ctx.openSources);
      configure.className = "directory-minor";
      flow.append(configure);
      const context = {...ctx, tr, profile, contacts};
      const form = element("form", null, "workspace-form");
      form.onsubmit = event => event.preventDefault();
      const criteria = applicationCriteria(context, form, rule.filters, rule.intervalMinutes);
      const check = element("input");
      check.type = "checkbox";
      check.checked = rule.requireConfirmation;
      const approval = element("label", null, "intake-choice apply-confirmation");
      approval.append(check, element("span", tr("Ждать подтверждения перед отправкой", "Wait for approval before sending")));
      const change = element("p", null, "application-summary-note");
      change.setAttribute("role", "status");
      function explainChange() {
        delivery.hidden = blocked || check.checked;
        reviewNote.hidden = blocked || !check.checked;
        change.hidden = !rule.enabled || rule.requireConfirmation === check.checked;
        change.textContent = change.hidden ? "" : check.checked
          ? tr("Сохраните изменения. До этого отклики отправляются автоматически.",
            "Save changes to start reviewing. Until then, applications are sent automatically.")
          : tr("После сохранения очередь очистится. Новые отклики будут отправляться без подтверждения.",
            "Saving clears the queue. Future applications will be sent without approval.");
      }
      check.onchange = explainChange;
      const advanced = element("details", null, "auto-apply-advanced");
      const summary = element("summary");
      const brief = element("small");
      const label = element("span");
      label.append(element("strong", tr("Резюме и отправка", "Résumé and delivery")), brief);
      summary.append(label);
      const details = element("div", null, "workspace-form");
      advanced.append(summary, details);
      const resume = generalResumeField(details, documents, rule.resumeId || documents.latest, lang, tr, ctx.openResumes);
      const limit = field(details, tr("Дневной лимит", "Daily limit"), "input", {
        type: "number", min: "1", max: "200", step: "1", required: true, value: String(rule.dailyLimit),
      });
      const delivery = element("p", null, "application-summary-note");
      const extra = telegram ? telegramFields(context, details, delivery) : externalFields(context, details, rule, delivery);
      const letter = applicationLetter(context, details, telegram, !!rule.filters?.includeCases);
      advanced.open = Boolean(letter.provider && rule.letterProvider && rule.letterProvider !== letter.provider);
      const missing = [
        !resume.available && tr("Добавьте резюме", "Add a résumé"),
        (!letter.profileReady || (!telegram && !contacts)) && tr("Заполните профиль", "Complete your profile"),
        !letter.provider && tr("Подключите ИИ", "Set up AI"),
      ].filter(Boolean);
      const blocked = missing.length > 0;
      resume.select.oninvalid = limit.oninvalid = () => { advanced.open = true; };
      function describe() {
        brief.textContent = blocked ? missing.join(" · ") : [resume.select.selectedOptions[0]?.textContent, tr(`до ${limit.value} в день`, `up to ${limit.value} per day`),
          letter.name].filter(Boolean).join(" · ");
      }
      resume.select.onchange = limit.oninput = describe;
      describe();

      const confirm = button(null, () => {
        if (writing || selected !== view || blocked || !form.reportValidity() || !resume.select.value) return;
        return save({enabled: true, [scope]: ids, requireConfirmation: check.checked, intervalMinutes: criteria.intervalMinutes,
          resumeId: Number(resume.select.value), dailyLimit: Number(limit.value),
          filters: {...criteria.values(), includeCases: letter.includeCases},
          letterProvider: letter.provider, ...extra.values()});
      });
      confirm.className = "primary";
      const reviewNote = element("p", tr(
        "ИИ подготовит текст заранее. Проверьте получателя, сообщение и резюме в разделе «Ждут подтверждения». Без вашего решения отклик не уйдёт.",
        "AI prepares the text in advance. Check the recipient, message and résumé under Awaiting approval. Nothing is sent until you approve."
      ), "application-summary-note");
      form.append(approval, change, advanced, delivery, reviewNote, confirm);
      flow.append(form);
      form.oninput = () => { notice.textContent = ""; };
      view.showSettings = () => { advanced.open = true; };
      view.updateControls = () => {
        form.inert = writing;
        configure.hidden = ids.length > 0;
        explainChange();
        letter.update?.(rule.letterProvider);
        confirm.disabled = writing || blocked;
        confirm.textContent = rule.enabled ? tr("Сохранить изменения", "Save changes") : tr("Включить автоотклики", "Enable automatic submissions");
      };
      update();
    }

    function update() {
      const ai = configuredProviderOptions(ctx.aiPreferences)?.provider;
      const saved = new Set(rule[scope]);
      const active = ids?.filter(id => saved.has(id)).length;
      const waiting = !ai || rule.letterProvider !== ai;
      status.textContent = !rule.enabled ? tr("Выключено", "Off")
        : waiting ? tr("Настройте ИИ", "Set up AI")
        : active === 0 ? tr("Ждём вакансии", "Waiting for jobs")
        : rule.requireConfirmation ? tr("С проверкой", "With approval") : tr("Включено", "On");
      status.className = "auto-apply-state" + (rule.enabled && !waiting && active !== 0 ? " is-active" : "");
      if (ids?.length) {
        count.textContent = telegram ? tr(`Все активные каналы · ${ids.length}`, `All active channels · ${ids.length}`)
          : tr(`Все активные поиски · ${ids.length}`, `All active searches · ${ids.length}`);
        count.textContent += tr(" · Новые подключатся автоматически", " · New ones included automatically");
        if (rule.enabled && active !== ids.length) {
          count.textContent = tr(`Сейчас активно · ${active}. После сохранения · ${ids.length}.`,
            `Active now · ${active}. After saving · ${ids.length}.`);
        }
      } else if (ids) {
        count.textContent = telegram ? tr("Новые активные каналы подключатся автоматически", "New active channels will be included automatically")
          : tr("Новые активные поиски подключатся автоматически", "New active searches will be included automatically");
      }
      pause.hidden = !rule.enabled;
      pause.disabled = writing;
      view.updateControls?.();
    }
    async function save(next) {
      if (writing || !isCurrent()) return;
      writing = true;
      generation++;
      error.textContent = notice.textContent = "";
      update();
      try {
        if (next) await invoke(key + "_apply_save", telegram ? {rule: next} : {rule: next, reviewedContacts: contacts});
        else await invoke(key + "_apply_pause");
        if (!isCurrent()) return;
        rule = next ?? {...rule, enabled: false};
        reviews.update(key, []);
        notice.textContent = next ? tr("Настройки сохранены", "Settings saved") : tr("Отправка приостановлена", "Submissions paused");
      } catch (cause) {
        if (isCurrent()) {
          error.textContent = providerError(cause, lang);
          if (next) view.showSettings();
        }
      } finally {
        writing = false;
        if (isCurrent()) update();
      }
    }
    async function refresh() {
      if (writing || !isCurrent()) return;
      const read = ++generation;
      const [snapshot, catalog] = await Promise.all([invoke(key + "_apply_state"), invoke("scheduled_sources").catch(() => null)]);
      if (writing || !isCurrent() || read !== generation) return;
      if (catalog) updateSources(catalog);
      rule = snapshot.rule;
      update();
      history.update(key, snapshot.history);
      reviews.update(key, snapshot.reviews);
    }
    update();
    return view;
  }
}
