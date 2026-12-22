import {providerError} from "./ai-draft.mjs";
import {element, button} from "./application-fields.mjs";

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

export function telegramFields(ctx, details, delivery) {
  const {tr, lang, invoke, isCurrent} = ctx;
  details.append(accountSetup(tr, lang, invoke, isCurrent));
  delivery.textContent = tr(
    "Для новых вакансий CareerAssist отправит резюме и сообщение от ИИ с вашего аккаунта только по контакту для откликов из поста.",
    "For new jobs, your Telegram account will send your résumé and an AI message only to the application contact listed in the post.");
  return {values: () => ({})};
}
