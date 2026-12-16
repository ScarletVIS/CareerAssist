const copy = {
  ru: {
    title: "Подберите свой опыт под вакансию",
    intro: "CareerAssist сопоставит требования с вашими кейсами и покажет, о чём рассказать в отклике или на собеседовании.",
    demo: "Открыть пример отчёта",
    demoNote: "Вымышленные данные. Без аккаунта и ИИ.",
    sampleLabel: "Пример отчёта",
    sampleJob: "Аналитик данных",
    sampleCompany: "Орбита отчётов",
    sampleCoverage: "2 из 3 требований с примерами",
    steps: "Попробуйте на своих данных",
    progress: completed => `Выполнено ${completed} из 3`,
    caseTitle: "Добавьте кейс из опыта",
    caseDetail: "Вспомните одну задачу. Опишите, что вы сделали, какой получили результат и какие навыки применили.",
    addCase: "Добавить кейс",
    vacancyTitle: "Добавьте интересную вакансию",
    vacancyDetail: "Укажите должность и навыки из объявления. Если в кейсе есть такой же навык, используйте то же название.",
    addVacancy: "Добавить вакансию",
    pasteVacancy: "Из текста или ссылки",
    reportTitle: "Посмотрите соответствие",
    reportDetail: "Отчёт покажет, для каких требований уже есть примеры из вашего опыта.",
    reportWaiting: "Отчёт станет доступен после добавления вакансии.",
    reportWithoutCase: "Откройте отчёт, чтобы увидеть требования. После добавления кейса CareerAssist подберёт примеры из вашего опыта.",
    reportWithoutSkills: "Добавьте хотя бы один навык из требований вакансии, чтобы сопоставить его с вашим опытом.",
    addVacancySkills: "Указать навыки",
    openReport: "Открыть отчёт",
    done: "Готово",
    dismiss: "Перейти к вакансиям",
    finish: "Завершить знакомство",
    privacy: "Кейсы и вакансии сохраняются на этом устройстве.",
  },
  en: {
    title: "Find the experience that fits the job",
    intro: "CareerAssist matches job requirements to examples from your work, so you know what to highlight in your application or interview.",
    demo: "Open a sample report",
    demoNote: "Fictional data. No account or AI needed.",
    sampleLabel: "Sample report",
    sampleJob: "Data analyst",
    sampleCompany: "Report Orbit",
    sampleCoverage: "2 of 3 requirements have examples",
    steps: "Try it with your own data",
    progress: completed => `${completed} of 3 complete`,
    caseTitle: "Add an example from your work",
    caseDetail: "Pick one task. Describe what you did, the result you achieved, and the skills you used.",
    addCase: "Add a case",
    vacancyTitle: "Add a job you’re interested in",
    vacancyDetail: "Enter the job title and skills from the posting. If your case uses the same skill, give it the same name.",
    addVacancy: "Add a job",
    pasteVacancy: "From text or a link",
    reportTitle: "See how your experience matches",
    reportDetail: "The report shows which requirements you can back up with examples from your work.",
    reportWaiting: "Add a job to open its report.",
    reportWithoutCase: "Open the report to see the requirements. Add a case to see examples from your work alongside them.",
    reportWithoutSkills: "Add at least one skill from the job requirements to compare it with your experience.",
    addVacancySkills: "Add required skills",
    openReport: "Open report",
    done: "Done",
    dismiss: "Go to jobs",
    finish: "Finish getting started",
    privacy: "Your cases and jobs are saved on this device.",
  },
};

function node(tag, text, className) {
  const element = document.createElement(tag);
  if (text != null) element.textContent = text;
  if (className) element.className = className;
  return element;
}

function button(label, action, className) {
  const element = node("button", label, className);
  element.type = "button";
  element.onclick = action;
  return element;
}

function progressSegments(completed) {
  const track = node("span", null, "onboarding-segments");
  track.setAttribute("aria-hidden", "true");
  for (let index = 0; index < 3; index++) {
    const segment = node("span");
    if (index < completed) segment.className = "onboarding-segment-filled";
    track.append(segment);
  }
  return track;
}

function samplePreview(t) {
  const preview = node("div", null, "onboarding-preview");
  preview.setAttribute("aria-hidden", "true");
  const card = node("div", null, "onboarding-preview-card");
  const coverage = node("div", null, "onboarding-preview-coverage");
  coverage.append(progressSegments(2), node("span", t.sampleCoverage));
  card.append(
    node("p", t.sampleLabel, "onboarding-preview-label"),
    node("p", t.sampleJob, "onboarding-preview-job"),
    node("p", t.sampleCompany, "onboarding-preview-company"),
    coverage,
  );
  const skills = node("ul", null, "onboarding-preview-skills");
  for (const [name, matched] of [["SQL", true], ["Excel", true], ["Python", false]]) {
    const skill = node("li", name);
    if (matched) skill.className = "onboarding-preview-match";
    skills.append(skill);
  }
  card.append(skills);
  preview.append(card);
  return preview;
}

