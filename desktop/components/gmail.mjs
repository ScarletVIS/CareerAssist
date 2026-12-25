import {button, element} from "./application-fields.mjs";
import {providerError} from "./ai-draft.mjs";
import {externalLink} from "./vacancy-links.mjs";

export function gmailPrivacy({invoke, lang}) {
  const english = lang === "en";
  return externalLink(english ? "Privacy Policy" : "Политика конфиденциальности",
    english ? "https://homeassistjob.com/en/privacy/" : "https://homeassistjob.com/privacy/",
    {invoke, lang});
}

// Keep one mailbox check in flight even if the timer fires during a manual check.
export function gmailSync(invoke, onReplies) {
  let pending;
  return () => {
    pending ??= invoke("gmail_sync").then(state => {
      if (state.matched > 0) onReplies(state.matched);
      return state;
    }).finally(() => { pending = undefined; });
    return pending;
  };
}

export function renderGmail(context) {
  const {content, toolbar, lang} = context;
  toolbar.append(element("h1", lang === "en" ? "Replies from Gmail" : "Ответы из Gmail"));
  const page = element("section", null, "card workspace-form");
  content.append(page);
  return renderMailbox(page, context, false);
}

export function renderGmailSettings(context) {
  return renderMailbox(context.content, context, true);
}

async function renderMailbox(page, {invoke, lang, isCurrent, sync, openTracker, openSettings, openReplies}, manage) {
  const tr = (ru, en) => lang === "en" ? en : ru;
  const account = element(manage ? "strong" : "h2", null, "gmail-account");
  const explanation = element("p", tr(
    "Каждые 10 минут CareerAssist проверяет входящие письма и отмечает ответ в трекере, если компания и должность однозначно совпали с откликом.",
    "Every 10 minutes, CareerAssist checks incoming mail and marks a reply in the tracker when the employer and role identify a single application."));
  const status = element("p");
  status.setAttribute("role", "status");
  const error = element("p", null, "workspace-error");
  error.setAttribute("role", "alert");
  const actions = element("div", null, "actions");
  explanation.textContent += " ";
  explanation.append(gmailPrivacy({invoke, lang}));
  page.append(account, explanation);
  let busy = false;
  let state;
  let updateControls;
  if (manage) {
    const setup = element("p");
    setup.id = "gmail-sign-in-help";
    page.append(setup);
    const signIn = tr("Войти через Google", "Sign in with Google");
    const connect = button(signIn, () => run("gmail_connect"));
    connect.setAttribute("aria-describedby", setup.id);
    const disconnect = button(tr("Отключить Gmail", "Disconnect Gmail"), () => run("gmail_disconnect"));
    const replies = button(tr("Открыть ответы", "Open replies"), openReplies);
    const readOnly = button(tr("Подключить только для чтения", "Reconnect for reading only"), () => run("gmail_connect", false));
    actions.append(connect, disconnect, replies, readOnly);
    updateControls = () => {
      setup.hidden = state.connected && state.signInAvailable && !state.canSend;
      setup.textContent = state.canSend ? tr(
        "Вы разрешили проверять ответы и отправлять отклики. Для отправки нужен отдельный выбор Gmail в разделе «Автоотклики».",
        "You allowed checking replies and sending applications. Select Gmail under Automatic applications to enable sending.")
        : state.signInAvailable ? tr(
        "В браузере выберите аккаунт Google и разрешите CareerAssist читать почту. Для поиска ответов используются только заголовки, метки и даты писем.",
        "Choose a Google account in your browser and allow CareerAssist to read your mail. Only message headers, labels and dates are used to find replies.")
        : tr("Вход через Google недоступен в этой сборке CareerAssist.", "Google sign-in is unavailable in this build of CareerAssist.");
      connect.textContent = state.connected ? tr("Подключить заново", "Reconnect") : signIn;
      connect.className = state.connected ? "" : "gmail-google-sign-in";
      connect.disabled = busy || !state.signInAvailable;
      disconnect.disabled = replies.disabled = busy;
      disconnect.hidden = replies.hidden = !state.connected;
      readOnly.hidden = !state.canSend;
      readOnly.disabled = connect.disabled;
    };
  } else {
    const check = button(tr("Проверить сейчас", "Check now"), () => run("gmail_sync"));
    check.className = "primary";
    const tracker = button(tr("Открыть трекер", "Open tracker"), openTracker);
    const settings = button(tr("Настройки Gmail", "Gmail settings"), openSettings);
    actions.append(check, tracker, settings);
    updateControls = () => {
      check.hidden = tracker.hidden = !state.connected;
      check.disabled = busy;
      settings.className = state.connected ? "" : "primary";
      settings.textContent = state.connected ? tr("Настройки Gmail", "Gmail settings")
        : tr("Подключить Gmail в настройках", "Connect Gmail in Settings");
    };
  }
  page.append(actions, status, error);
  actions.hidden = true;
  function show(next) {
    state = next;
    account.textContent = state.connected ? state.email : tr("Почта не подключена", "Mailbox disconnected");
    updateControls();
    actions.hidden = false;
    status.textContent = "";
    if (state.hasMore) {
      status.textContent = tr(`Проверена часть почты. Новых ответов — ${state.matched}. Продолжим при следующей проверке.`,
        `Mailbox partially checked. New replies — ${state.matched}. The next check will continue the scan.`);
    } else if (state.connected && state.lastSync) {
      const when = new Date(state.lastSync * 1000).toLocaleString(lang);
      status.textContent = tr(`Последняя проверка — ${when}. Новых ответов — ${state.matched}.`,
        `Last checked ${when}. New replies — ${state.matched}.`);
    }
  }
  async function run(command, send = state?.canSend) {
    if (busy || !state || (command === "gmail_connect" && !state.signInAvailable)) return;
    busy = true;
    updateControls();
    error.textContent = "";
    status.textContent = command === "gmail_connect" ? tr("Завершите вход в браузере…", "Finish signing in through your browser…")
      : tr("Обновляем…", "Updating…");
    try {
      let result = command === "gmail_sync" ? await sync()
        : command === "gmail_connect" && state.canSend ? await invoke(command, {send}) : await invoke(command);
      if (command === "gmail_connect" && result.connected) {
        if (isCurrent()) {
          show(result);
          status.textContent = tr("Проверяем входящие…", "Checking incoming mail…");
        }
        result = await sync();
      }
      if (isCurrent()) show(result);
    } catch (cause) {
      if (!isCurrent()) return;
      status.textContent = "";
      error.textContent = providerError(cause, lang);
    } finally {
      busy = false;
      updateControls();
    }
  }
  try {
    const initial = await invoke("gmail_state");
    if (!isCurrent()) return;
    show(initial);
  } catch (cause) {
    if (!isCurrent()) return;
    error.textContent = providerError(cause, lang);
  }
  return (result, cause) => {
    if (busy || !isCurrent()) return;
    if (result) show(result);
    error.textContent = cause ? providerError(cause, lang) : "";
  };
}
