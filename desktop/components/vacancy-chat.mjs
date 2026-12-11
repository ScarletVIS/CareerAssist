import {bindProvider, createProviderFields, providerError} from "./ai-draft.mjs";

function el(tag, text, cls) {
  const node = document.createElement(tag);
  if (text != null) node.textContent = text;
  if (cls) node.className = cls;
  return node;
}
function button(text, handler) {
  const node = el("button", text);
  node.type = "button";
  node.onclick = handler;
  return node;
}

export async function renderChat({id, library, lang, content, toolbar, invoke, isCurrent, back, backLabel, aiPreferences}) {
  const tr = (ru, en) => lang === "en" ? en : ru;
  const job = library.vacancies.find(row => row.id === id);
  if (!job || !isCurrent()) return;
  const heading = tr("Чат по вакансии", "Vacancy chat");
  toolbar.replaceChildren(el("h1", heading), button(backLabel ?? tr("К вакансиям", "Back to vacancies"), back));
  const provider = createProviderFields(lang);
  const history = el("section");
  history.setAttribute("aria-label", tr("История чата", "Chat history"));
  const context = el("section", null, "card");
  context.append(el("h2", job.title));
  if (job.company) context.append(el("p", job.company, "company"));
  const tags = el("div", null, "tags");
  for (const skill of job.skills) tags.append(el("span", skill, "tag"));
  const sourcePreview = el("details");
  sourcePreview.hidden = true;
  sourcePreview.append(el("summary", tr("Описание вакансии для модели", "Vacancy description shared with the model")));
  const description = el("p");
  description.style.whiteSpace = "pre-wrap";
  sourcePreview.append(description);
  context.append(tags, sourcePreview);
  const form = el("div", null, "workspace-form");
  const label = el("label", tr("Сообщение", "Message"));
  const message = el("textarea");
  message.rows = 3;
  label.append(message);
  const privacy = el("p", tr(
    "При отправке модель получит название вакансии, компанию, навыки, сохранённое описание (до 12 000 символов), ваше сообщение и недавнюю переписку (до 32 сообщений, до 48 000 символов истории).",
    "Sending shares the vacancy title, company, skills, the saved description (up to 12,000 characters), your message and recent chat history (up to 32 messages and 48,000 history characters) with the selected model."
  ));
  const clear = button(tr("Очистить историю", "Clear history"), showConfirmation);
  const confirm = el("div", null, "actions");
  const cancel = button(tr("Отмена", "Cancel"), () => { confirm.hidden = true; clear.hidden = false; clear.focus(); });
  const remove = button(tr("Удалить историю", "Delete history"), deleteHistory);
  confirm.append(el("p", tr("Удалить всю историю этого чата на устройстве?", "Delete this vacancy’s entire chat history from this device?")), cancel, remove);
  confirm.hidden = clear.hidden = true;
  const settings = bindProvider(provider, {lang, invoke, isCurrent, aiPreferences}, () => { provider.status.textContent = ""; });
  form.append(...provider.fields, label, privacy, provider.request, provider.status, clear, confirm);
  content.replaceChildren(context, history, form);

  function showHistory(rows) {
    history.replaceChildren();
    for (const row of rows) {
      const article = el("article", null, "card");
      const who = row.role === "user" ? tr("Вы", "You") : tr("Помощник", "Assistant");
      const text = el("p", row.content);
      text.style.whiteSpace = "pre-wrap";
      article.append(el("strong", who), text);
      history.append(article);
    }
    confirm.hidden = true;
    clear.hidden = rows.length === 0;
  }

  function busy(value) {
    settings.setBusy(value);
    clear.disabled = remove.disabled = cancel.disabled = value;
  }
  function showConfirmation() {
    if (provider.request.disabled) return;
    confirm.hidden = false;
    clear.hidden = true;
    cancel.focus();
  }
  async function deleteHistory() {
    if (provider.request.disabled || confirm.hidden || !isCurrent()) return;
    busy(true);
    try {
      await invoke("chat_clear", {id});
      if (!isCurrent()) return;
      showHistory([]);
      provider.status.textContent = tr("История удалена.", "History deleted.");
    } catch (cause) {
      if (isCurrent()) provider.status.textContent = providerError(cause, lang);
    } finally { busy(false); }
  }
  provider.request.onclick = async () => {
    if (provider.request.disabled || !isCurrent()) return;
    const text = message.value;
    if (!text.trim() || [...text].length > 8000) {
      provider.status.textContent = tr("Введите сообщение до 8 000 символов.", "Enter a message of up to 8,000 characters.");
      message.focus();
      return;
    }
    const options = settings.options();
    if (!options) return;
    busy(true);
    provider.status.textContent = tr("Ожидаем ответ модели…", "Waiting for the model…");
    try {
      const rows = await invoke("chat_send", {question:{...options, id, language:lang, text}});
      if (!isCurrent()) return;
      showHistory(rows);
      if (message.value === text) message.value = "";
      provider.status.textContent = tr("Ответ получен.", "Reply received.");
    } catch (cause) {
      if (isCurrent()) provider.status.textContent = providerError(cause, lang);
    } finally { busy(false); }
  };

  async function loadHistory() {
    busy(true);
    try {
      const [rows, sources] = await Promise.all([invoke("chat_history", {id}), invoke("vacancy_sources", {id})]);
      if (!isCurrent()) return;
      const source = sources.find(entry => entry.description?.trim());
      description.textContent = source ? [...source.description].slice(0, 12_000).join("") : "";
      sourcePreview.hidden = !description.textContent;
      showHistory(rows);
      provider.status.textContent = "";
      busy(false);
    } catch (cause) {
      if (!isCurrent()) return;
      provider.status.textContent = providerError(cause, lang);
      history.replaceChildren(button(tr("Загрузить историю снова", "Reload history"), loadHistory));
    }
  }
  await loadHistory();
}
