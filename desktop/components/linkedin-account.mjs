import {button, element} from "./application-fields.mjs";
import {browserConfirmation} from "./browser-settings.mjs";
import {providerError} from "./ai-draft.mjs";

// One local profile, shared by the search form, vacancy links and Settings.
// Keep the native request alive while the user navigates between screens.
let active;

function operation(invoke, command, args) {
  const result = (async () => {
    try {
      return {state: await invoke(command, args)};
    } catch (cause) {
      // Opening Jobs may invalidate the session. Preserve the original error.
      const state = await invoke("linkedin_browser_state").catch(() => null);
      return {state, cause};
    }
  })();
  active = {command, result: result.finally(() => { active = undefined; })};
  return active;
}

async function observe({command, result}, {lang, onStatus, onState, onError}) {
  const tr = (ru, en) => lang === "en" ? en : ru;
  onStatus?.(command === "linkedin_browser_open"
    ? tr("Вакансии открываются в Chromium. Закройте окно, чтобы завершить просмотр.",
      "Opening jobs in Chromium. Close the window when you finish browsing.")
    : command === "linkedin_browser_connect"
      ? tr("Завершите вход в LinkedIn в окне Chromium…", "Finish signing in to LinkedIn in Chromium…")
      : tr("Отключаем LinkedIn…", "Disconnecting LinkedIn…"));
  const {state, cause} = await result;
  onStatus?.("");
  if (state) onState?.(state);
  if (cause) onError?.(providerError(cause, lang));
}

export async function openLinkedInJobs({invoke, lang, input = "", onStatus, onState, onError}) {
  if (active) {
    onError?.(lang === "en" ? "Finish the current LinkedIn session in Chromium first."
      : "Сначала завершите текущую работу с LinkedIn в Chromium.");
    return;
  }
  await observe(operation(invoke, "linkedin_browser_open", {input}), {lang, onStatus, onState, onError});
}

export async function renderLinkedInSettings({content, lang, invoke, isCurrent, openLinkedInSearch, openLinkedInIntake}) {
  const tr = (ru, en) => lang === "en" ? en : ru;
  const account = element("strong");
  const help = element("p", tr(
    "В течение 5 минут войдите в LinkedIn в Chromium и откройте ленту или раздел «Вакансии» в той же вкладке. Профиль останется на этом устройстве. Фонового сбора данных аккаунта нет.",
    "Sign in to LinkedIn in Chromium within 5 minutes and open Feed or Jobs in the same tab. The profile stays on this device. CareerAssist does not collect account data in the background."));
  const risk = element("p", tr(
    "LinkedIn может ограничить доступ к аккаунту за автоматические действия в браузере.",
    "LinkedIn may restrict account access for automated browser activity."), "linkedin-warning");
  risk.id = "linkedin-browser-risk";
  const connect = button(tr("Подключить LinkedIn", "Connect LinkedIn"), () => run("linkedin_browser_connect"));
  connect.setAttribute("aria-describedby", risk.id);
  connect.className = "primary";
  const jobs = button(tr("Смотреть вакансии", "Browse jobs"), () => {
    if (busy || !isCurrent()) return;
    return openLinkedInJobs({invoke, ...observer});
  });
  jobs.className = "primary";
  const confirm = browserConfirmation({
    id: "linkedin-disconnect", lang, destructive: true,
    title: tr("Отключить LinkedIn?", "Disconnect LinkedIn?"),
    description: tr(
      "Локальный профиль LinkedIn будет удалён с устройства. Сохранённые вакансии, расписания и аккаунт на сайте сохранятся.",
      "The local LinkedIn browser profile will be deleted from this device. Saved jobs, scheduled searches and your LinkedIn account will stay intact."),
    accept: tr("Отключить", "Disconnect"), onConfirm: () => run("linkedin_browser_disconnect"),
  });
  const disconnect = button(tr("Отключить LinkedIn", "Disconnect LinkedIn"), confirm.ask);
  const actions = element("div", null, "actions");
  actions.append(connect, jobs, disconnect);
  const browse = element("p", tr(
    "Открывайте вакансии в Chromium с подключённым аккаунтом. CareerAssist не собирает данные аккаунта в фоне.",
    "Browse jobs in Chromium with your connected account. CareerAssist does not collect account data in the background."));
  const status = element("p", "");
  status.setAttribute("role", "status");
  const error = element("p", "", "workspace-error");
  error.setAttribute("role", "alert");
  const retry = button(tr("Повторить", "Retry"), load);
  const search = element("div", null, "linkedin-public");
  const links = element("div", null, "actions");
  if (openLinkedInIntake) links.append(button(tr("Поиск вакансий", "Search jobs"), openLinkedInIntake));
  links.append(button(tr("Настроить поиск", "Set up search"), openLinkedInSearch));
  search.append(element("p", tr("Публичный поиск вакансий без входа в аккаунт", "Search public jobs without signing in")), links);
  content.append(account, help, browse, risk, actions, status, error, retry, search, confirm.dialog);

  let state;
  let busy;
  function controls() {
    const ready = state?.connected && !state.needsLogin;
    account.hidden = actions.hidden = !state;
    account.textContent = state?.needsLogin ? tr("Требуется повторный вход", "Sign in again")
      : ready ? tr("Аккаунт подключён", "Account connected") : tr("Аккаунт не подключён", "Account not connected");
    connect.textContent = state?.needsLogin ? tr("Войти снова в LinkedIn", "Sign in to LinkedIn again")
      : tr("Подключить LinkedIn", "Connect LinkedIn");
    connect.hidden = help.hidden = !state || Boolean(ready);
    jobs.hidden = browse.hidden = !ready;
    disconnect.hidden = !(state?.connected || state?.needsLogin);
    retry.hidden = busy || Boolean(state);
    connect.disabled = jobs.disabled = disconnect.disabled = busy;
  }
  const observer = {
    lang,
    onStatus(text) {
      if (!isCurrent()) return;
      busy = Boolean(text);
      if (busy) error.textContent = "";
      status.textContent = text;
      controls();
    },
    onState(next) {
      if (!isCurrent()) return;
      state = next;
      controls();
    },
    onError(message) {
      if (isCurrent()) error.textContent = message;
    },
  };
  function run(command) {
    if (busy || !isCurrent() || active) return;
    return observe(operation(invoke, command), observer);
  }
  async function load() {
    if (busy || !isCurrent()) return;
    if (active) return observe(active, observer);
    observer.onStatus(tr("Проверяем подключение…", "Checking connection…"));
    try {
      observer.onState(await invoke("linkedin_browser_state"));
    } catch (cause) {
      observer.onError(providerError(cause, lang));
    } finally {
      observer.onStatus("");
    }
  }
  await load();
}
