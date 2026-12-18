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

export function renderBrowserSetup({content, lang, invoke, isCurrent, openLogs}) {
  const tr = (ru, en) => lang === "en" ? en : ru;
  const confirm = browserConfirmation({
    id: "browser-install", lang,
    title: tr("Установить браузер?", "Install browser?"),
    description: tr(
      "CareerAssist установит Playwright и Chromium в папку приложения. При необходимости приложение скачает утилиту uv и отдельную копию Python. Системный Python останется без изменений. Если Linux заблокирует запуск Chromium, CareerAssist попробует открыть установленный Google Chrome с отдельным профилем.",
      "CareerAssist will install Playwright and Chromium in its own folder. If needed, it will also download uv and a private copy of Python. Your system Python will remain unchanged. If Linux blocks Chromium, CareerAssist will try to run Google Chrome with a separate profile if it’s installed."),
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
  const logs = button(tr("Посмотреть в логах", "View in logs"), () => openLogs(error.textContent));
  logs.hidden = true;
  content.append(element("p", tr(
    "CareerAssist автоматически подготовит Python и установит Chromium для hh.ru и LinkedIn. Сеансы хранятся в отдельных профилях на этом устройстве.",
    "CareerAssist automatically sets up Python and installs Chromium for both hh.ru and LinkedIn. Each site keeps its session in a separate profile on this device.")),
    install, manual, status, error, logs, confirm.dialog);

  async function installBrowser() {
    if (!isCurrent() || install.disabled) return;
    install.disabled = true;
    logs.hidden = true;
    error.textContent = "";
    status.textContent = tr("Готовим Python, Playwright и Chromium. Загрузка может занять несколько минут…", "Setting up Python, Playwright and Chromium. Downloads can take several minutes…");
    try {
      installing ??= invoke("browser_install").finally(() => { installing = undefined; });
      const browser = await installing;
      if (!isCurrent()) return;
      if (browser === "chrome_ready") {
        status.textContent = tr("Google Chrome готов к работе в отдельном профиле.",
          "Google Chrome is ready to use with a separate profile.");
      } else if (browser === "chrome") {
        status.textContent = tr("Система заблокировала запуск Chromium. CareerAssist использует Google Chrome с отдельным профилем.",
          "The system blocked Chromium. CareerAssist is using Google Chrome with a separate profile.");
        logs.hidden = !openLogs;
      } else {
        status.textContent = tr("Браузер установлен.", "Browser installed.");
      }
    } catch (cause) {
      if (!isCurrent()) return;
      status.textContent = "";
      error.textContent = providerError(cause, lang);
      logs.hidden = !openLogs;
    } finally {
      if (isCurrent()) install.disabled = false;
    }
  }
  if (installing) void installBrowser();
}
