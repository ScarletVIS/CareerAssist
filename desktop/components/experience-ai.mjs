import {providerError, providerNames} from "./ai-draft.mjs";
import {setSelectOptions, setSelectValue, setSelectDisabled, focusSelect} from "./paged-select.mjs";
import {buildImportReview} from "./cv-import.mjs";
import {createChatModel} from "./chat-model.mjs";
import {text as uiText} from "../i18n.mjs";

const maxRequestChars = 32_000;
const maxAnswerChars = 2_000;
const recordTypes = ["cases", "workplaces", "projects", "achievements"];
const length = value => Array.from(value).length;

function node(tag, text, className) {
  const element = document.createElement(tag);
  if (text != null) element.textContent = text;
  if (className) element.className = className;
  return element;
}

function button(text, action, className) {
  const element = node("button", text, className);
  element.type = "button";
  element.onclick = action;
  return element;
}

export function createExperienceChat({invoke, getAiPreferences, afterSave, openExperience, openSettings, onReply}) {
  let lang = "ru";
  const tr = (ru, en) => lang === "en" ? en : ru;
  const element = node("section", null, "experience-chat");
  const heading = node("h1");
  let mode = "general";
  const restart = button(null, () => requestSwitch(null));
  const modeSelect = node("select");
  const model = createChatModel(invoke, getAiPreferences, sync);
  const includeProfile = node("input");
  includeProfile.type = "checkbox";
  includeProfile.checked = false;
  includeProfile.onchange = sync;
  const profileLabel = node("label", null, "experience-chat-profile");
  const profileText = node("span");
  profileLabel.append(includeProfile, profileText);
  const controls = node("div", null, "experience-chat-controls");
  controls.append(modeSelect, model.field, profileLabel);
  const historySelect = node("select");
  const headerActions = node("div", null, "experience-chat-header-actions");
  headerActions.append(historySelect, restart);
  const header = node("div", null, "experience-chat-header");
  header.append(heading, headerActions);

  const confirmReset = node("div", null, "experience-chat-reset actions");
  confirmReset.setAttribute("role", "group");
  const resetPrompt = node("p");
  resetPrompt.id = "experience-chat-reset-prompt";
  confirmReset.setAttribute("aria-labelledby", resetPrompt.id);
  const cancelReset = button(null, () => {
    confirmReset.hidden = true;
    if (switchToId == null) restart.focus(); else focusSelect(historySelect);
  });
  const confirm = button(null, () => openChat(switchToId, switchDraft, switchMode), "primary");
  confirmReset.append(resetPrompt, cancelReset, confirm);
  confirmReset.hidden = true;

  const scroller = node("div", null, "experience-chat-scroll");
  scroller.tabIndex = 0;
  scroller.setAttribute("role", "region");
  const thread = node("div", null, "experience-chat-thread");
  const empty = node("div", null, "experience-chat-empty");
  const emptyTitle = node("h2");
  const emptyHint = node("p");
  empty.append(emptyTitle, emptyHint);
  const history = node("div", null, "experience-chat-messages");
  history.setAttribute("role", "log");
  const review = node("section", null, "experience-chat-review cv-import-review workspace-form");
  review.tabIndex = -1;
  review.hidden = true;
  thread.append(empty, history, review);
  scroller.append(thread);

  const bottom = node("div", null, "experience-chat-bottom");
  const status = node("p", null, "experience-chat-status");
  status.setAttribute("role", "status");
  const error = node("p", null, "workspace-error");
  error.setAttribute("role", "alert");
  const actions = node("div", null, "actions experience-chat-actions");
  const showDraft = button(null, openReview);
  const skipQuestion = button(null, nextQuestion);
  const continueChat = button(null, () => {
    if (!continueChat.disabled && !continueChat.hidden) return requestReply();
  });
  const backToChat = button(null, () => {
    if (reviewEdited) review.hidden = true;
    else clearReview();
    error.textContent = "";
    sync();
    input.focus();
    scrollToLatest();
  });
  const save = button(null, saveDraft, "primary");
  const saved = button(null, () => openExperience(chat.saved.tab));
  actions.append(showDraft, skipQuestion, continueChat, backToChat, save, saved);
  const form = node("form", null, "experience-chat-composer");
  const input = node("textarea");
  input.rows = 2;
  const send = node("button", null, "primary");
  send.type = "submit";
  form.append(input, send);
  const providerBar = node("div", null, "experience-chat-provider");
  const privacy = node("small");
  privacy.id = "experience-chat-privacy";
  const shortcut = node("small", null, "experience-chat-shortcut");
  shortcut.id = "experience-chat-shortcut";
  input.setAttribute("aria-describedby", `${privacy.id} ${shortcut.id}`);
  const settings = button(null, openSettings);
  providerBar.append(privacy, settings, shortcut);
  bottom.append(actions, status, error, controls, model.status, form, providerBar);
  element.append(header, confirmReset, scroller, bottom);

  let id = null, revision, chat;
  let chats = [], listRequest = 0;
  let switchToId, switchDraft, switchMode, proposal, reviewMatches, reviewEdited = false, pendingReply;
  let operation = "", mayReload = false;
  function renderHistory() {
    const placeholder = chats.length ? tr("Выбрать чат", "Choose a chat") : tr("Сохранённых чатов пока нет", "No saved chats yet");
    setSelectOptions(historySelect, [["", placeholder, true], ...chats.map(({id, title}) => [id, title])],
      {lang, label:tr("История чатов", "Chat history"), value:mayReload ? "" : id ?? ""});
  }

  function syncHistorySelection() {
    setSelectValue(historySelect, !mayReload && chats.some(item => item.id === id) ? id : "");
  }

  function setChatList(list) {
    listRequest++;
    chats = list;
    renderHistory();
  }

  async function loadHistory() {
    const request = ++listRequest;
    try {
      const list = await invoke("experience_chat_list");
      if (request === listRequest) {
        setChatList(list);
        sync();
      }
    } catch (cause) {
      if (request === listRequest && !error.textContent && !operation) {
        error.textContent = providerError(cause, lang);
      }
    }
  }

  function sync() {
    const provider = model.options()?.provider;
    const general = mode === "general";
    const busy = Boolean(operation);
    const reviewing = !review.hidden;
    empty.hidden = Boolean(chat || operation === "reply" || operation === "write");
    restart.hidden = !chat && !input.value.trim() && operation !== "reply" && operation !== "write";
    restart.disabled = busy;
    setSelectDisabled(historySelect, busy || !chats.length);
    form.hidden = reviewing || Boolean(chat?.saved);
    providerBar.hidden = form.hidden;
    controls.hidden = model.status.hidden = form.hidden;
    modeSelect.value = mode;
    modeSelect.disabled = includeProfile.disabled = busy;
    model.setBusy(busy);
    profileLabel.hidden = !general;
    emptyTitle.textContent = general ? tr("Чем помочь?", "How can I help?")
      : tr("Расскажите о своём опыте", "Tell us about your experience");
    emptyHint.textContent = general
      ? tr("Подключите профиль и попросите написать пост для LinkedIn, подобрать примеры для интервью или подготовить письмо.",
        "Include your profile and ask for a LinkedIn post, interview examples or a cover letter.")
      : tr("Опишите задачу, свои действия и результат. ИИ уточнит детали и предложит карточки для раздела «Опыт».",
        "Describe the task, what you did and the outcome. AI will clarify details and suggest experience records.");
    input.readOnly = busy;
    input.placeholder = general ? tr("Напишите сообщение…", "Write a message…")
      : chat?.questions.length ? tr("Ответьте на вопрос…", "Reply to the question…")
      : chat ? tr("Добавьте детали или поправьте описание…", "Add details or correct the description…")
        : tr("Напишите о своём опыте…", "Write about your experience…");
    const answer = input.value.trim();
    send.disabled = busy || !answer || ((!provider || model.loading) && !hasPendingReply(answer));
    const name = providerNames[provider];
    const recipient = provider === "ollama" ? tr("Локальная модель Ollama", "Local Ollama") : name;
    if (!provider) {
      privacy.textContent = tr("Настройте подключение и укажите модель.", "Set up a connection and model.");
    } else if (general) {
      privacy.textContent = includeProfile.checked
        ? tr(`${recipient} получит переписку, полный профиль с контактами и зарплатой, весь опыт и кейсы.`,
          `${recipient} receives this conversation, your full profile including contacts and salary, all experience and cases.`)
        : tr(`${recipient} получит сообщение и недавнюю переписку. Профиль не прикреплён.`,
          `${recipient} receives your message and recent conversation. Profile not attached.`);
    } else {
      privacy.textContent = provider === "ollama" ? tr("Сообщения и совпадения из опыта обрабатывает локальная модель Ollama.", "Ollama processes messages and matching work history locally.")
        : tr(`${name} получит описание, ответы и найденные в опыте названия компании, проекта и роли.`, `${name} receives your description, replies, and matching company, project, and role names.`);
    }
    showDraft.hidden = !chat?.draft || reviewing || Boolean(chat.saved);
    skipQuestion.hidden = (chat?.questions.length ?? 0) < 2 || reviewing || Boolean(chat?.saved);
    continueChat.hidden = reviewing || Boolean(chat?.saved)
      || chat?.messages.at(-1)?.role !== "savedExperience" || Boolean(chat.questions.length);
    continueChat.disabled = busy || Boolean(answer) || ((!provider || model.loading) && !hasPendingReply());
    showDraft.disabled = skipQuestion.disabled = busy;
    backToChat.hidden = !reviewing;
    save.hidden = !reviewing || proposal.empty;
    save.disabled = busy || !proposal?.hasSelection();
    backToChat.disabled = review.inert = busy;
    saved.hidden = !chat?.saved;
    saved.disabled = busy;
    status.textContent = operation === "reply" ? tr("Ждём ответа ИИ…", "Waiting for the AI…")
      : operation === "save" ? tr("Сохраняем опыт…", "Saving experience…")
        : operation === "write" ? tr("Сохраняем переписку…", "Saving conversation…")
          : operation === "open" ? tr("Открываем чат…", "Opening chat…")
            : operation === "review" || operation === "resolve" ? tr("Сверяем с сохранённым опытом…", "Checking saved experience…") : "";
    input.style.height = "auto";
    if (!form.hidden && input.value) input.style.height = `${input.scrollHeight}px`;
  }

  function scrollToLatest() {
    scroller.scrollTop = scroller.scrollHeight;
  }

  function message({text, role}) {
    const user = role === "user";
    const turn = node("div", null, user ? "experience-chat-turn from-user" : "experience-chat-turn");
    const label = user ? tr("Вы", "You") : role === "savedExperience"
      ? tr("Из сохранённого опыта", "From saved experience") : tr("Помощник", "Assistant");
    turn.append(node("strong", label), node("p", text));
    history.append(turn);
    return turn;
  }

  function renderConversation() {
    history.replaceChildren();
    for (const entry of chat?.messages ?? []) message(entry);
    if (chat?.saved) {
      const {added, existing} = chat.saved;
      const count = tr(`Добавлено записей — ${added}.`, `Records added — ${added}.`);
      const duplicates = existing ? tr(` Уже есть — ${existing}.`, ` Already present — ${existing}.`) : "";
      message({role:"assistant", text:count + duplicates});
    }
  }

  function clearReview() {
    proposal = undefined;
    reviewMatches = undefined;
    reviewEdited = false;
    review.replaceChildren();
    review.hidden = true;
  }

  function setChat(nextId, nextChat, nextRevision) {
    id = nextId;
    revision = nextRevision;
    chat = nextChat;
    if (chat) mode = chat.mode ?? "experience";
    includeProfile.checked = false;
    mayReload = false;
    pendingReply = undefined;
    input.value = "";
    clearReview();
    renderConversation();
    syncHistorySelection();
  }

  function requestSwitch(nextId, draftText, nextMode = mode) {
    syncHistorySelection();
    const reload = nextId != null && id === nextId;
    if (operation || (reload && !mayReload)) return;
    if (!reviewEdited && (reload || (!input.value.trim() && !pendingReply))) return openChat(nextId, draftText, nextMode);
    switchToId = nextId;
    switchDraft = draftText;
    switchMode = nextMode;
    confirmReset.hidden = false;
    cancelReset.focus();
  }

  async function openChat(nextId, draftText = "", nextMode = mode) {
    if (operation) return;
    confirmReset.hidden = true;
    error.textContent = "";
    if (nextId == null) {
      mode = nextMode;
      setChat(null);
      input.value = draftText;
      sync();
      input.focus();
      return;
    }
    await run("open", async () => {
      const unsent = nextId === id ? input.value : "";
      const result = await invoke("experience_chat_get", {id:nextId});
      setChat(nextId, result.chat, result.revision);
      if (!chat.saved) input.value = unsent;
      operation = "resolve";
      sync();
      await resolveSavedQuestion();
      if (element.isConnected) scroller.focus({preventScroll:true});
    });
  }

  function canResolveSavedQuestion() {
    return id != null && Boolean(chat?.questions.length) && !chat.saved && !input.value.trim()
      && !pendingReply && !reviewEdited;
  }

  async function resolveSavedQuestion() {
    if (!canResolveSavedQuestion()) return;
    const result = await invoke("experience_chat_resolve_saved_question", {id, revision});
    if (!result) return;
    const newMessages = result.chat.messages.slice(chat.messages.length);
    chat = result.chat;
    revision = result.revision;
    setChatList(result.chats);
    for (const entry of newMessages) message(entry);
  }

  async function run(action, work) {
    error.textContent = "";
    confirmReset.hidden = true;
    operation = action;
    sync();
    try {
      await work();
    } catch (cause) {
      if (id != null && !chat.saved && (["write", "save", "review", "resolve"].includes(operation)
        || (mode === "general" && operation === "reply"))) {
        mayReload = true;
        syncHistorySelection();
      }
      error.textContent = providerError(cause, lang);
    } finally {
      operation = "";
      sync();
      if (action !== "resolve" || review.hidden) scrollToLatest();
    }
  }

  async function persist(nextChat) {
    const args = id == null ? {chat:nextChat} : {id, revision, chat:nextChat};
    const result = await invoke("experience_chat_save", args);
    id = result.id;
    revision = result.revision;
    chat = nextChat;
    mayReload = false;
    setChatList(result.chats);
  }

  async function nextQuestion() {
    if (skipQuestion.disabled || skipQuestion.hidden) return;
    const questions = chat.questions.slice(1);
    const nextMessage = {role:"assistant", text:questions[0]};
    await run("write", async () => {
      await persist({...chat, questions, messages:[...chat.messages, nextMessage]});
      pendingReply = undefined;
      message(nextMessage);
      await resolveSavedQuestion();
      input.focus({preventScroll:true});
    });
  }

  async function openReview() {
    if (!chat?.draft || operation || chat.saved) return;
    if (!proposal) {
      await run("review", async () => {
        reviewMatches = await invoke("experience_chat_matches", {id, revision});
        proposal = buildImportReview(review, chat.draft, tr, sync, true, reviewMatches);
        if (proposal.empty) review.append(node("p", tr(
          "Все предложенные записи уже есть в опыте. Вернитесь в чат и опишите, что вы сделали.",
          "All suggested records are already in your experience. Return to the chat and describe what you did.",
        )));
      });
      if (!proposal) return;
    }
    confirmReset.hidden = true;
    error.textContent = "";
    review.hidden = false;
    sync();
    review.focus({preventScroll:true});
    review.scrollIntoView?.({block:"start"});
  }

  function hasPendingReply(answer) {
    return Boolean(pendingReply && pendingReply.answer === answer);
  }

  function sendMessage(event) {
    event.preventDefault();
    if (send.disabled || form.hidden) return;
    return requestReply({role:"user", text:input.value.trim()});
  }

  function prepareExperienceReply(options, userMessage) {
    const answer = userMessage?.text;
    const source = chat?.source;
    const text = source || answer;
    const clarifications = [...(chat?.clarifications ?? [])];
    if (source && userMessage) {
      clarifications.push({
        question: chat.questions[0] || tr("Что добавить или исправить?", "What should be added or corrected?"), answer,
      });
    }
    const total = clarifications.reduce((n, entry) => n + length(entry.question) + length(entry.answer), length(text));
    if (source && userMessage && length(answer) > maxAnswerChars) {
      error.textContent = tr("Сократите ответ до 2 000 символов.", "Shorten the answer to 2,000 characters.");
      return;
    }
    if (total > maxRequestChars) {
      error.textContent = source ? tr("Достигнут лимит чата в 32 000 символов. Сократите ответ или начните новый чат с более коротким описанием.",
        "This chat has reached its 32,000-character limit. Shorten your reply or start a new chat with a shorter description.")
        : tr("Сократите описание до 32 000 символов.", "Shorten the description to 32,000 characters.");
      return;
    }
    return async () => {
      const {draft, questions} = await invoke("ai_draft_experience", {...options, text, language:lang, clarifications});
      const records = Object.fromEntries(recordTypes.map(key => [key, draft[key] ?? []]));
      const hasDraft = recordTypes.some(key => records[key].length);
      if (!hasDraft && !questions.length) {
        throw new Error(tr("Добавьте больше деталей о своём опыте.", "Add more detail about your experience."));
      }
      const reply = {
        role:"assistant",
        text:questions[0] || tr("Черновик готов. Проверьте карточки перед сохранением.", "The draft is ready. Review the records before saving."),
      };
      const messages = [...(chat?.messages ?? [])];
      if (userMessage) messages.push(userMessage);
      messages.push(reply);
      return {
        source:text, questions, clarifications, draft:hasDraft ? records : userMessage ? null : chat.draft,
        saved:null, messages,
      };
    };
  }

  async function requestReply(userMessage) {
    const options = model.options();
    const draftText = input.value;
    const answer = userMessage?.text;
    let prepare;
    if (mode === "general") {
      if (!answer || length(answer) > maxRequestChars) {
        error.textContent = tr("Введите сообщение до 32 000 символов.", "Enter a message of up to 32,000 characters.");
        return;
      }
      const question = {...options, id, revision, text:answer, language:lang, includeProfile:includeProfile.checked};
      prepare = async () => {
        const text = await invoke("ai_chat_reply", {question});
        return {
          mode:"general", source:chat?.source ?? answer, questions:[], clarifications:[], draft:null, saved:null,
          messages:[...(chat?.messages ?? []), userMessage, {role:"assistant", text}],
        };
      };
    } else {
      prepare = prepareExperienceReply(options, userMessage);
      if (!prepare) return;
    }
    const retry = hasPendingReply(answer);
    input.value = "";
    await run(retry ? "write" : "reply", async () => {
      const turn = userMessage && message(userMessage);
      if (turn) turn.className += " is-pending";
      empty.hidden = true;
      input.focus({preventScroll:true});
      scrollToLatest();
      try {
        if (!retry) {
          pendingReply = {answer, chat:await prepare()};
        }
        operation = "write";
        sync();
        await persist(pendingReply.chat);
      } catch (cause) {
        turn?.remove();
        input.value = draftText;
        onReply?.({id, failed: true, error: providerError(cause, lang)});
        throw cause;
      }
      clearReview();
      if (turn) turn.className = "experience-chat-turn from-user";
      message(chat.messages.at(-1));
      pendingReply = undefined;
      onReply?.({id, failed: false, hasDraft: Boolean(chat.draft)});
    });
    if (element.isConnected) input.focus({preventScroll:true});
  }

  async function saveDraft() {
    if (save.disabled || review.hidden) return;
    const selected = proposal.read();
    if (!selected) {
      error.textContent = tr("Заполните обязательные поля выбранных карточек.", "Fill in the required fields of the selected records.");
      return;
    }
    const tab = recordTypes.find(key => selected[key].length);
    const used = new Set([...selected.projects, ...selected.achievements, ...selected.cases]
      .flatMap(item => [item.workplaceKey, item.projectKey]));
    const {workplaces, projects, choices} = reviewMatches;
    const matches = {workplaces, projects, choices:choices.filter(item => used.has(item.key))};
    await run("save", async () => {
      const result = await invoke("experience_chat_apply", {id, revision, draft:selected, tab, matches});
      setChat(id, result.chat, result.revision);
      setChatList(result.chats);
      await afterSave?.();
    });
    if (chat.saved && element.isConnected) saved.focus();
  }

  modeSelect.onchange = () => {
    const next = modeSelect.value;
    modeSelect.value = mode;
    if (operation || mode === next) return;
    if (!chat && !pendingReply) return openChat(null, input.value, next);
    return requestSwitch(null, "", next);
  };
  historySelect.onchange = () => {
    if (historySelect.value) return requestSwitch(Number(historySelect.value));
  };
  review.oninput = review.onchange = () => { reviewEdited = true; };
  input.oninput = sync;
  input.onkeydown = event => {
    if (event.key === "Enter" && !event.shiftKey && !event.isComposing) sendMessage(event);
  };
  form.onsubmit = sendMessage;

  async function activate(language) {
    const languageChanged = lang !== language;
    lang = language;
    if (languageChanged && !operation) renderConversation();
    heading.textContent = uiText(lang, "experienceChat");
    restart.textContent = tr("Новый чат", "New chat");
    resetPrompt.textContent = tr("Несохранённые изменения будут потеряны. Продолжить?", "Unsaved changes will be lost. Continue?");
    cancelReset.textContent = tr("Отмена", "Cancel");
    confirm.textContent = tr("Продолжить", "Continue");
    historySelect.setAttribute("aria-label", tr("История чатов", "Chat history"));
    renderHistory();
    const modeLabel = tr("Режим чата", "Chat mode");
    modeSelect.setAttribute("aria-label", modeLabel);
    setSelectOptions(modeSelect, [["general", tr("Свободный чат", "General chat")],
      ["experience", tr("Добавить опыт", "Add experience")]], {lang, label:modeLabel, value:mode});
    profileText.textContent = tr("Профиль и опыт", "Profile and experience");
    includeProfile.setAttribute("aria-describedby", privacy.id);
    // The user may have switched accounts without changing the provider.
    includeProfile.checked = false;
    const modelsReady = model.activate(lang);
    scroller.setAttribute("aria-label", tr("Переписка и черновик", "Conversation and draft"));
    history.setAttribute("aria-label", tr("Переписка", "Conversation"));
    review.setAttribute("aria-label", tr("Карточки опыта", "Experience records"));
    input.setAttribute("aria-label", tr("Сообщение", "Message"));
    shortcut.textContent = tr("Shift+Enter — новая строка", "Shift+Enter for a new line");
    send.textContent = tr("Отправить", "Send");
    showDraft.textContent = tr("Посмотреть черновик", "Review draft");
    skipQuestion.textContent = tr("Следующий вопрос", "Next question");
    continueChat.textContent = tr("Продолжить с ИИ", "Continue with AI");
    backToChat.textContent = tr("Вернуться в чат", "Back to chat");
    save.textContent = tr("Сохранить выбранное", "Save selected");
    saved.textContent = tr("Открыть опыт", "Open experience");
    settings.textContent = tr("Открыть настройки", "Open settings");
    sync();
    if (review.hidden) scrollToLatest();
    const previous = proposal;
    const pending = [loadHistory(), modelsReady];
    if (!operation && !error.textContent && confirmReset.hidden && canResolveSavedQuestion()) {
      pending.push(run("resolve", resolveSavedQuestion));
    }
    await Promise.all(pending);
    // Experience may have changed on another screen. Let an immediate switch
    // to a new chat take precedence, and never replace user edits.
    if (previous && proposal === previous && !review.hidden && !reviewEdited
      && !operation && !error.textContent && confirmReset.hidden) {
      clearReview();
      await openReview();
    }
  }

  function startWith(draftText) {
    if (operation) return false;
    requestSwitch(null, draftText, "experience");
    return true;
  }

  function openConversation(nextId) {
    if (nextId === id) {
      scroller.focus({preventScroll:true});
      scrollToLatest();
      return true;
    }
    if (operation) return false;
    requestSwitch(nextId);
    return true;
  }

  return {element, activate, startWith, openChat: openConversation};
}
