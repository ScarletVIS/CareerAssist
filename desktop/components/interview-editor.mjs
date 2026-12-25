import {button, element} from "./application-fields.mjs";
import {clock} from "./rehearsal-voice.mjs";

// View changes never replace the textarea, its selection, or the question's draft.
export function createEditorView({page, workspace, questions, tr, lang, dictation}) {
  const plural = new Intl.PluralRules(lang);
  const words = {one: tr("слово", "word"), few: "слова", many: "слов", other: tr("слов", "words")};
  const stats = element("small", null, "interview-stats");
  stats.title = tr("Оценка при темпе 125 слов в минуту", "Estimated at 125 words per minute");
  const tools = element("div", null, "interview-input-tools");
  tools.append(stats, dictation.root);

  let focus = false, reviewing = false, panel, input, select;
  const expand = button("", () => {
    focus = reviewing || !focus;
    if (focus) reviewing = false;
    layout();
    expand.scrollIntoView({block: "nearest"});
  });
  const toggle = button(tr("Показать разбор", "Show review"), () => {
    reviewing = true;
    layout();
    reveal();
  });
  toggle.setAttribute("aria-controls", "interview-side-review");
  const side = element("aside", null, "interview-side-review");
  side.id = "interview-side-review";
  side.setAttribute("aria-labelledby", "interview-review-heading");
  const close = button(tr("Скрыть разбор", "Hide review"), () => {
    reviewing = false;
    layout();
    toggle.focus();
  });
  close.className = "interview-close-review";
  side.hidden = true;
  workspace.append(side);

  const picker = element("dialog", null, "interview-picker");
  const name = tr("Все вопросы", "All questions");
  picker.setAttribute("aria-label", name);
  const choose = button(name, () => {
    const list = element("ol", null, "interview-questions");
    const rows = Array.from(questions.children);
    rows.forEach((row, at) => {
      const item = element("li");
      const choice = button("", () => {
        picker.close();
        select(at);
      });
      choice.append(element("span", row.children[0].title));
      choice.setAttribute("aria-current", row.children[0].getAttribute("aria-current"));
      item.append(choice);
      list.append(item);
    });
    picker.replaceChildren(button(tr("Закрыть", "Close"), () => picker.close()), list);
    picker.showModal();
  });
  choose.setAttribute("aria-haspopup", "dialog");
  picker.onclose = () => picker.replaceChildren();
  page.append(picker);

  function layout() {
    const available = Boolean(panel && !panel.result.hidden);
    reviewing = available && reviewing;
    const mode = reviewing ? "review" : focus ? "focus" : "list";
    page.setAttribute("data-editor", mode);
    questions.hidden = reviewing || focus;
    choose.hidden = !questions.hidden;
    side.hidden = !reviewing;
    toggle.hidden = !available || reviewing;
    toggle.setAttribute("aria-expanded", String(reviewing));
    expand.textContent = mode === "focus" ? tr("Выйти из фокуса", "Exit focus") : tr("Режим фокуса", "Focus mode");
    expand.setAttribute("aria-pressed", String(mode === "focus"));
  }

  function reveal() {
    side.scrollTop = 0;
    panel.heading.focus({preventScroll: true});
    panel.heading.scrollIntoView({block: "nearest"});
  }

  function bind({steps, field, review, pick, showReview}) {
    select = pick;
    panel = review;
    input = field.input;
    dictation.reset();
    field.label.className = "interview-answer";
    steps.append(choose, toggle, expand);
    side.replaceChildren(close, panel.result);
    reviewing = Boolean(showReview);
    layout();
    return tools;
  }

  function sync(disabled) {
    if (!input) return;
    const count = input.value.match(/\S+/gu)?.length ?? 0;
    const duration = clock(Math.round(count * 60 / 125));
    stats.textContent = count + " " + words[plural.select(count)] + " · ≈ " + duration + tr(" вслух", " aloud");
    dictation.sync(disabled || input.readOnly);
    if (input.readOnly) dictation.root.hidden = true;
    layout();
  }

  function reset() {
    focus = reviewing = false;
    layout();
  }

  page.onkeydown = event => {
    if (event.key !== "Escape" || event.defaultPrevented || picker.open) return;
    if (reviewing) close.onclick();
    else if (focus) expand.onclick();
    else return;
    event.preventDefault();
  };
  return {bind, sync, reset, reveal, isReviewing: () => reviewing};
}
