import {button, element, field} from "./application-fields.mjs";

function phrases(text) {
  const unique = new Map();
  for (const value of text.split(/[,;\n]/u)) {
    const phrase = value.trim().replace(/\s+/gu, " ");
    if (phrase) unique.set(phrase.toLowerCase(), phrase);
  }
  return [...unique.values()];
}

export function applicationCriteria({tr, profile}, form, filters = {}) {
  const group = element("fieldset", null, "apply-criteria");
  group.append(element("legend", tr("Фильтры вакансий", "Job filters")));
  const matchLabel = tr("Минимальное совпадение, %", "Minimum skill match, %");
  const skillsLabel = tr("Обязательные навыки", "Required skills");
  const excludeLabel = tr("Исключить слова и фразы", "Exclude words and phrases");
  const row = element("div", null, "apply-criteria-fields");
  const minimum = field(row, matchLabel, "input", {
    type: "number", min: "0", max: "100", step: "1", required: true, value: String(filters.minMatch ?? 0),
  });
  const skills = field(row, skillsLabel, "input", {
    type: "text", placeholder: "PHP, Laravel", value: (filters.keySkills ?? []).join(", "),
  });
  const exclude = field(row, excludeLabel, "input", {
    type: "text", placeholder: tr("Стажировка, офис", "Internship, on-site"), value: (filters.exclude ?? []).join(", "),
  });
  group.append(row, element("p", tr(
    "Укажите фразы через запятую. Нужны все обязательные навыки. Для пропуска достаточно одного исключения.",
    "Separate phrases with commas. All required skills must match. Any excluded phrase skips the job."
  ), "application-summary-note"));
  const suggestions = element("div", null, "apply-skill-options");
  const choices = (profile?.skills ?? []).filter(skill => !/[,;\n]/u.test(skill)).map(skill => {
    const toggle = button(skill, () => {
      const current = phrases(skills.value);
      const next = current.filter(s => s.toLowerCase() !== skill.toLowerCase());
      if (next.length === current.length) next.push(skill);
      skills.value = next.join(", ");
      update();
    });
    suggestions.append(toggle);
    return toggle;
  });
  function update() {
    const selected = new Set(phrases(skills.value).map(s => s.toLowerCase()));
    for (const choice of choices) choice.setAttribute("aria-pressed", String(selected.has(choice.textContent.toLowerCase())));
    for (const input of [skills, exclude]) {
      const items = phrases(input.value);
      input.setCustomValidity?.(items.length > 50 || items.some(item => [...item].length > 100)
        ? tr("Укажите до 50 фраз по 100 символов.", "Enter up to 50 phrases of up to 100 characters each.") : "");
    }
  }
  skills.oninput = exclude.oninput = update;
  update();
  if (choices.length) {
    suggestions.setAttribute("role", "group");
    suggestions.setAttribute("aria-label", tr("Добавить навыки из профиля", "Add skills from your profile"));
    group.append(suggestions);
  }
  group.append(element("p", tr(
    "Процент показывает, какую долю навыков вакансии покрывают профиль и опыт. Без списка требований учитываем только навыки из коллекции и обязательные навыки, найденные в тексте. Если ничего не найдено, при пороге выше 0% пропускаем вакансию.",
    "The percentage measures how many job skills your profile and experience cover. Without a skills list, only skills from your collection and required skills found in the text count. If none are found, any minimum above 0% skips the job."
  ), "application-summary-note"));
  form.append(group);
  return {
    values: () => ({minMatch: Number(minimum.value), keySkills: phrases(skills.value), exclude: phrases(exclude.value)}),
    review(item, add) {
      add(matchLabel, item.minMatch ? item.minMatch + "%" : tr("Без порога", "No minimum"));
      if (item.keySkills.length) add(skillsLabel, item.keySkills.join(", "));
      if (item.exclude.length) add(excludeLabel, item.exclude.join(", "));
    },
  };
}
