import {button, element} from "./application-fields.mjs";
import {providerError} from "./ai-draft.mjs";

export function browserConfirmation({id, lang, title, description, accept, destructive = false, onConfirm}) {
  const dialog = element("dialog", null, "browser-confirm");
  const heading = element("h2", title);
  heading.id = id + "-heading";
  const explanation = element("p", description);
  explanation.id = id + "-description";
  dialog.setAttribute("aria-labelledby", heading.id);
  dialog.setAttribute("aria-describedby", explanation.id);
  const cancel = button(lang === "en" ? "Cancel" : "Отмена", () => dialog.close());
  const confirm = button(accept, () => {
    if (!dialog.open) return;
    dialog.close();
    return onConfirm();
  });
  confirm.className = destructive ? "browser-remove" : "primary";
  const actions = element("footer");
  actions.append(cancel, confirm);
  dialog.append(heading, explanation, actions);
  return {dialog, ask() {
    if (dialog.open) return;
    dialog.showModal();
    cancel.focus();
  }};
}

let installing;

export function renderBrowserSetup({content, lang, invoke, isCurrent}) {
  const tr = (ru, en) => lang === "en" ? en : ru;
  const confirm = browserConfirmation({
    id: "browser-install", lang,
    title: tr("Установить браузер?", "Install browser?"),
    description: tr(
      "CareerAssist скачает Playwright и Chromium в отдельный каталог на этом устройстве. Нужен Python 3.10 или новее. Для установки подойдёт venv с pip или uv.",
      "CareerAssist will download Playwright and Chromium into a separate directory on this device. Python 3.10 or later with either venv and pip or uv is required."),
    accept: tr("Установить", "Install"), onConfirm: installBrowser,
  });
  const install = button(tr("Установить браузер", "Install browser"), confirm.ask);
  const manual = element("details", null, "browser-manual");
  manual.append(element("summary", tr("Установка вручную", "Manual installation")),
    element("p", tr("В отдельном окружении Python 3.10+ выполните обе команды.",
      "Run both commands in a separate Python 3.10+ environment.")),
    element("code", "python -m pip install playwright==1.64.1\npython -m playwright install chromium"),
    element("p", tr("Укажите абсолютный путь к интерпретатору в CAREERASSIST_BROWSER_PYTHON и перезапустите CareerAssist. Встроенную установку можно пропустить.",
      "Set CAREERASSIST_BROWSER_PYTHON to the interpreter’s absolute path and restart CareerAssist. You can skip the built-in installation.")));
  const status = element("p", "");
  status.setAttribute("role", "status");
  const error = element("p", "", "workspace-error");
  error.setAttribute("role", "alert");
  content.append(element("p", tr(
    "Для входа на hh.ru и LinkedIn достаточно установить Chromium один раз. Каждая площадка хранит сеанс в отдельном профиле на этом устройстве.",
    "Install Chromium once for both hh.ru and LinkedIn. Each site keeps its session in a separate profile on this device.")),
    install, manual, status, error, confirm.dialog);

  async function installBrowser() {
    if (!isCurrent() || install.disabled) return;
    install.disabled = true;
    error.textContent = "";
    status.textContent = tr("Устанавливаем Playwright и Chromium…", "Installing Playwright and Chromium…");
    try {
      installing ??= invoke("browser_install").finally(() => { installing = undefined; });
      await installing;
      if (isCurrent()) status.textContent = tr("Браузер установлен.", "Browser installed.");
    } catch (cause) {
      if (!isCurrent()) return;
      status.textContent = "";
      error.textContent = providerError(cause, lang);
    } finally {
      if (isCurrent()) install.disabled = false;
    }
  }
  if (installing) void installBrowser();
}
