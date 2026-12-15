import {providerError} from "./ai-draft.mjs";
import {element, button, field} from "./application-fields.mjs";

function accountSetup(tr, lang, invoke, isCurrent) {
  const section = element("details");
  section.append(element("summary", tr("Подключить аккаунт Telegram", "Connect a Telegram account")));
  const feedback = element("p");
  feedback.setAttribute("role", "status");
  const exportScript = button(tr("Сохранить скрипт настройки", "Save setup script"), async () => {
    exportScript.disabled = true;
    feedback.textContent = "";
    try {
      const saved = await invoke("telegram_apply_export_login");
      if (isCurrent() && saved) feedback.textContent = tr("Скрипт сохранён. Запустите команду ниже из его папки.", "Script saved. Run the command below from its folder.");
    } catch (cause) {
      if (isCurrent()) feedback.textContent = providerError(cause, lang);
    } finally {
      if (isCurrent()) exportScript.disabled = false;
    }
  });
  const verify = button(tr("Проверить подключение", "Check connection"), async () => {
    verify.disabled = true;
    feedback.textContent = tr("Проверяем аккаунт…", "Checking account…");
    try {
      const id = await invoke("telegram_apply_account");
      if (isCurrent()) feedback.textContent = tr(`Подключён аккаунт Telegram №${id}`, `Connected Telegram account #${id}`);
    } catch (cause) {
      if (isCurrent()) feedback.textContent = providerError(cause, lang);
    } finally {
      if (isCurrent()) verify.disabled = false;
    }
  });
  section.append(element("p", tr("Для первого входа сохраните скрипт и запустите его из терминала в папке, куда он сохранён. Нужен Python 3.9 или новее.",
    "For first-time sign-in, save the script and run it in a terminal from the folder where you saved it. Python 3.9 or newer is required.")),
    exportScript, element("pre", "Linux / macOS   python3 telegram-account.py setup\nWindows         py -3 telegram-account.py setup"),
    element("p", tr("Скрипт установит Telethon в локальное окружение CareerAssist. Введите свой API ID и API hash с my.telegram.org, номер телефона, код Telegram и при необходимости пароль двухэтапной проверки в терминале.",
      "The script installs Telethon in CareerAssist’s local environment. Enter your API ID and API hash from my.telegram.org, phone number, Telegram code, and any two-step verification password in the terminal.")),
    verify, feedback);
  return section;
}

export function telegramFields({tr, lang, invoke, isCurrent}, sourceForm, details, rule) {
  sourceForm.append(accountSetup(tr, lang, invoke, isCurrent));
  const message = field(details, tr("Сопроводительное сообщение (необязательно, до 800 символов)",
    "Accompanying message (optional, up to 800 characters)"), "textarea", {rows: 4, maxLength: 800, value: rule.message});
  return {
    values: () => ({message: message.value.trim()}),
    review(item, add) {
      if (item.message) add(tr("Сообщение", "Message"), item.message);
      return tr("С личного аккаунта Telegram уйдёт резюме в TXT, название вакансии и ссылка на пост. Получатель должен быть явно указан в публикации для откликов.",
        "Your personal Telegram account will send the TXT résumé, job title and post link only to a contact explicitly listed for applications.");
    },
  };
}
