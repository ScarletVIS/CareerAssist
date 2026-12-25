import {button, element} from "./application-fields.mjs";
import {providerError} from "./ai-draft.mjs";

function messageEditor(item, tr, onChange) {
  const field = element("div", null, "apply-message-editor");
  const header = element("div");
  const label = element("label", tr("Сообщение", "Message"));
  const undo = button(tr("Отменить правки", "Undo edits"), () => {
    input.value = saved;
    input.oninput();
    input.focus();
  });
  undo.className = "application-summary-link";
  const input = element("textarea");
  input.id = label.htmlFor = "apply-review-message";
  input.value = item.message;
  // Textareas normalize CRLF. Opening an existing message must not count as an edit.
  let saved = input.value;
  input.rows = 6;
  const count = element("small");
  const feedback = element("small", null, "workspace-error");
  count.id = input.id + "-count";
  feedback.id = input.id + "-error";
  feedback.setAttribute("role", "status");
  input.setAttribute("aria-describedby", count.id + " " + feedback.id);
  header.append(label, undo, count);
  field.append(header, input, feedback);

  function validate() {
    const {minLength, maxLength} = item;
    undo.hidden = input.value === saved;
    const length = undo.hidden ? item.message.length : input.value.length;
    count.textContent = length + " / " + maxLength;
    feedback.textContent = !input.value.trim() || input.value.includes("\0")
      ? tr("Введите текст отклика.", "Enter an application message.")
      : length < minLength || length > maxLength
      ? tr(`Допустимая длина от ${minLength} до ${maxLength} символов.`, `Enter ${minLength} to ${maxLength} characters.`)
      : "";
    input.setAttribute("aria-invalid", String(Boolean(feedback.textContent)));
    return !feedback.textContent;
  }
  input.oninput = () => onChange(validate());
  return {
    field, input, validate,
    get dirty() { return input.value !== saved; },
    markSaved() { saved = input.value; },
    lock(value) { input.readOnly = undo.disabled = value; },
  };
}

