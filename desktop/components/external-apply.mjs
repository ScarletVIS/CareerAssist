import {element, field} from "./application-fields.mjs";

export function externalFields({tr}, details, rule) {
  const contacts = element("div", null, "workspace-fields");
  const name = field(contacts, tr("Имя для отклика", "Applicant name"), "input", {required: true, autocomplete: "name", value: rule.name});
  const email = field(contacts, tr("Электронная почта", "Email address"), "input", {type: "email", required: true, autocomplete: "email", value: rule.email});
  details.append(contacts);
  const origins = field(details, tr("Разрешённые сайты (по одному HTTPS-адресу в строке)",
    "Allowed sites (one HTTPS origin per line)"), "textarea", {
    rows: 2, placeholder: "https://careers.example.com", value: rule.origins.join("\n"),
  });
  const anySite = tr("Любой сайт работодателя по ссылке для отклика в вакансии",
    "Any employer site linked for applications in the posting");
  details.append(element("p", tr("Оставьте список пустым, чтобы разрешить любой сайт работодателя из вакансии.",
    "Leave the list empty to allow any employer site linked from the posting."), "application-summary-note"));
  const letter = field(details, tr("Сопроводительное письмо (по желанию)", "Cover letter (optional)"), "textarea", {
    rows: 3, value: rule.letter,
  });
  return {
    values: () => ({
      origins: origins.value.split(/\r?\n/u).map(origin => origin.trim()).filter(Boolean),
      name: name.value.trim(), email: email.value.trim(), letter: letter.value.trim(),
    }),
    review(item, add) {
      add(tr("Контакты", "Contact details"), [item.name, item.email].join(" · "));
      add(tr("Разрешённые сайты", "Allowed sites"), item.origins.join("\n") || anySite);
      if (item.letter) add(tr("Письмо", "Cover letter"), item.letter);
      return tr("CareerAssist отправит контакты и резюме через форму работодателя. Резюме попадёт в текстовое поле или во вложение TXT или DOCX.",
        "CareerAssist will submit your contact details and résumé through the employer’s form, using a text field or a TXT or DOCX attachment.");
    },
  };
}
