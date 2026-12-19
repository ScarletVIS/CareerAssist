import {configuredProviderOptions, providerNames} from "./ai-draft.mjs";
import {button, element} from "./application-fields.mjs";

function hasProfessionalDetails(profile) {
  return Boolean(profile?.role?.trim() || profile?.summary?.trim() ||
    profile?.details?.positions?.some(item => item.title.trim()) || profile?.skills?.some(skill => skill.trim()));
}

function providerLabel(key) {
  if (key === "claudeCode") return "Anthropic (Claude Code)";
  if (key === "claude") return "Anthropic (Claude API)";
  return providerNames[key];
}

export function applicationLetter(ctx, details, telegram, includeCases) {
  const {tr, profile, aiPreferences} = ctx;
  const provider = configuredProviderOptions(aiPreferences)?.provider;
  const ready = hasProfessionalDetails(profile);
  const title = telegram ? tr("Сообщение с ИИ", "AI message") : tr("Сопроводительное письмо с ИИ", "AI cover letter");
  const description = telegram
    ? tr("Перед каждой отправкой резюме в Telegram ИИ напишет отдельное сообщение по вашему профилю и требованиям вакансии.",
      "Before each résumé is sent on Telegram, AI will write a new message based on your profile and the job requirements.")
    : tr("Если форма принимает резюме и в ней есть поле для письма, ИИ напишет отдельное письмо по вашему профилю и требованиям вакансии. Без поля для письма уйдёт только резюме с контактами.",
      "AI will write a new letter for each job based on your profile and the job requirements when the form accepts a résumé and has a cover letter field. Without that field, only your résumé and contact details are sent.");
  const section = element("fieldset");
  section.append(element("legend", title), element("p", description, "application-summary-note"));
  details.append(section);
  if (!ready) {
    section.append(element("p", tr("Добавьте в профиль должность, навыки или рассказ о себе.",
      "Add a role, skills or a summary to your profile."), "workspace-error"));
    // The website form already links to the profile when contact details are missing.
    if (telegram || ctx.contacts) section.append(button(tr("Открыть профиль", "Open profile"), ctx.openProfile));
  }
  if (!provider) {
    section.append(element("p", tr("Для автооткликов подключите ИИ.", "Connect AI to enable automatic submissions."), "workspace-error"),
      button(tr("Настроить ИИ", "Set up AI"), ctx.openSettings));
    return {ready: false};
  }

  const name = providerLabel(provider);
  const disclosure = tr(
    `${name} получит заголовок профиля, текст «Коротко о себе», желаемые должности и навыки, а также название вакансии, компанию, описание и требования.`,
    `${name} will receive your headline, About me text, desired roles and skills, plus the job title, company, description and requirements.`);
  const cases = element("input");
  cases.type = "checkbox";
  cases.checked = includeCases;
  const choice = element("label", null, "intake-choice");
  choice.append(cases, element("span", tr("Подбирать кейсы из опыта", "Match cases from Experience")));
  const shared = tr(
    `${name} получит до трёх подходящих кейсов. В каждый входят название, действие, результат и совпавшие навыки. Если совпадений нет, ИИ использует только профиль и вакансию.`,
    `${name} will receive up to three matching cases with their titles, actions, results and matching skills. If none match, AI will use only the profile and job posting.`);
  const usage = provider === "ollama"
    ? tr("Запросы выполняются локально на вашем компьютере.", "Requests run locally on your computer.")
    : tr("Каждый запрос расходует лимит провайдера и может быть платным.", "Each request counts toward your provider’s usage limit and may incur charges.");
  const failure = tr("Текст отправится автоматически. При ошибке генерации CareerAssist пропустит отклик.", "The text is sent automatically. If generation fails, CareerAssist will skip the application.");
  const notice = element("p", null, "workspace-error");
  notice.setAttribute("role", "status");
  const terms = [disclosure, usage, failure].join(" ");
  const explanation = element("p", shared, "application-summary-note");
  cases.onchange = () => { explanation.hidden = !cases.checked; };
  cases.onchange();
  section.append(choice, explanation,
    element("p", terms, "application-summary-note"), notice);
  return {
    provider, ready,
    get includeCases() { return cases.checked; },
    update(previous) {
      notice.textContent = previous && previous !== provider
        ? tr(`Провайдер изменился с ${providerLabel(previous)} на ${name}. Подтвердите новый выбор на следующем шаге.`,
          `The provider changed from ${providerLabel(previous)} to ${name}. Confirm the change in the next step.`) : "";
    },
    review(add) {
      add(title, description);
      add(tr("Данные для ИИ", "Data shared with AI"), terms);
      add(tr("Кейсы из опыта", "Experience cases"), cases.checked ? shared
        : tr("Кейсы не передаются.", "No cases will be shared."));
    },
  };
}