// Persist edits before deciding. Only the saved preview ID authorizes a delivery.
export function createApplyReviews({tr, invoke, lang, isCurrent, afterSent}, refresh) {
  const section = element("section", null, "card application-summary-card apply-reviews");
  const heading = element("h2", tr("Ждут подтверждения", "Awaiting approval"));
  const list = element("ul", null, "application-summary-list");
  const status = element("p", null, "auto-apply-notice");
  status.setAttribute("role", "status");
  const warning = element("p", null, "workspace-error");
  warning.setAttribute("role", "alert");
  section.append(heading, list, status, warning);
  section.hidden = true;

  const dialog = element("dialog", null, "import-review-dialog apply-review-dialog");
  const title = element("h2", tr("Проверка отклика", "Review application"));
  title.id = "apply-review-heading";
  dialog.setAttribute("aria-labelledby", title.id);
  const body = element("div", null, "import-dialog-content");
  const error = element("p", null, "workspace-error");
  error.setAttribute("role", "alert");
  const footer = element("footer", null, "actions");
  const close = button(null, () => decide("close"));
  const skip = button(tr("Пропустить", "Skip"), () => decide("skip"));
  const send = button(tr("Отправить", "Send"), () => decide("send"));
  send.className = "primary";
  footer.append(close, skip, send);
  dialog.append(title, body, error, footer);
  dialog.oncancel = event => {
    event.preventDefault();
    return decide("close");
  };

  const entries = new Map();
  let current, editor, busy = false;
  function update(channel, items = []) {
    // A scheduler refresh may see the reservation before delivery has finished.
    // Wait for the decision response and refresh again so its outcome stays visible.
    if (busy && current.channel === channel) return;
    const previous = entries.get(channel) ?? [];
    if (items.length === previous.length && items.every((item, i) => item.id === previous[i].id)) return;
    if (dialog.open && channel === current.channel) {
      if (!items.some(item => item.id === current.item.id)) {
        dialog.close();
        warning.textContent = error.textContent || tr("Отклик больше не ждёт подтверждения.", "This application is no longer awaiting approval.");
      } else {
        // Keep the editor and list on the same object when another preview arrives.
        items = items.map(item => item.id === current.item.id ? current.item : item);
      }
    }
    entries.set(channel, items);
    const rows = [];
    for (const [key, reviews] of entries) {
      for (const review of reviews) {
        const row = element("li");
        const check = button(tr("Проверить", "Review"), () => open(key, review));
        check.setAttribute("aria-label", check.textContent + " · " + review.title);
        const channelName = key === "unified" ? review.recipient : key === "telegram" ? "Telegram" : "hh.ru";
        row.append(element("strong", review.title), element("small", channelName), check);
        rows.push(row);
      }
    }
    list.replaceChildren(...rows);
    section.hidden = !rows.length && !warning.textContent && !status.textContent;
    heading.hidden = !rows.length;
  }

  function open(channel, item) {
    if (busy || !isCurrent() || dialog.open) return;
    current = {channel, item};
    error.textContent = status.textContent = warning.textContent = "";
    const telegram = channel === "telegram";
    const original = button(tr("Открыть вакансию", "Open job posting"), async () => {
      try {
        if (telegram) await invoke("telegram_apply_open_post", {url: item.url});
        else if (channel === "unified") await invoke("unified_apply_open", {url: item.url});
        else await invoke("external_apply_open_hh", {vacancyId: item.url.split("/").at(-1), response: false});
      } catch (cause) {
        if (current.item.id === item.id) error.textContent = providerError(cause, lang);
      }
    });
    original.className = "application-summary-link";
    body.replaceChildren(element("h3", item.title), original);
    const meta = element("dl");
    meta.append(element("dt", tr("Кому", "To")), element("dd", item.recipient),
      element("dt", telegram ? tr("Аккаунт", "Account") : tr("Контакты", "Contact details")), element("dd", item.contacts));
    body.append(meta);
    editor = item.maxLength > 0 ? messageEditor(item, tr, valid => {
      error.textContent = "";
      setControls(valid);
    }) : null;
    if (editor) body.append(editor.field);
    else body.append(element("p", tr("В форме нет поля для письма. Уйдут только резюме и контакты.",
      "There is no cover letter field. Only the résumé and contact details will be sent.")));
    setControls();
    for (const [label, text] of [[tr("Резюме", "Résumé"), item.resume], [tr("Описание вакансии", "Job description"), item.description]]) {
      if (!text) continue;
      const details = element("details");
      details.append(element("summary", label), element("p", text));
      body.append(details);
    }
    dialog.showModal();
    body.scrollTop = 0;
    close.focus();
  }

  function setControls(valid = !editor || editor.validate()) {
    close.textContent = editor?.dirty ? tr("Сохранить и закрыть", "Save and close") : tr("Закрыть", "Close");
    editor?.lock(busy);
    close.disabled = busy || (!valid && editor.dirty);
    send.disabled = busy || !valid;
    skip.disabled = busy;
  }

  async function decide(action) {
    if (busy || !isCurrent() || !dialog.open) return;
    if (action === "close" && !editor?.dirty) {
      dialog.close();
      return;
    }
    if (action !== "skip" && editor && !editor.validate()) {
      editor.input.focus();
      return;
    }
    const {channel, item} = current;
    busy = true;
    setControls();
    error.textContent = "";
    try {
      if (action !== "skip" && editor?.dirty) {
        const message = editor.input.value;
        const args = {telegram: channel === "telegram", id: item.id, message};
        if (channel === "unified") args.unified = true;
        const id = await invoke("apply_review_edit", args);
        if (!isCurrent()) return;
        // The server retired the old ID. A retry must refer to the edited version.
        Object.assign(item, {id, message});
        editor.markSaved();
      }
      if (action === "close") {
        dialog.close();
        status.textContent = tr("Правки сохранены", "Edits saved");
        return;
      }
      const approve = action === "send";
      const sent = await invoke(channel + "_apply_decide", {id: item.id, approve});
      if (!isCurrent()) return;
      dialog.close();
      status.textContent = !approve ? tr("Отклик пропущен", "Application skipped")
        : sent ? tr("Отклик отправлен", "Application sent")
        : tr("Отправка не подтверждена. Проверьте журнал.", "Delivery not confirmed. Check the activity log.");
      busy = false;
      update(channel, entries.get(channel).filter(row => row.id !== item.id));
      if (sent) afterSent?.();
    } catch (cause) {
      if (isCurrent()) error.textContent = providerError(cause, lang);
    } finally {
      busy = false;
      setControls();
      if (isCurrent()) {
        try { await refresh(channel); }
        catch (cause) { warning.textContent = providerError(cause, lang); }
      }
    }
  }
  return {section, dialog, update};
}
