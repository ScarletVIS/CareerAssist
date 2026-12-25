import {button, element, field} from "./application-fields.mjs";
import {skillPages, skillWindow} from "./skill-picker.mjs";

function phrases(text) {
  const unique = new Map();
  for (const value of text.split(/[,;\n]/u)) {
    const phrase = value.trim().replace(/\s+/gu, " ");
    if (phrase && !unique.has(phrase.toLowerCase())) unique.set(phrase.toLowerCase(), phrase);
  }
  return [...unique.values()];
}

function validate(input, items, tr) {
  const valid = items.length <= 50 && items.every(item => [...item].length <= 100);
  input.setCustomValidity?.(valid ? "" : tr("Укажите до 50 фраз по 100 символов.",
    "Enter up to 50 phrases of up to 100 characters each."));
  return valid;
}

let nextId = 0;

function requiredSkills(row, label, tr, invoke, saved) {
  const editor = element("div", null, "apply-skill-editor");
  const input = field(editor, label, "input", {
    type: "text", autocomplete: "off", value: "", placeholder: tr("Введите навык", "Enter a skill"),
  });
  const options = element("div", null, "paged-select-popup");
  options.id = "apply-skills-" + ++nextId;
  options.setAttribute("role", "listbox");
  options.setAttribute("aria-label", tr("Навыки из профиля", "Profile skills"));
  input.setAttribute("role", "combobox");
  input.setAttribute("aria-autocomplete", "list");
  input.setAttribute("aria-controls", options.id);
  editor.append(options);
  const tags = element("div", null, "apply-skill-tags");
  tags.setAttribute("role", "group");
  tags.setAttribute("aria-label", label);
  tags.setAttribute("aria-live", "polite");
  row.append(editor, tags);

  const failure = element("small", "", "workspace-error");
  failure.setAttribute("role", "status");
  editor.append(failure);
  let catalog;
  let selected = phrases(saved.join(","));
  let active = -1;
  let matches = [], list;
  const rowHeight = 36;

  function values(text = input.value) {
    return phrases([...selected, text].join(","));
  }

  function close() {
    catalog = null;
    failure.textContent = "";
    options.hidden = true;
    options.replaceChildren();
    matches = [];
    list = null;
    active = -1;
    input.setAttribute("aria-expanded", "false");
    input.removeAttribute("aria-activedescendant");
  }

  function renderTags() {
    tags.hidden = !selected.length;
    tags.replaceChildren(...selected.map(skill => {
      const remove = button(skill + " ×", () => {
        selected = selected.filter(value => value !== skill);
        renderTags();
        input.focus();
      });
      remove.className = "tag";
      remove.setAttribute("aria-label", tr("Удалить навык ", "Remove skill ") + skill);
      return remove;
    }));
    validate(input, values(), tr);
  }

  function commit(text) {
    const next = values(text);
    if (!validate(input, next, tr)) {
      input.reportValidity();
      return;
    }
    selected = next;
    input.value = "";
    close();
    renderTags();
    input.focus();
  }

  function highlight(index) {
    list.at(active)?.setAttribute("aria-selected", "false");
    active = index;
    const option = list.reveal(matches, index);
    option.setAttribute("aria-selected", "true");
    input.setAttribute("aria-activedescendant", option.id);
  }

  async function more() {
    const page = catalog;
    if (!page?.more) return;
    try {
      await page.load();
      if (page !== catalog) return;
      failure.textContent = "";
      list?.draw(matches);
      return true;
    } catch {
      if (page === catalog) failure.textContent = tr("Не удалось загрузить подсказки. Нажмите ↓ для повтора.",
        "Suggestions unavailable. Press ↓ to retry.");
      return false;
    }
  }

  async function suggest() {
    close();
    const query = input.value.trim().replace(/\s+/gu, " ").toLowerCase();
    if (!query || /[,;\n]/u.test(query) || selected.length >= 50) return;
    if (!invoke || selected.some(skill => skill.toLowerCase() === query)) return;
    const page = catalog = skillPages(invoke, query, selected, true);
    matches = page.items;
    if (!await more() || page !== catalog || !matches.length) return;
    list = skillWindow(options, 1, rowHeight, (skill, index) => {
      const option = element("div", skill, "paged-select-option");
      option.id = options.id + "-" + index;
      option.setAttribute("role", "option");
      option.setAttribute("aria-selected", String(active === index));
      option.setAttribute("aria-posinset", String(index + 1));
      option.setAttribute("aria-setsize", page.more ? "-1" : String(matches.length));
      option.onclick = () => commit(skill);
      return option;
    });
    options.hidden = false;
    options.scrollTop = 0;
    const bounds = editor.getBoundingClientRect?.();
    if (bounds) {
      const below = window.innerHeight - bounds.bottom;
      const above = below < Math.min(280, matches.length * rowHeight) + 6 && bounds.top > below;
      editor.classList.toggle("paged-select-above", above);
      options.style.maxHeight = Math.min(280, (above ? bounds.top : below) - 12) + "px";
    }
    input.setAttribute("aria-expanded", "true");
    highlight(0);
  }

  options.onmousedown = event => event.preventDefault();
  options.onscroll = () => {
    if (options.hidden) return;
    const top = active * rowHeight;
    if (top + rowHeight <= options.scrollTop || top >= options.scrollTop + options.clientHeight) {
      highlight(Math.min(matches.length - 1, Math.ceil(options.scrollTop / rowHeight)));
    } else list.draw(matches);
    if (options.scrollHeight - options.scrollTop - options.clientHeight < rowHeight * 3) return more();
  };
  input.onblur = close;
  input.oninput = () => {
    validate(input, values(), tr);
    return suggest();
  };
  input.onkeydown = async event => {
    if (event.isComposing) return;
    if (event.key === "Enter") {
      event.preventDefault();
      commit(matches[active] ?? input.value);
    } else if (event.key === "Escape" && catalog) {
      event.preventDefault();
      event.stopPropagation();
      close();
    } else if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      if (options.hidden) return suggest();
      if (event.key === "ArrowDown" && active === matches.length - 1 && catalog.more && !await more()) return;
      const count = matches.length;
      highlight((active + (event.key === "ArrowDown" ? 1 : -1) + count) % count);
    } else if (!options.hidden && ["Home", "End", "PageDown", "PageUp"].includes(event.key)) {
      event.preventDefault();
      const page = Math.max(1, Math.floor(options.clientHeight / rowHeight));
      const target = event.key === "Home" ? 0 : event.key === "End" ? matches.length - 1
        : active + (event.key === "PageDown" ? page : -page);
      highlight(Math.max(0, Math.min(matches.length - 1, target)));
      if (target >= matches.length - 1) return more();
    }
  };
  close();
  renderTags();
  return values;
}

