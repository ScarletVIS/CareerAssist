import {setSelectOptions, setSelectValue, setSelectDisabled} from "./paged-select.mjs";

export function editCaseDetails(context, reflection, snapshot, id, lang) {
  const t = (ru, en) => lang === "en" ? en : ru;
  const saved = snapshot.caseDetails[id] ?? {};
  context.replaceChildren();
  reflection.replaceChildren();

  function field(parent, label, tag, key) {
    const wrapper = document.createElement("label");
    wrapper.textContent = label;
    const input = document.createElement(tag);
    if (tag === "textarea") input.rows = 2;
    input.value = saved[key] ?? "";
    wrapper.append(input);
    parent.append(wrapper);
    return input;
  }

  function choice(label, key, options) {
    const input = field(context, label, "select", key);
    setSelectOptions(input, [["", t("Не указано", "Unspecified")], ...options], {lang, label, value: saved[key] ?? ""});
    return input;
  }

  const workplace = choice(t("Место работы", "Workplace"), "workplaceId", snapshot.entries
    .filter(entry => entry.kind === "workplace")
    .map(entry => [entry.id, [entry.title, entry.company].filter(Boolean).join(" · ")]));
  const projects = snapshot.entries.filter(entry => entry.kind === "project");
  const project = choice(t("Проект", "Project"), "projectId", projects.map(entry => [entry.id, entry.title]));
  function syncWorkplace() {
    const selected = projects.find(entry => entry.id === Number(project.value));
    if (selected) setSelectValue(workplace, selected.workplaceId ?? "");
    setSelectDisabled(workplace, Boolean(selected));
  }
  project.onchange = syncWorkplace;
  syncWorkplace();

  const kind = choice(t("Тип кейса", "Case type"), "kind", [
    ["feature", t("Новая функция", "Feature")], ["refactoring", t("Рефакторинг", "Refactoring")],
    ["incident", t("Инцидент", "Incident")], ["other", t("Другое", "Other")]
  ]);
  const importance = choice(t("Значимость", "Importance"), "importance",
    [1, 2, 3, 4, 5].map(value => [value, "★".repeat(value)]));
  const problem = field(context, t("Проблема", "Problem"), "textarea", "problem");
  const mistake = field(reflection, t("Ошибка", "Mistake"), "textarea", "mistake");
  const lesson = field(reflection, t("Чему научились", "Lesson learned"), "textarea", "lesson");

  return () => ({
    workplaceId: project.value ? null : Number(workplace.value) || null,
    projectId: Number(project.value) || null,
    kind: kind.value, importance: Number(importance.value) || null,
    problem: problem.value, mistake: mistake.value, lesson: lesson.value,
  });
}