function checklistRow({title, detail, action, label, alternate, done, recommended = false}, number, t) {
  const row = node("li", null, "onboarding-step");
  const marker = node("span", done ? null : number, "onboarding-step-marker");
  marker.setAttribute("aria-hidden", "true");
  if (done) row.classList.add("onboarding-step-done");
  const description = node("div", null, "onboarding-step-description");
  description.append(node("h3", title), node("p", detail));
  row.append(marker, description);
  if (action) {
    if (done) description.append(node("span", t.done, "onboarding-visually-hidden"));
    const actions = node("div", null, "onboarding-step-actions");
    actions.append(button(label, action, recommended ? "primary" : null));
    if (alternate) actions.append(button(t.pasteVacancy, alternate, "onboarding-paste-action"));
    row.append(actions);
  } else if (done) {
    row.append(node("p", t.done, "onboarding-step-status"));
  }
  return row;
}

export function renderOnboarding({content, lang, hasCase, hasVacancy, reportViewed,
  onDemo, onAddCase, onAddVacancy, onPasteVacancy, onAddVacancySkills, onReport, onDismiss, searchOffer}) {
  const t = lang === "en" ? copy.en : copy.ru;
  const reportDone = hasCase && hasVacancy && !onAddVacancySkills && reportViewed;
  const completed = [hasCase, hasVacancy, reportDone].filter(Boolean).length;
  const guide = node("div", null, "onboarding-guide");
  const hero = node("header", null, "onboarding-hero");
  const heroCopy = node("div", null, "onboarding-hero-copy");
  const heading = node("h1", t.title);
  heading.tabIndex = -1;
  const demo = button(t.demo, onDemo, "onboarding-demo-button");
  const arrow = node("span", "→");
  arrow.setAttribute("aria-hidden", "true");
  demo.append(arrow);
  const demoNote = node("p", t.demoNote, "onboarding-demo-note");
  demoNote.id = "onboarding-demo-note";
  demo.setAttribute("aria-describedby", demoNote.id);
  const heroActions = node("div", null, "onboarding-hero-actions");
  heroActions.append(demo);
  if (completed < 3) heroActions.append(button(t.dismiss, onDismiss, "onboarding-dismiss"));
  heroCopy.append(heading, node("p", t.intro, "onboarding-intro"), heroActions, demoNote);
  hero.append(heroCopy, samplePreview(t));

  const steps = node("section", null, "onboarding-checklist");
  const stepsHeader = node("div", null, "onboarding-checklist-header");
  const stepTitle = node("h2", t.steps);
  stepTitle.id = "onboarding-checklist-title";
  steps.setAttribute("aria-labelledby", stepTitle.id);
  const progress = node("div", null, "onboarding-progress");
  progress.setAttribute("role", "progressbar");
  progress.setAttribute("aria-label", t.steps);
  progress.setAttribute("aria-valuemin", "0");
  progress.setAttribute("aria-valuemax", "3");
  progress.setAttribute("aria-valuenow", String(completed));
  progress.setAttribute("aria-valuetext", t.progress(completed));
  progress.append(progressSegments(completed), node("span", t.progress(completed)));
  stepsHeader.append(stepTitle, progress);
  const list = node("ol", null, "onboarding-steps");
  list.setAttribute("role", "list");
  let reportDetail = t.reportWaiting;
  if (hasVacancy) {
    if (onAddVacancySkills) reportDetail = t.reportWithoutSkills;
    else reportDetail = hasCase ? t.reportDetail : t.reportWithoutCase;
  }
  const items = [
    {title: t.caseTitle, detail: t.caseDetail, action: hasCase ? null : onAddCase,
      label: t.addCase, done: hasCase, recommended: !hasCase},
    {title: t.vacancyTitle, detail: t.vacancyDetail, action: hasVacancy ? null : onAddVacancy,
      label: t.addVacancy, done: hasVacancy, alternate: onPasteVacancy, recommended: hasCase && !hasVacancy},
    {title: t.reportTitle, detail: reportDetail, action: hasVacancy ? onAddVacancySkills ?? onReport : null,
      label: onAddVacancySkills ? t.addVacancySkills : t.openReport, done: reportDone, recommended: hasCase && !reportDone},
  ];
  items.forEach((item, index) => list.append(checklistRow(item, index + 1, t)));
  steps.append(stepsHeader, list);

  const end = node("div", null, "onboarding-end");
  end.append(node("p", t.privacy));
  if (completed === items.length) end.append(button(t.finish, onDismiss, "primary"));
  guide.append(hero);
  if (searchOffer) guide.append(searchOffer);
  guide.append(steps, end);
  content.append(guide);
  return heading;
}