export function applicationCriteria({tr, invoke}, form, filters = {}, intervalMinutes = 0) {
  const group = element("fieldset", null, "apply-criteria");
  group.append(element("legend", tr("Отбор и периодичность", "Filters and timing")));
  const matchLabel = tr("Минимальное совпадение, %", "Minimum skill match, %");
  const skillsLabel = tr("Обязательные навыки", "Required skills");
  const excludeLabel = tr("Исключить слова и фразы", "Exclude words and phrases");
  const row = element("div", null, "apply-criteria-fields");
  const numbers = element("div", null, "apply-criteria-numbers");
  const minimum = field(numbers, matchLabel, "input", {
    type: "number", min: "0", max: "100", step: "1", required: true, value: String(filters.minMatch ?? 0),
  });
  const interval = field(numbers, tr("Интервал откликов, мин", "Time between applications, min"), "input", {
    type: "number", min: "0", max: "10080", step: "1", required: true, value: String(intervalMinutes),
  });
  row.append(numbers);
  const skills = requiredSkills(row, skillsLabel, tr, invoke, filters.keySkills ?? []);
  const exclude = field(row, excludeLabel, "input", {
    type: "text", placeholder: tr("Стажировка, офис", "Internship, on-site"), value: (filters.exclude ?? []).join(", "),
  });
  exclude.oninput = () => validate(exclude, phrases(exclude.value), tr);
  exclude.oninput();
  const hint = element("p", tr("Enter добавляет навык. Исключения разделяйте запятыми.",
    "Enter adds a skill. Separate exclusions with commas."), "application-summary-note");
  const help = element("details", null, "apply-criteria-help");
  help.append(
    element("summary", tr("Как работают фильтры и интервал", "How filters and timing work")),
    element("p", tr(
      "Интервал задаёт минимальную паузу между отправками по этому правилу. При 0 отклики идут без дополнительной паузы.",
      "This is the minimum time between applications under this rule. Set it to 0 for no extra delay."
    ), "application-summary-note"),
    element("p", tr(
      "Вакансия должна содержать все обязательные навыки. Одного совпадения с исключением достаточно, чтобы пропустить вакансию.",
      "The job must mention all required skills. A single excluded word or phrase skips the job."
    ), "application-summary-note"),
    element("p", tr(
      "Процент показывает, какую долю навыков вакансии подтверждают ваш профиль и опыт. Порог 0% отключает эту проверку.",
      "The percentage shows how many of the job’s skills your profile and experience cover. Set the minimum to 0% to skip this check."
    ), "application-summary-note"),
    element("p", tr(
      "Если списка навыков нет, ищем в тексте навыки из коллекции и обязательные навыки. Если ничего не нашли, при пороге выше 0% пропускаем вакансию.",
      "If the job has no skills list, we look for skills from your collection and required skills in the text. If none are found, any minimum above 0% skips the job."
    ), "application-summary-note"),
  );
  group.append(row, hint, help);
  form.append(group);
  return {
    get intervalMinutes() { return Number(interval.value); },
    values: () => ({minMatch: Number(minimum.value), keySkills: skills(), exclude: phrases(exclude.value)}),
  };
}
