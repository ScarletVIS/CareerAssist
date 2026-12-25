import {button, element} from "./application-fields.mjs";

const turnLimit = 32;

// A turn points to an earlier turn in the same question. The root has no index.
export function createDiscussion({tr, item, index, active, drafts, open}) {
  const turns = item.turns ?? [];
  const prompt = active.get(index);
  const parent = prompt?.parent;
  const turnIndex = prompt ? turns.findIndex(t => t.parent === parent && t.question === prompt.question) : null;
  const turn = turns[turnIndex];
  const draftKey = (parent, question) => JSON.stringify([index, parent, question]);
  const key = prompt && draftKey(parent, prompt.question);

  const path = [];
  for (let at = parent; at != null; at = turns[at].parent) path.unshift(turns[at]);
  const recordingPath = prompt ? [...path.map(turn => turn.question), prompt.question] : [];
  path.unshift(item);

  function navigation() {
    const header = element("div", null, "interview-steps");
    header.append(element("span", tr(`Уточнение ${path.length}`, `Follow-up ${path.length}`)),
      button(tr("К основному вопросу", "Main question"), () => open(null)));
    if (parent != null) header.append(button(tr("На шаг назад", "Back one step"), () => open(turns[parent])));

    const history = element("dl", null, "interview-clarifications");
    history.id = "interview-thread";
    history.hidden = true;
    for (const entry of path) history.append(element("dt", entry.question), element("dd", entry.answer));
    const toggle = button(tr("Предыдущие вопросы и ответы", "Previous questions and answers"), () => {
      history.hidden = !history.hidden;
      toggle.setAttribute("aria-expanded", String(!history.hidden));
    });
    toggle.className = "interview-reveal";
    toggle.setAttribute("aria-controls", history.id);
    toggle.setAttribute("aria-expanded", "false");
    return [header, toggle, history];
  }

  function choices(questions) {
    const group = element("div", null, "interview-next");
    group.append(element("h5", tr("Что могут спросить дальше", "Likely follow-up questions")));
    const reserved = [...drafts.values()].filter(entry => entry.index === index).length;
    const full = turns.length + reserved >= turnLimit;
    for (const question of questions) {
      const answered = turns.some(t => t.parent === turnIndex && t.question === question);
      const pending = drafts.has(draftKey(turnIndex, question));
      const choice = button("", () => open({parent: turnIndex, question}));
      choice.disabled = full && !answered && !pending;
      const label = answered ? tr("Разбор", "Review") : pending ? tr("Черновик", "Draft") : tr("Ответить", "Answer");
      choice.append(element("span", question), element("small", label));
      group.append(choice);
    }
    if (full) group.append(element("small", tr("Лимит — 32 уточнения на вопрос, включая черновики.",
      "Limit of 32 follow-ups per question, including drafts.")));
    return group;
  }

  function submission(answer) {
    const source = parent == null ? item : turns[parent];
    return {parent, followUpIndex: source.review.followUps.indexOf(prompt.question), answer};
  }

  function updateDraft(answer) {
    if (answer.trim()) drafts.set(key, {index, prompt, answer});
    else drafts.delete(key);
  }

  return {prompt, turn, key, recordingPath, navigation, choices, submission, updateDraft, draft: drafts.get(key)?.answer ?? ""};
}

