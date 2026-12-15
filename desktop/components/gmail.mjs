import {button, element} from "./application-fields.mjs";
import {providerError} from "./ai-draft.mjs";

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

export async function renderGmail({content, toolbar, invoke, lang, isCurrent, sync, openTracker}) {
  const tr = (ru, en) => lang === "en" ? en : ru;
  toolbar.append(element("h1", tr("Ответы из Gmail", "Replies from Gmail")));
  const page = element("section", null, "card workspace-form");
  const account = element("h2");
  const explanation = element("p", tr(
    "Каждые 10 минут CareerAssist проверяет входящие письма и отмечает ответ в трекере, если компания и должность однозначно совпали с откликом.",
    "Every 10 minutes, CareerAssist checks incoming mail and marks a reply in the tracker when the employer and role identify a single application."));
  const setup = element("p");
  setup.id = "gmail-sign-in-help";
  const status = element("p");
  status.setAttribute("role", "status");
  const error = element("p", null, "workspace-error");
  error.setAttribute("role", "alert");
  const actions = element("div", null, "actions");
  const signIn = tr("Войти через Google", "Sign in with Google");
  const connect = button(signIn, () => run("gmail_connect"));
  connect.setAttribute("aria-describedby", setup.id);
  const check = button(tr("Проверить сейчас", "Check now"), () => run("gmail_sync"));
  const disconnect = button(tr("Отключить Gmail", "Disconnect Gmail"), () => run("gmail_disconnect"));
  const tracker = button(tr("Открыть трекер", "Open tracker"), openTracker);
  actions.append(connect, check, tracker, disconnect);
  page.append(account, explanation, setup, actions, status, error);
  let signInAvailable = false;
  let busy = false;
  function updateControls() {
    connect.disabled = busy || !signInAvailable;
    check.disabled = disconnect.disabled = busy;
  }
  function show(state) {
    signInAvailable = state.signInAvailable;
    account.textContent = state.connected ? state.email : tr("Почта не подключена", "Mailbox disconnected");
    setup.hidden = state.connected && signInAvailable;
    setup.textContent = signInAvailable ? tr(
      "В браузере выберите аккаунт Google и разрешите CareerAssist читать почту. Для поиска ответов используются только заголовки, метки и даты писем.",
      "Choose a Google account in your browser and allow CareerAssist to read your mail. Only message headers, labels and dates are used to find replies.")
      : tr("Вход через Google недоступен в этой сборке CareerAssist.", "Google sign-in is unavailable in this build of CareerAssist.");
    connect.textContent = state.connected ? tr("Подключить заново", "Reconnect") : signIn;
    disconnect.hidden = check.hidden = tracker.hidden = !state.connected;
    check.className = "primary";
    connect.className = state.connected ? "" : "gmail-google-sign-in";
    updateControls();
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
  async function run(command) {
    if (busy || (command === "gmail_connect" && !signInAvailable)) return;
    busy = true;
    updateControls();
    error.textContent = "";
    status.textContent = command === "gmail_connect" ? tr("Завершите вход в браузере…", "Finish signing in through your browser…")
      : tr("Обновляем…", "Updating…");
    try {
      let state = command === "gmail_sync" ? await sync() : await invoke(command);
      if (command === "gmail_connect" && state.connected) {
        if (isCurrent()) {
          show(state);
          status.textContent = tr("Проверяем входящие…", "Checking incoming mail…");
        }
        state = await sync();
      }
      if (isCurrent()) show(state);
    } catch (cause) {
      if (!isCurrent()) return;
      status.textContent = "";
      error.textContent = providerError(cause, lang);
    } finally {
      busy = false;
      updateControls();
    }
  }
  const state = await invoke("gmail_state");
  if (!isCurrent()) return;
  show(state);
  content.append(page);
  return (result, cause) => {
    if (busy || !isCurrent()) return;
    if (result) show(result);
    error.textContent = cause ? providerError(cause, lang) : "";
  };
}
