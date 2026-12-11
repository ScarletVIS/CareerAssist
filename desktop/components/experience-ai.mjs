import {providerError} from "./ai-draft.mjs";
import {buildImportReview} from "./cv-import.mjs";
import {vacancyAnalysisOptions} from "./vacancy-analysis.mjs";
import {text as uiText} from "../i18n.mjs";

const maxRequestChars = 32_000;
const maxAnswerChars = 2_000;
const length = value => Array.from(value).length;

function node(tag, text, className) {
  const element = document.createElement(tag);
  if (text != null) element.textContent = text;
  if (className) element.className = className;
  return element;
}

function button(text, className) {
  const element = node("button", text, className);
  element.type = "button";
  return element;
}

function textField(text, rows) {
  const label = node("label", text);
  const input = node("textarea");
  input.rows = rows;
  label.append(input);
  return {label, input};
}

export function openExperienceAi({lang, invoke, aiPreferences, afterSave, notice}) {
  const tr = (ru, en) => lang === "en" ? en : ru;
  const t = {
    heading: uiText(lang, "addExperienceAi"),
    source: tr("Исходное описание", "Original description"),
    input: tr("Какой опыт добавить?", "What experience would you like to add?"),
    example: tr("Например, опишите задачу, что вы сделали и какой результат получили.",
      "For example, describe the task, what you did and what happened as a result."),
    generate: tr("Подготовить черновик", "Prepare draft"),
    questions: tr("Уточняющие вопросы", "Follow-up questions"),
    refine: tr("Отправить ответы", "Send answers"),
    optional: tr("Ответьте на любые вопросы или перейдите к проверке черновика.",
      "Answer any questions or continue to review the draft."),
    continue: tr("Перейти к проверке", "Review draft"),
    ready: tr("Проверьте поля и выберите карточки для сохранения.", "Review the fields and select the records to save."),
    review: tr("Карточки опыта", "Experience records"),
    save: tr("Сохранить выбранное", "Save selected"),
    close: tr("Закрыть", "Close"),
    generating: tr("Готовим черновик…", "Preparing the draft…"),
    saving: tr("Сохраняем опыт…", "Saving experience…"),
    required: tr("Опишите опыт, который хотите добавить.", "Describe the experience you want to add."),
    tooLong: tr("Сократите описание и уточнения до 32 000 символов суммарно.",
      "Shorten the description and clarifications to 32,000 characters in total."),
    answerTooLong: tr("Сократите ответ до 2 000 символов.", "Shorten the answer to 2,000 characters."),
    empty: tr("Добавьте больше деталей о своём опыте.", "Add more detail about your experience."),
    incomplete: tr("Заполните обязательные поля выбранных карточек.", "Fill in the required fields of the selected records."),
  };
  const provider = vacancyAnalysisOptions(aiPreferences);
  const providerName = {codex: "OpenAI", claude: "Anthropic"};
  const hint = !provider ? tr("Подключите провайдера ИИ в настройках.", "Connect an AI provider in Settings.")
    : provider.provider === "ollama" ? tr("Описание и ответы получит локальная модель Ollama.",
      "The local Ollama model receives the description and answers.")
    : tr(`Описание и ответы будут отправлены в ${providerName[provider.provider]}.`,
      `The description and answers are sent to ${providerName[provider.provider]}.`);
  const dialog = node("dialog", null, "import-review-dialog");
  dialog.id = "experience-ai-dialog";
  const heading = node("h2", t.heading);
  heading.id = "experience-ai-heading";
  dialog.setAttribute("aria-labelledby", heading.id);
  const source = node("details");
  source.open = true;
  const sourcePanel = node("div", null, "workspace-form");
  const {label, input} = textField(t.input, 6);
  input.placeholder = t.example;
  const generate = button(t.generate, "primary");
  const sourceActions = node("div", null, "actions");
  sourceActions.append(generate);
  sourcePanel.append(label, node("small", hint), sourceActions);
  source.append(node("summary", t.source), sourcePanel);
  const questions = node("fieldset", null, "profile-section workspace-form");
  questions.hidden = true;
  const status = node("p");
  status.setAttribute("role", "status");
  const errors = node("p", null, "workspace-error");
  errors.setAttribute("role", "alert");
  const review = node("section", null, "cv-import-review workspace-form");
  review.tabIndex = -1;
  review.setAttribute("aria-label", t.review);
  review.hidden = true;
  const save = button(t.save, "primary");
  const close = button(t.close);
  const footer = node("footer");
  footer.append(save, close);
  dialog.append(heading, source, status, questions, review, errors, footer);
  document.body.append(dialog);

  let clarifications = [], pending = false, saving = false, proposal;
  function sync() {
    const busy = pending || saving;
    source.inert = questions.inert = review.inert = busy;
    generate.disabled = !provider || busy;
    save.hidden = review.hidden;
    save.disabled = busy || !proposal?.hasSelection();
    close.disabled = saving;
  }

  function showReview() {
    questions.hidden = true;
    review.hidden = false;
    status.textContent = t.ready;
    errors.textContent = "";
    sync();
    if (!pending) review.focus();
  }

  function showQuestions(items, hasDraft) {
    questions.replaceChildren(node("legend", t.questions));
    if (hasDraft) questions.append(node("small", t.optional));
    const refine = button(t.refine, "primary");
    const fields = items.map(question => {
      const {label, input} = textField(question, 2);
      questions.append(label);
      return {question, input};
    });
    const answers = () => fields.map(({question, input}) => ({question, answer: input.value.trim()}))
      .filter(({answer}) => answer);
    const syncAnswers = () => { refine.disabled = answers().length === 0; };
    for (const {input} of fields) input.oninput = syncAnswers;
    refine.onclick = () => request([...clarifications, ...answers()]);
    syncAnswers();
    const actions = node("div", null, "actions");
    actions.append(refine);
    if (hasDraft) {
      const proceed = button(t.continue);
      proceed.onclick = showReview;
      actions.append(proceed);
    }
    questions.append(actions);
    questions.hidden = false;
    return fields[0].input;
  }

  async function request(nextClarifications) {
    if (!dialog.open || !provider || pending || saving) return;
    const text = input.value.trim();
    errors.textContent = "";
    if (!text) {
      errors.textContent = t.required;
      input.focus();
      return;
    }
    if (nextClarifications.some(({answer}) => length(answer) > maxAnswerChars)) {
      errors.textContent = t.answerTooLong;
      return;
    }
    const total = nextClarifications.reduce((n, {question, answer}) => n + length(question) + length(answer), length(text));
    if (total > maxRequestChars) {
      errors.textContent = t.tooLong;
      return;
    }
    pending = true;
    status.textContent = t.generating;
    sync();
    let focus;
    try {
      const response = await invoke("ai_draft_experience", {...provider, text, language: lang, clarifications: nextClarifications});
      if (!dialog.open) return;
      const {workplaces, projects, achievements, cases} = response.draft;
      const hasDraft = [workplaces, projects, achievements, cases].some(items => items?.length);
      if (!hasDraft && !response.questions.length) {
        errors.textContent = t.empty;
        return;
      }
      clarifications = nextClarifications;
      review.replaceChildren();
      proposal = hasDraft ? buildImportReview(review, {workplaces, projects, achievements, cases}, tr, sync, true) : undefined;
      source.open = false;
      sourceActions.hidden = true;
      if (response.questions.length) {
        focus = showQuestions(response.questions, hasDraft);
      } else {
        showReview();
        focus = review;
      }
    } catch (cause) {
      if (dialog.open) errors.textContent = providerError(cause, lang);
    } finally {
      pending = false;
      if (dialog.open) {
        status.textContent = review.hidden ? "" : t.ready;
        sync();
        focus?.focus();
      }
    }
  }

  input.oninput = () => {
    clarifications = [];
    proposal = undefined;
    sourceActions.hidden = false;
    questions.hidden = review.hidden = true;
    questions.replaceChildren();
    review.replaceChildren();
    status.textContent = errors.textContent = "";
    sync();
  };
  generate.onclick = () => request([]);
  save.onclick = async () => {
    if (save.disabled || !dialog.open) return;
    const draft = proposal.read();
    if (!draft) {
      errors.textContent = t.incomplete;
      return;
    }
    errors.textContent = "";
    saving = true;
    status.textContent = t.saving;
    sync();
    let result;
    try {
      result = await invoke("apply_cv_import", {draft});
    } catch (cause) {
      errors.textContent = providerError(cause, lang);
      status.textContent = t.ready;
      saving = false;
      sync();
      return;
    }
    dialog.close();
    notice?.([
      tr(`Добавлено записей — ${result.added}`, `Records added — ${result.added}`),
      result.existing ? tr(`уже есть — ${result.existing}`, `already present — ${result.existing}`) : "",
    ].filter(Boolean).join(" · "));
    try {
      await afterSave?.(draft);
    } catch (cause) {
      notice?.(providerError(cause, lang));
    }
  };
  close.onclick = () => { if (!saving) dialog.close(); };
  dialog.oncancel = event => { if (saving) event.preventDefault(); };
  dialog.onclose = () => dialog.remove();
  sync();
  dialog.showModal();
  input.focus();
}
