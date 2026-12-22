import {button, element, field} from "./application-fields.mjs";

export function externalFields(ctx, details, rule, delivery) {
  const {tr, contacts} = ctx;
  if (!contacts) {
    details.append(element("p", tr("Укажите имя и действующую электронную почту в профиле.",
      "Add your name and a valid email address to your profile."), "workspace-error"),
      button(tr("Открыть профиль", "Open profile"), ctx.openProfile));
  } else {
    details.append(element("p", [contacts.name, contacts.email].join(" · "), "application-summary-note"));
  }
  const origins = field(details, tr("Разрешённые сайты (по одному HTTPS-адресу в строке)",
    "Allowed sites (one HTTPS origin per line)"), "textarea", {
    rows: 2, placeholder: "https://careers.example.com", value: rule.origins.join("\n"),
  });
  details.append(element("p", tr("Оставьте список пустым, чтобы разрешить любой сайт работодателя из вакансии.",
    "Leave the list empty to allow any employer site linked from the posting."), "application-summary-note"));
  origins.oninput = () => {
    delivery.textContent = origins.value.trim()
      ? tr("Для новых вакансий CareerAssist отправит резюме и контакты только на разрешённые сайты. Если есть поле для письма, его заполнит ИИ.",
        "For new jobs, only approved sites will receive your résumé and contact details. AI will fill in a cover letter if requested.")
      : tr("Для новых вакансий CareerAssist отправит резюме и контакты на любой сайт работодателя из вакансии. Если есть поле для письма, его заполнит ИИ.",
        "For new jobs, any employer site linked from the posting can receive your résumé and contact details. AI will fill in a cover letter if requested.");
  };
  origins.oninput();
  return {
    values: () => ({
      origins: origins.value.split(/\r?\n/u).map(origin => origin.trim()).filter(Boolean),
    }),
  };
}