export function createAnswerReview({tr, input, submit, discussion, limit}) {
  const section = element("div", null, "interview-review");
  const check = button("", submit);
  const disclosure = element("small");
  disclosure.id = "interview-review-disclosure";
  check.setAttribute("aria-describedby", disclosure.id);
  const controls = element("div", null, "interview-review-actions");
  controls.append(check, disclosure);
  controls.hidden = Boolean(discussion.turn);
  const progress = element("p", null, "interview-status");
  progress.id = "interview-review-status";
  progress.setAttribute("role", "status");
  const error = element("p", null, "workspace-error");
  error.id = "interview-review-error";
  error.tabIndex = -1;
  error.setAttribute("role", "alert");
  const result = element("section", null, "interview-feedback");
  const heading = element("h4", tr("Разбор ответа", "Answer review"));
  heading.id = "interview-review-heading";
  heading.tabIndex = -1;
  result.setAttribute("aria-labelledby", heading.id);
  section.append(controls, progress, error);

  function render(review, stale = false) {
    result.hidden = !review;
    result.replaceChildren();
    if (!review) return;
    result.append(heading);
    if (stale) result.append(element("small", tr("Разбор предыдущей версии. После правок проверьте ответ ещё раз.",
      "This review covers the previous version. Review your edited answer again."), "interview-stale"));
    const mistakes = element("div", null, "interview-mistakes");
    mistakes.append(element("h5", tr("Ошибки", "Mistakes")));
    if (!review.mistakes.length) {
      mistakes.append(element("p", tr("ИИ не нашёл явных ошибок.", "AI found no clear mistakes.")));
    }
    for (const {quote, explanation} of review.mistakes) {
      if (stale) {
        mistakes.append(element("q", quote), element("p", explanation));
        continue;
      }
      const excerpt = button(quote, () => {
        const text = quote.replace(/\r\n?/g, "\n");
        const start = input.value.indexOf(text);
        if (start < 0) return;
        input.focus();
        input.setSelectionRange(start, start + text.length);
      });
      excerpt.className = "interview-quote";
      excerpt.title = tr("Выделить в ответе", "Select in answer");
      excerpt.setAttribute("aria-label", tr(`Выделить в ответе «${quote}»`, `Select “${quote}” in answer`));
      mistakes.append(excerpt, element("p", explanation));
    }
    result.append(mistakes);
    const gaps = element("div");
    gaps.append(element("h5", tr("Что упущено", "What you missed")));
    if (review.omissions.length) {
      const list = element("ul");
      for (const entry of review.omissions) list.append(element("li", entry));
      gaps.append(list);
    } else gaps.append(element("p", tr("Существенных пробелов не найдено.", "No major gaps found.")));
    result.append(gaps);
    if (!stale) result.append(discussion.choices(review.followUps));
    result.append(element("small", tr("ИИ может ошибаться. Проверьте спорные замечания.",
      "AI can make mistakes. Verify any questionable feedback.")));
  }

  function sync(item, provider, disabled) {
    result.inert = disabled;
    const tooLong = [...input.value].length > limit;
    check.disabled = disabled || !provider || tooLong || !input.value.trim() || controls.hidden;
    if (discussion.prompt) {
      check.textContent = tr("Проверить ответ с ИИ", "Review answer with AI");
      disclosure.textContent = tooLong
        ? tr("Сократите ответ до 2 000 символов.", "Keep the follow-up answer under 2,000 characters.")
        : !provider ? tr("Для проверки подключите ИИ.", "Set up AI to review answers.")
        : item.kind === "technical"
          ? tr(`${provider} получит вакансию и переписку по этой теме. Ответ и разбор сохранятся.`,
            `${provider} receives the vacancy and this thread. The answer and review will be saved.`)
          : tr(`${provider} получит вакансию, эту переписку, связанные кейсы и учтённые уточнения. Ответ и разбор сохранятся.`,
            `${provider} receives the vacancy, this thread, linked cases and applied clarifications. The answer and review will be saved.`);
      return;
    }
    check.textContent = item.review ? tr("Проверить ещё раз", "Review again")
      : tr("Проверить ответ с ИИ", "Review answer with AI");
    disclosure.textContent = tooLong
      ? tr("Сократите ответ до 6 000 символов.", "Keep the interview answer under 6,000 characters.")
      : !provider ? tr("Подключите ИИ для проверки.", "Set up AI to review answers.")
      : item.kind === "technical"
        ? tr(`${provider} получит вакансию, вопрос и ответ. Ответ и разбор сохранятся.`,
          `${provider} receives the vacancy, question and answer. The answer and review will be saved.`)
        : tr(`${provider} получит вакансию, вопрос, ответ, связанные кейсы и учтённые уточнения. Ответ и разбор сохранятся.`,
          `${provider} receives the vacancy, question, answer, linked cases and applied clarifications. The answer and review will be saved.`);
  }

  return {section, result, check, progress, error, heading, sync, render};
}
