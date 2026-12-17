import {button, element, field} from "./application-fields.mjs";

export function externalFields(ctx, details, rule) {
  const {tr, contacts} = ctx;
  if (!contacts) {
    details.append(element("p", tr("Укажите имя и действующую электронную почту в профиле.",
      "Add your name and a valid email address to your profile."), "workspace-error"),
      button(tr("Открыть профиль", "Open profile"), ctx.openProfile));
  }
  const origins = field(details, tr("Разрешённые сайты (по одному HTTPS-адресу в строке)",
    "Allowed sites (one HTTPS origin per line)"), "textarea", {
    rows: 2, placeholder: "https://careers.example.com", value: rule.origins.join("\n"),
  });
  const anySite = tr("Любой сайт работодателя по ссылке для отклика в вакансии",
    "Any employer site linked for applications in the posting");
  details.append(element("p", tr("Оставьте список пустым, чтобы разрешить любой сайт работодателя из вакансии.",
    "Leave the list empty to allow any employer site linked from the posting."), "application-summary-note"));
  return {
    values: () => ({
      origins: origins.value.split(/\r?\n/u).map(origin => origin.trim()).filter(Boolean),
    }),
    review(item, add) {
      add(tr("Контакты из профиля", "Profile contact details"), [contacts.name, contacts.email].join(" · "));
      add(tr("Разрешённые сайты", "Allowed sites"), item.origins.join("\n") || anySite);
      return tr("CareerAssist отправит контакты и резюме через форму работодателя. Резюме попадёт в текстовое поле или во вложение TXT или DOCX.",
        "CareerAssist will submit your contact details and résumé through the employer’s form, using a text field or a TXT or DOCX attachment.");
    },
  };
}
