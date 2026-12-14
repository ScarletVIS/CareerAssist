function element(tag, text) {
  const node = document.createElement(tag);
  if (text !== undefined) node.textContent = text;
  return node;
}

export function openImport({kind, lang, invoke, afterImport, notice}) {
  const t = (ru, en) => lang === "en" ? en : ru;
  const job = kind === "vacancy";
  const dialog = element("dialog");
  dialog.className = "import-review-dialog";
  const heading = element("h2", job ? t("Импорт вакансии", "Import vacancy") : t("Импорт опыта", "Import experience"));
  dialog.setAttribute("aria-labelledby", "import-heading");
  heading.id = "import-heading";
  const file = element("input");
  file.type = "file";
  file.accept = ".json,application/json";
  const fileLabel = element("label", job ? t("JSON вакансии jobAssist", "jobAssist vacancy JSON") : t("JSON графа опыта jobAssist", "jobAssist experience JSON"));
  fileLabel.append(file);
  const preview = element("section");
  preview.className = "import-file-preview";
  const error = element("p");
  error.className = "workspace-error";
  error.setAttribute("role", "alert");
  const actions = element("footer");
  const cancel = element("button", t("Отмена", "Cancel"));
  const apply = element("button", t("Добавить в коллекцию", "Add to collection"));
  apply.className = "primary";
  apply.disabled = true;
  actions.append(cancel, apply);
  const body = element("div");
  body.className = "import-dialog-content";
  body.append(fileLabel, preview);
  dialog.append(heading, body, error, actions);
  document.body.append(dialog);
  let draft, entries = [], saving = false, generation = 0;

  function showDraft(parsed) {
    draft = parsed;
    preview.replaceChildren();
    const cards = job ? parsed.vacancies : parsed.cases;
    preview.append(element("p", t("Карточек для импорта", "Cards to import") + " · " + cards.length));
    if (parsed.manual.length || parsed.unknownSkillIds.length) {
      preview.append(element("p", t("Проверьте условия из источника. В карточке сохраняются выбранные обязательные навыки.", "Review the source conditions. The card stores the required skills you select.")));
      const notes = element("ul");
      for (const req of parsed.manual) {
        const fields = [req.name || "#" + req.skillId];
        if (!req.required) fields.push(t("желательно", "preferred"));
        if (req.anyOf != null) fields.push(t("одно из группы ", "one of group ") + req.anyOf);
        if (req.years != null) fields.push(t("лет опыта от ", "minimum years: ") + req.years);
        notes.append(element("li", fields.join(" · ")));
      }
      for (const id of parsed.unknownSkillIds) notes.append(element("li", t("Навык без названия", "Unnamed skill") + " #" + id));
      preview.append(notes);
    }
    if (parsed.profileSkills.length) {
      preview.append(element("p", t("Будут добавлены навыки профиля", "Skills to add to your profile") + " — " + parsed.profileSkills.join(", ")));
    }
    entries = cards.map(card => {
      const article = element("article");
      const check = element("input");
      check.type = "checkbox";
      check.checked = true;
      const choose = element("label");
      choose.className = "intake-choice";
      choose.append(check, document.createTextNode(" " + card.title));
      const skillsLabel = element("label", t("Навыки, по одному на строку", "Skills, one per line"));
      const skills = element("textarea");
      skills.rows = 2;
      skills.value = card.skills.join("\n");
      skillsLabel.append(skills);
      article.append(choose);
      if (card.company || card.action) article.append(element("p", card.company || card.action));
      if (card.result) article.append(element("p", card.result));
      article.append(skillsLabel);
      preview.append(article);
      return {card, check, skills};
    });
    apply.disabled = !(cards.length || parsed.profileSkills.length);
  }

  file.onchange = async () => {
    const serial = ++generation;
    draft = null;
    apply.disabled = true;
    error.textContent = "";
    preview.replaceChildren();
    const selected = file.files[0];
    if (!selected) return;
    try {
      const parsed = await invoke("preview_import", {kind, json:await selected.text()});
      if (dialog.open && serial === generation) showDraft(parsed);
    } catch (cause) { if (serial === generation) error.textContent = String(cause); }
  };
  cancel.onclick = () => dialog.close();
  dialog.oncancel = event => { if (saving) event.preventDefault(); };
  dialog.onclose = () => dialog.remove();
  apply.onclick = async () => {
    if (!draft || saving) return;
    const selected = entries.filter(entry => entry.check.checked).map(({card,skills}) =>
      ({...card, skills:skills.value.split(/\r?\n/).map(s => s.trim()).filter(Boolean)}));
    if (selected.some(card => !card.skills.length)) {
      error.textContent = t("Укажите навык или снимите отметку с карточки.", "Add a skill or uncheck the card.");
      return;
    }
    saving = true;
    cancel.disabled = file.disabled = apply.disabled = true;
    let result;
    try {
      result = await invoke("apply_import", {draft:{...draft, vacancies:job ? selected : [], cases:job ? [] : selected}});
    } catch (cause) { error.textContent = String(cause); return; }
    finally {
      saving = false;
      cancel.disabled = file.disabled = apply.disabled = false;
    }
    dialog.close();
    try {
      await afterImport(result);
      notice(t("Добавлено карточек", "Cards added") + " · " + result.added + " / " + t("уже были", "already present") + " · " + result.existing);
    } catch (cause) { notice(t("Данные сохранены. Ошибка обновления", "Data saved. Refresh failed") + " — " + cause); }
  };
  dialog.showModal();
}
