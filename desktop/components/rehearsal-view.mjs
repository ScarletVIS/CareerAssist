import {clock} from "./rehearsal-voice.mjs";

const paths = {
  chat: "M5 4h14a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H9l-6 4V6a2 2 0 0 1 2-2Z M8 9h8 M8 13h5",
  map: "M9 3 3 6v15l6-3 6 3 6-3V3l-6 3-6-3ZM9 3v15 M15 6v15",
  history: "M3 4v6h6 M3 10a9 9 0 1 1 1 7 M12 7v6l4 2",
  ai: "M10 3C9 10 8 11 2 12c6 1 7 2 8 9 1-7 2-8 8-9-6-1-7-2-8-9ZM19 2v6M16 5h6",
  mark: "M6 3h12v18l-6-4-6 4Z",
  check: "M4 12l5 5L20 6",
  plus: "M12 5v14M5 12h14",
  delete: "M3 6h18M9 6V3h6v3M6 6l1 15h10l1-15M10 10v7M14 10v7",
};

function decorate(node, name) {
  if (!document.createElementNS) return;
  const ns = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(ns, "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("aria-hidden", "true");
  svg.setAttribute("class", "rehearsal-icon");
  const path = document.createElementNS(ns, "path");
  path.setAttribute("d", paths[name]);
  svg.append(path);
  node.append(svg);
}

export function createRehearsalView({element, action, tr, lang, onAction}) {
  const root = element("section", null, "rehearsal-view");
  root.setAttribute("aria-label", tr("Репетиция", "Rehearsal"));
  const history = element("aside", null, "rehearsal-history");
  const historyTitle = tr("История", "History");
  const historyHeader = element("div", null, "rehearsal-heading");
  const hideHistory = action(tr("К диалогу", "Back to chat"), () => toggleHistory(false), "rehearsal-compact");
  historyHeader.append(element("h2", historyTitle), hideHistory);
  const newTitle = tr("Новая репетиция", "New rehearsal");
  const start = action(newTitle, () => navigate("new"), "rehearsal-new");
  decorate(start, "plus");
  const list = element("div", null, "rehearsal-sessions");
  history.append(historyHeader, start, list);
  history.id = "rehearsal-history";

  const panel = element("div", null, "rehearsal-panel");
  const header = element("div", null, "rehearsal-header");
  const toggle = action(historyTitle, () => toggleHistory(true), "rehearsal-compact");
  decorate(toggle, "history");
  toggle.setAttribute("aria-controls", history.id);
  toggle.setAttribute("aria-expanded", "false");
  const title = element("h2");
  title.tabIndex = -1;
  const mapTitle = tr("Карта ответов", "Answer map");
  const openMap = action(mapTitle, () => showMap(), "rehearsal-map-button");
  decorate(openMap, "map");
  openMap.setAttribute("aria-haspopup", "dialog");
  const count = element("span");
  openMap.append(count);
  const remove = action("", () => onAction("delete"), "rehearsal-delete");
  remove.title = tr("Удалить репетицию", "Delete rehearsal");
  remove.setAttribute("aria-label", remove.title);
  decorate(remove, "delete");
  header.append(toggle, title, openMap, remove);

  const body = element("div", null, "rehearsal-body");
  body.tabIndex = 0;
  body.setAttribute("aria-label", tr("Переписка", "Messages"));
  const footer = element("div", null, "rehearsal-bottom");
  panel.append(header, body, footer);

  const dialog = element("dialog", null, "rehearsal-map");
  dialog.setAttribute("aria-label", mapTitle);
  const mapHeader = element("div", null, "rehearsal-heading");
  mapHeader.append(element("h2", mapTitle), action(tr("Закрыть", "Close"), close));
  const mapContent = element("div", null, "rehearsal-map-content");
  dialog.append(mapHeader, mapContent);
  dialog.onclose = () => {
    if (!dialog.open) mapContent.replaceChildren();
  };
  root.append(history, panel, dialog);

  let current = null;
  let cards = [];
  let controls = [];
  let busy = false;
  let historyOpen = false;
  let scrollToLatest = false;
  let canPractice = true, offline = false;
  const date = new Intl.DateTimeFormat(lang, {dateStyle: "medium"});
  const time = new Intl.DateTimeFormat(lang, {timeStyle: "short"});

  function toggleHistory(visible) {
    historyOpen = visible;
    root.setAttribute("data-history", String(visible));
    toggle.setAttribute("aria-expanded", String(visible));
    (visible ? hideHistory : toggle).focus();
  }

  function navigate(name, value) {
    if (busy) return;
    if (historyOpen) toggleHistory(false);
    return onAction(name, value);
  }

  function renderHistory(sessions) {
    const today = new Date();
    const yesterday = new Date();
    yesterday.setDate(today.getDate() - 1);
    let group;
    list.replaceChildren();
    for (const item of sessions) {
      const stamp = new Date(item.updatedAt * 1000);
      const day = stamp.toDateString();
      if (day !== group) {
        group = day;
        const label = day === today.toDateString() ? tr("Сегодня", "Today")
          : day === yesterday.toDateString() ? tr("Вчера", "Yesterday") : date.format(stamp);
        list.append(element("h3", label));
      }
      const button = action("", () => navigate("select", item.id));
      button.setAttribute("aria-current", String(item.id === current?.id));
      const text = element("span", item.title);
      const summary = [time.format(stamp), tr(`${item.count} сообщ.`, item.count === 1 ? "1 turn" : `${item.count} turns`)];
      if (item.draft) summary.push(tr("Черновик", "Draft"));
      text.append(element("small", summary.join(" · ")));
      button.append(text);
      decorate(button, "chat");
      controls.push({button});
      list.append(button);
    }
    if (!sessions.length) list.append(element("p", tr("Здесь появятся диалоги по этой вакансии.",
      "Your chats for this vacancy will appear here.")));
  }

  function userMessage(turn, index) {
    const message = element("div", null, "rehearsal-user");
    const heading = element("div", null, "rehearsal-voice");
    if (turn.audioSeconds) {
      const duration = clock(turn.audioSeconds);
      const button = action(tr("Слушать", "Play"), () => onAction("play", {index, button}));
      button.title = tr(`Голосовое сообщение, ${duration}`, `Voice message, ${duration}`);
      const wave = element("span", null, "rehearsal-wave");
      wave.setAttribute("aria-hidden", "true");
      heading.append(button, wave, element("span", duration));
      controls.push({button});
    }
    heading.append(element("strong", tr("Вы", "You")));
    message.append(heading, element("p", turn.text));
    return message;
  }

  function assistantMessage(label, text, className) {
    const message = element("div", null, "rehearsal-assistant");
    const avatar = element("span", null, "rehearsal-avatar");
    decorate(avatar, "ai");
    const content = element("div");
    content.append(element("strong", label), element("p", text, className));
    message.append(avatar, content);
    return {message, content};
  }

  function renderTurn(feed, turn, index) {
    const {text, reply, saved} = turn;
    if (text) feed.append(userMessage(turn, index));
    if (reply.feedback || reply.card) {
      const label = reply.card ? tr("Разбор", "Review") : tr("Тренер", "Coach");
      const {message, content} = assistantMessage(label, reply.feedback);
      if (reply.card) {
        if (reply.card.brief && !reply.feedback?.includes(reply.card.brief)) {
          content.append(element("p", reply.card.brief, "rehearsal-suggestion"));
        }
        const tools = element("div", null, "rehearsal-tools");
        const mark = action(saved ? tr("В карте", "In answer map") : tr("В карту ответов", "Save to map"),
          () => saved ? showMap(index) : onAction("bookmark", index));
        decorate(mark, saved ? "check" : "mark");
        const shorten = action(tr("Как сказать короче?", "Make it shorter"), () => onAction("short", index));
        decorate(shorten, "chat");
        controls.push({button: mark}, {button: shorten, practice: true});
        tools.append(mark, shorten);
        content.append(tools);
      }
      feed.append(message);
    }
    if (reply.question) feed.append(assistantMessage(tr("Интервьюер", "Interviewer"),
      reply.question, "rehearsal-question").message);
  }

  function sync(state) {
    busy = state.busy;
    canPractice = state.canPractice;
    offline = state.offline;
    for (const {button, practice} of controls) {
      const disabled = busy || Boolean(practice && !canPractice);
      if (button.disabled !== disabled) button.disabled = disabled;
    }
    // The quick replies return when the request finishes and reduce the space for the feed.
    if (scrollToLatest && !busy) {
      scrollToLatest = false;
      globalThis.requestAnimationFrame?.(() => { body.scrollTop = body.scrollHeight; });
    }
  }

  function render({sessions, session, busy, canPractice}) {
    const sameTurn = current && current.id === session?.id && current.turns.length === session.turns.length;
    const scroll = body.scrollTop;
    current = session;
    controls = [{button: toggle}, {button: start}, {button: remove}, {button: openMap}];
    renderHistory(sessions);
    title.textContent = session?.title || newTitle;
    title.title = title.textContent;
    remove.hidden = openMap.hidden = !session;
    scrollToLatest = Boolean(session && (!sameTurn || body.scrollHeight - scroll - body.clientHeight < 3));
    cards = [];
    body.replaceChildren();
    if (session) {
      const feed = element("div", null, "rehearsal-feed");
      feed.setAttribute("role", "log");
      feed.setAttribute("aria-label", title.textContent);
      session.turns.forEach((turn, index) => {
        if (turn.saved && turn.reply.card) cards.push({index, card: turn.reply.card, text: turn.text});
        renderTurn(feed, turn, index);
      });
      body.append(feed);
      body.scrollTop = sameTurn ? scroll : body.scrollHeight;
    }
    count.textContent = String(cards.length);
    sync({busy, canPractice});
  }

  function close() {
    if (dialog.open) dialog.close();
  }

  function showMap(index) {
    if (!current || busy) return;
    mapContent.replaceChildren();
    if (!cards.length) {
      mapContent.append(element("p", tr("Нажмите «В карту ответов» под разбором, чтобы сохранить ответ.",
        "Select “Save to map” below a review to keep an answer here.")));
      dialog.showModal();
      return;
    }
    const search = element("input");
    search.type = "search";
    search.placeholder = tr("Найти ответ", "Find an answer");
    search.setAttribute("aria-label", search.placeholder);
    const topics = element("div", null, "rehearsal-topics");
    const sidebar = element("div");
    sidebar.append(search, topics);
    const reader = element("section", null, "rehearsal-reader");
    const grid = element("div", null, "rehearsal-map-grid");
    grid.append(sidebar, reader);
    mapContent.append(grid);
    let selected;
    const buttons = cards.map(({index, card, text}, position) => {
      const button = action("", () => select(index));
      button.append(element("small", String(position + 1).padStart(2, "0")), element("span", card.topic));
      topics.append(button);
      return {index, button, haystack: [text, ...Object.values(card)].join(" ").toLocaleLowerCase(lang)};
    });
    const empty = element("p", tr("Нет совпадений", "No matches"));
    empty.setAttribute("role", "status");
    topics.append(empty);

    function select(index) {
      selected = index;
      for (const item of buttons) item.button.setAttribute("aria-current", String(item.index === selected));
      reader.hidden = selected == null;
      empty.hidden = !reader.hidden;
      reader.replaceChildren();
      if (reader.hidden) return;
      const {card, text} = cards.find(entry => entry.index === selected);
      const lengths = element("div", null, "view-switch");
      const brief = action(tr("Коротко", "Short"), () => length(false));
      const full = action(tr("Развёрнуто", "Detailed"), () => length(true));
      const answer = element("p");
      function length(expanded) {
        brief.setAttribute("aria-pressed", String(!expanded));
        full.setAttribute("aria-pressed", String(expanded));
        answer.textContent = expanded ? card.full : card.brief;
      }
      lengths.append(brief, full);
      length(false);
      reader.append(element("small", current.title), element("h3", card.question), lengths, answer);
      for (const [label, value, open = false] of [
        [tr("Мой ответ", "My answer"), text], [tr("Если уточнят", "Follow-up"), card.followUp],
        [tr("Что проверить", "What to verify"), card.verify, true],
      ]) {
        if (!value) continue;
        const details = element("details");
        details.open = open;
        details.append(element("summary", label), element("p", value));
        reader.append(details);
      }
      const actions = element("div", null, "actions");
      const again = action(tr("Ответить ещё раз", "Try again"), () => {
        close();
        return onAction("practice", index);
      }, "primary");
      again.disabled = !canPractice;
      actions.append(again, action(tr("Убрать из карты", "Remove from map"), () => {
        close();
        return onAction("bookmark", index);
      }));
      reader.append(actions);
      if (!canPractice) reader.append(element("small", offline ? tr("Подключите ИИ для репетиции.", "Connect AI to rehearse.") : tr("Сначала отправьте или очистите черновик.",
        "Send or clear the current draft first.")));
      reader.scrollTop = 0;
    }

    search.oninput = () => {
      const query = search.value.trim().toLocaleLowerCase(lang);
      for (const item of buttons) item.button.hidden = !item.haystack.includes(query);
      if (!buttons.some(item => !item.button.hidden && item.index === selected)) {
        select(buttons.find(item => !item.button.hidden)?.index);
      }
    };
    select(cards.some(entry => entry.index === index) ? index : cards[0].index);
    dialog.showModal();
    search.focus();
    buttons.find(item => item.index === selected)?.button.scrollIntoView({block: "nearest"});
  }

  return {root, body, footer, render, sync, showMap, close};
}
