import {vacancyContext} from "./vacancy-navigation.mjs";
import {bindProvider, createProviderFields, providerError} from "./ai-draft.mjs";
import {readingButton} from "./document-reading.mjs";

function el(tag, text, cls) {
  const node = document.createElement(tag);
  if (text != null) node.textContent = text;
  if (cls) node.className = cls;
  return node;
}
function button(text, handler, cls) {
  const node = el("button", text, cls);
  node.type = "button";
  node.onclick = handler;
  return node;
}

export async function renderChat({id, openVacancy, openCompany, library, lang, content, toolbar, invoke, isCurrent, back, backLabel, aiPreferences, onReply}) {
  const tr = (ru, en) => lang === "en" ? en : ru;
  const job = library.vacancies.find(row => row.id === id) ?? await invoke("vacancy_job", {id});
  if (!job || !isCurrent()) return;
  const heading = tr("Чат по вакансии", "Vacancy chat");
  const header = el("div");
  header.append(el("h1", heading), vacancyContext({...job, id}, {openVacancy, openCompany}));
  toolbar.replaceChildren(button(backLabel ?? tr("К вакансиям", "Back to vacancies"), back, "section-back"), header);
  const provider = createProviderFields(lang);
  const history = el("section", null, "vacancy-chat-history");
  history.setAttribute("aria-label", tr("История чата", "Chat history"));
  const context = el("aside", null, "card workspace-form vacancy-chat-context");
  context.append(el("h2", tr("Подключение к ИИ", "AI connection")), ...provider.fields);
  const tags = el("div", null, "tags");
  for (const skill of job.skills) tags.append(el("span", skill, "tag"));
  const sourcePreview = el("details");
  sourcePreview.hidden = true;
  sourcePreview.append(el("summary", tr("Описание вакансии для модели", "Vacancy description shared with the model")));
  const description = el("p");
  description.style.whiteSpace = "pre-wrap";
  sourcePreview.append(readingButton(() => description.textContent, {
    lang, kind: "vacancy", title: tr("Описание вакансии для модели", "Vacancy description shared with the model"),
  }), description);
  const info = el("div", null, "vacancy-chat-context-info");
  info.append(tags, sourcePreview);
  const form = el("div", null, "workspace-form vacancy-chat-composer");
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
  context.append(info, privacy);
  provider.request.className = "primary";
  const actions = el("div", null, "actions");
  actions.append(provider.request, clear);
  form.append(label, actions, provider.status, confirm);
  const thread = el("div", null, "card vacancy-chat-thread");
  thread.append(history, form);
  content.className = "vacancy-chat-layout";
  const panels = el("div", null, "vacancy-chat-panels");
  panels.append(thread, context);
  content.replaceChildren(panels);

  function showHistory(rows) {
    history.replaceChildren();
    if (!rows.length) {
      const empty = el("div", null, "vacancy-chat-welcome");
      empty.append(el("h2", tr("Начните разговор", "Start a conversation")), el("p", tr(
        "Например, спросите, как подготовиться к собеседованию по требованиям этой вакансии.",
        "For example, ask how to prepare for an interview based on the requirements for this vacancy."
      )));
      history.append(empty);
    }
    for (const row of rows) {
      const article = el("article", null, row.role === "user" ? "vacancy-chat-message from-user" : "vacancy-chat-message");
      const who = row.role === "user" ? tr("Вы", "You") : tr("Помощник", "Assistant");
      const text = el("p", row.content);
      text.style.whiteSpace = "pre-wrap";
      const author = el("strong", who);
      if (row.content.length > 600 || row.content.split("\n").length > 8) {
        const actions = el("div", null, "actions");
        actions.append(author, readingButton(() => row.content, {lang, kind: "text", title: `${who} · ${job.title}`}));
        article.append(actions);
      } else article.append(author);
      article.append(text);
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
    const vacancy = {id, title: job.title, company: job.company};
    let rows;
    try {
      rows = await invoke("chat_send", {question:{...options, id, language:lang, text}});
    } catch (cause) {
      const error = providerError(cause, lang);
      if (isCurrent()) provider.status.textContent = error;
      onReply?.({...vacancy, failed: true, error});
      return;
    } finally { busy(false); }
    onReply?.({...vacancy, failed: false});
    if (!isCurrent()) return;
    showHistory(rows);
    if (message.value === text) message.value = "";
    provider.status.textContent = tr("Ответ получен.", "Reply received.");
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
