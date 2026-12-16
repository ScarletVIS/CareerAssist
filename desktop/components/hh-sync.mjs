import {button, element} from "./application-fields.mjs";
import {browserConfirmation} from "./browser-settings.mjs";
import {providerError} from "./ai-draft.mjs";

function option(parent, caption) {
  const label = element("label");
  const input = element("input");
  input.type = "checkbox";
  label.append(input, element("span", caption));
  parent.append(label);
  return input;
}

export async function renderHhSettings({lang, content, invoke, isCurrent, registerHhRefresh, onHhChange, openTracker}) {
  const tr = (ru, en) => lang === "en" ? en : ru;
  const date = new Intl.DateTimeFormat(lang, {dateStyle: "medium", timeStyle: "short"});
  const when = seconds => date.format(seconds * 1000);
  const confirm = browserConfirmation({
    id: "hh-disconnect", lang, destructive: true,
    title: tr("Отключить hh.ru?", "Disconnect hh.ru?"),
    description: tr("Профиль браузера, история статусов и сообщения с hh.ru будут удалены с устройства. Записи трекера и данные на hh.ru сохранятся.",
      "The browser profile, hh.ru status history and messages will be removed from this device. Tracker entries and your data on hh.ru will stay intact."),
    accept: tr("Отключить", "Disconnect"), onConfirm: () => run("browser_disconnect"),
  });
  const header = element("div", null, "hh-header");
  const account = element("strong");
  const check = button(tr("Проверить сейчас", "Check now"), () => run("browser_sync"));
  const tracker = button(tr("Открыть трекер", "Open tracker"), openTracker);
  header.append(account, check);
  const last = element("p", "", "company");
  const partial = element("p", tr(
    "Проверена только часть данных. В списке могут оставаться прежние статусы и сообщения.",
    "Only part of the data was checked. Some statuses and messages may be out of date."), "hh-warning");
  const settings = element("div", null, "hh-settings");
  const login = element("p", tr(
    "В течение 5 минут войдите на hh.ru в окне Chromium. Если сайт попросит пройти проверку, выполните её самостоятельно. После входа откройте «Отклики» в той же вкладке. Профиль останется на этом устройстве.",
    "Sign in on hh.ru in Chromium within 5 minutes. Complete any verification yourself. After signing in, open Applications in the same tab. The profile stays on this device."));
  const tracking = element("p", tr(
    "Статусы откликов появятся в трекере. Переписку можно загрузить по желанию. Ручные статусы сохранятся. Приложение ничего не отправляет работодателям.",
    "See application statuses and optional conversations in the tracker. Manual statuses stay intact. Nothing is sent to employers."));
  const reconnect = element("p", tr(
    "Для повторного входа откроется новый профиль. Только после успешного подключения он заменит прежний профиль и локальную историю hh.ru.",
    "Signing in again uses a new profile. It replaces the previous profile and local hh.ru history only after a successful connection."));
  const risk = element("p", tr(
    "Правила hh.ru запрещают имитацию действий соискателя. За автоматические действия в браузере hh.ru может ограничить доступ к аккаунту.",
    "hh.ru prohibits software that mimics an applicant’s actions. Browser automation may lead to account restrictions."), "hh-warning");
  risk.id = "hh-risk";
  const options = element("div", null, "hh-options");
  const messages = option(options, tr("Загружать переписку на это устройство", "Download conversations to this device"));
  const receipt = element("small", tr("При открытии чата hh.ru может отметить сообщения как прочитанные.",
    "Opening a chat may mark messages as read on hh.ru."));
  receipt.id = "hh-read-receipt";
  messages.setAttribute("aria-describedby", receipt.id);
  options.append(receipt);
  const automatic = option(options, tr("Проверять каждые 10 минут, пока приложение запущено",
    "Check every 10 minutes while the app is running"));
  const connect = button(tr("Подключить hh.ru", "Connect hh.ru"), () => run("browser_connect"));
  connect.className = "primary";
  connect.setAttribute("aria-describedby", risk.id);
  const save = button(tr("Сохранить настройки", "Save settings"), () => run("browser_preferences"));
  const disconnect = button(tr("Отключить hh.ru", "Disconnect hh.ru"), confirm.ask);
  const actions = element("div", null, "actions");
  actions.append(connect, save, tracker, disconnect);
  settings.append(tracking, login, reconnect, risk, options, actions);
  const unsaved = element("small", tr("Сохраните изменения настроек перед проверкой.",
    "Save your settings before checking for updates."));
  const status = element("p", "", "hh-status");
  status.setAttribute("role", "status");
  const error = element("p", "", "workspace-error");
  error.setAttribute("role", "alert");
  const retry = button(tr("Повторить", "Retry"), () => run("browser_state"));
  content.append(header, last, partial, settings, unsaved, status, error, retry, confirm.dialog);

  let state;
  let busy = false;
  let loadingState = false;
  let pendingRefresh;
  const loadState = () => invoke("browser_state", {summaryOnly: true});
  const ready = value => value?.connected && !value.needsLogin;
  const dirty = () => state && (state.automatic !== automatic.checked || state.readMessages !== messages.checked);
  function controls() {
    check.hidden = save.hidden = !ready(state);
    partial.hidden = !state?.partial;
    unsaved.hidden = !ready(state) || !dirty();
    check.disabled = busy || dirty();
    save.disabled = busy || !dirty();
    connect.hidden = login.hidden = Boolean(ready(state));
    tracker.hidden = !state?.connected;
    header.hidden = !state;
    disconnect.hidden = !(state?.connected || state?.needsLogin);
    reconnect.hidden = !state?.needsLogin;
    settings.hidden = !state;
    retry.hidden = busy || Boolean(state);
    automatic.disabled = messages.disabled = connect.disabled = disconnect.disabled = busy;
    content.setAttribute("aria-busy", String(busy));
  }
  messages.onchange = automatic.onchange = controls;

  function show(next, preserveDraft = false) {
    const keepOptions = preserveDraft && dirty() && ready(next);
    // A completed sync can include conversations. Only the tracker needs them.
    const {connected, needsLogin, automatic: auto, readMessages, lastSync, partial} = next;
    state = {connected, needsLogin, automatic: auto, readMessages, lastSync, partial};
    if (!keepOptions) {
      automatic.checked = state.automatic;
      messages.checked = state.readMessages;
    }
    account.textContent = state.needsLogin ? tr("Требуется повторный вход", "Sign in again")
      : state.connected ? tr("Аккаунт подключён", "Account connected") : tr("Аккаунт не подключён", "Account not connected");
    connect.textContent = state.needsLogin ? tr("Войти снова", "Sign in again") : tr("Подключить hh.ru", "Connect hh.ru");
    last.textContent = [
      state.lastSync && tr(`Последняя проверка — ${when(state.lastSync)}`, `Last checked ${when(state.lastSync)}`),
      ready(state) && (state.automatic ? tr("Каждые 10 минут", "Every 10 minutes") : tr("Вручную", "Manual checks")),
      ready(state) && (state.readMessages ? tr("Статусы и переписка", "Statuses and chats") : tr("Только статусы", "Statuses only")),
    ].filter(Boolean).join(" · ");
    controls();
  }

  async function run(command, precedingError) {
    if (busy || !isCurrent()) return;
    busy = true;
    loadingState = command === "browser_state";
    controls();
    error.textContent = "";
    status.textContent = command === "browser_connect" ? tr("Войдите в Chromium и откройте «Отклики» на hh.ru…", "Sign in and open Applications on hh.ru in Chromium…")
      : tr("Обновляем…", "Updating…");
    try {
      const options = {automatic: automatic.checked, readMessages: messages.checked};
      const next = command === "browser_state" ? await loadState()
        : command === "browser_connect" || command === "browser_preferences" ? await invoke(command, options)
        : await invoke(command);
      if (command !== "browser_state") onHhChange?.(next);
      if (!isCurrent()) return;
      status.textContent = "";
      show(next, command === "browser_state");
      if (precedingError) error.textContent = providerError(precedingError, lang);
      if (command === "browser_preferences") status.textContent = tr("Настройки сохранены.", "Settings saved.");
      if (command === "browser_sync" || command === "browser_connect") {
        status.textContent = tr(`Обновлено откликов — ${next.changed}.`, `Applications updated — ${next.changed}.`);
      }
    } catch (cause) {
      if (!isCurrent()) {
        if (command === "browser_sync" || command === "browser_connect") await onHhChange?.(null, cause);
        return;
      }
      status.textContent = "";
      error.textContent = providerError(cause, lang);
      if (command === "browser_sync") {
        // A failed check can invalidate the session without dropping cached conversations.
        const cached = await loadState().catch(() => null);
        if (cached && isCurrent()) show(cached, true);
      }
    } finally {
      busy = false;
      loadingState = false;
      if (isCurrent()) controls();
      if (pendingRefresh) {
        const pending = pendingRefresh;
        pendingRefresh = undefined;
        await refresh(...pending);
      }
    }
  }

  const refresh = async (result, cause) => {
    if (!isCurrent()) return;
    // A check started in the tracker may finish while Settings is opening.
    if (loadingState) pendingRefresh = [result, cause];
    if (busy) return;
    if (!result) return run("browser_state", cause);
    show(result, true);
    status.textContent = "";
    error.textContent = cause ? providerError(cause, lang) : "";
  };
  registerHhRefresh?.(refresh);
  await run("browser_state");
  return refresh;
}
