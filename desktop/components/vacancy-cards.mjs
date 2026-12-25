import {nameLink} from "./vacancy-navigation.mjs";
import {linkedInPostingUrl, linkedInViewer} from "./linkedin-view.mjs";
import {appendHimalayasLink} from "./himalayas-view.mjs";
import {directoryIcon} from "./directory-icon.mjs";
import {publicationHistory} from "./publication-history.mjs";
import {readingButton} from "./document-reading.mjs";
import {vacancySourceLine, vacancyText} from "./vacancy-links.mjs";
import {text} from "../i18n.mjs";
import {formatEmploymentType, formatPayBasis, formatRemoteScope, formatVacancyPay, formatWorkArrangement,
  formatWorkLocation, vacancyRequirementFacts} from "./fit.mjs";

const skillLimit = 10;
const sources = [
  {key:"telegram", label:"Telegram", icon:"telegram", domains:["t.me", "telegram.me", "telegram.org"]},
  {key:"hh", label:"hh.ru", icon:"hh", domains:["hh.ru"]},
  {key:"linkedin", label:"LinkedIn", icon:"linkedin", domains:["linkedin.com"]},
  {key:"geekjob", label:"GeekJob", icon:"geekjob", domains:["geekjob.ru"]},
  {key:"getmatch", label:"getmatch", icon:"getmatch", domains:["getmatch.ru"]},
  {key:"talanto", label:"Talanto", icon:"talanto", domains:["talanto.work"]},
  {key:"himalayas", label:"Himalayas", icon:"himalayas", domains:["himalayas.app"]},
  {key:"greenhouse", label:"Greenhouse", icon:"web", domains:["boards.greenhouse.io", "job-boards.greenhouse.io"]},
  {key:"lever", label:"Lever", icon:"web", domains:["jobs.lever.co", "jobs.eu.lever.co"]},
  {key:"ashby", label:"Ashby", icon:"web", domains:["jobs.ashbyhq.com"]},
];
const sourceMarks = {hh:"hh", linkedin:"in", geekjob:"GJ", getmatch:"‹/›", talanto:"T", catalog:"JA", manual:"✎", intake:"▤", web:"↗"};

function node(tag, content, className) {
  const element = document.createElement(tag);
  if (content != null) element.textContent = content;
  if (className) element.className = className;
  return element;
}

export function createVacancyRemoval({item, lang, invoke, onDeleted}) {
  const t = key => text(lang, key);
  const dialog = node("dialog", null, "vacancy-delete-dialog");
  const heading = node("h2", t("deleteVacancyQuestion"));
  heading.id = "delete-vacancy-heading";
  dialog.setAttribute("aria-labelledby", heading.id);
  const warning = node("p", t("deleteVacancyWarning"));
  warning.id = "delete-vacancy-warning";
  dialog.setAttribute("aria-describedby", warning.id);
  const error = node("p", "", "workspace-error");
  error.setAttribute("role", "alert");
  const trigger = node("button", t("deleteVacancy"), "vacancy-delete");
  const cancel = node("button", t("cancel"));
  const confirm = node("button", t("deleteVacancy"), "vacancy-delete");
  trigger.type = cancel.type = confirm.type = "button";
  trigger.onclick = () => {
    error.textContent = "";
    dialog.showModal();
    cancel.focus();
  };
  cancel.onclick = () => dialog.close();
  dialog.oncancel = event => { if (confirm.disabled) event.preventDefault(); };
  confirm.onclick = async () => {
    if (confirm.disabled || !dialog.open) return;
    confirm.disabled = cancel.disabled = true;
    error.textContent = "";
    try {
      await invoke("delete_vacancy", {id: item.id});
    } catch (cause) {
      error.textContent = String(cause);
      return;
    } finally {
      confirm.disabled = cancel.disabled = false;
    }
    dialog.close();
    onDeleted();
  };
  const actions = node("footer");
  actions.append(cancel, confirm);
  dialog.append(heading, node("p", item.title), warning, error, actions);
  return {trigger, dialog};
}

function fact(label, value, unknown, className) {
  const row = node("div", null, className);
  const detail = node("dd", value || unknown, value ? "" : "vacancy-muted");
  if (value) detail.title = value;
  row.append(node("dt", label), detail);
  return row;
}

function sourceName(item, t) {
  if (item.source) return item.source;
  if (item.sourceKind === "intake") return t("vacancyIntake");
  if (item.sourceKind === "catalog") return t("catalog");
  if (item.sourceKind === "manual") return t("vacancyManual");
  return "";
}

export function vacancySource(item, lang) {
  const domain = item.source?.trim().toLowerCase().replace(/^www\./, "") ?? "";
  const known = sources.find(({domains}) => domains.some(host => domain === host || domain.endsWith(`.${host}`)));
  if (known) return {key:known.key, label:known.label, icon:known.icon};
  if (item.sourceKind === "catalog") return {key:"catalog", label:text(lang, "catalog"), icon:"catalog"};
  if (domain) return {key:`web:${domain}`, label:domain, icon:"web"};
  if (item.sourceKind === "intake") return {key:"intake", label:text(lang, "vacancyIntake"), icon:"intake"};
  return {key:"manual", label:text(lang, "vacancyManual"), icon:"manual"};
}

export function vacancySkillKey(name) {
  return name.trim().replace(/\s+/gu, " ").normalize("NFKC").toLowerCase();
}

export function sourceBadge(item, lang, {iconOnly = false} = {}) {
  return badgeFor(vacancySource(item, lang), iconOnly);
}

export function providerIcon(provider) {
  return badgeFor(sources.find(source => source.key === provider) ?? {label: provider, icon: "web"}, true);
}

function badgeFor({label, icon}, iconOnly) {
  const badge = node("span", null, "vacancy-source-badge");
  const mark = node("span", sourceMarks[icon], "vacancy-source-mark");
  if (icon === "himalayas") mark.append(directoryIcon(icon));
  mark.setAttribute("aria-hidden", "true");
  mark.setAttribute("data-source-icon", icon);
  badge.title = label;
  badge.append(mark);
  if (!iconOnly) badge.append(node("span", label));
  return badge;
}

function skillsSection(item, t) {
  const section = node("div", null, "vacancy-skills");
  const label = node("h2", t("requiredSkills"));
  const heading = node("div", null, "vacancy-skills-heading");
  heading.append(label);
  if (item.requiredSkills) {
    const coverage = `${item.coveredSkills}/${item.requiredSkills}`;
    heading.append(node("span", `${t("vacancyCovered")} ${coverage}`));
  }
  section.append(heading);
  if (!item.skills.length) {
    section.append(node("p", t("vacancyNoSkills"), "vacancy-muted"));
    return section;
  }
  const skills = node("ul", null, "vacancy-skill-list");
  for (const name of item.skills) {
    const skill = node("li", name, "tag");
    skill.title = name;
    skills.append(skill);
  }
  section.append(skills);
  return section;
}

export function appliedBadge(lang) {
  const label = text(lang, "vacancyApplied");
  const badge = node("span", label, "vacancy-applied");
  badge.setAttribute("role", "status");
  badge.setAttribute("aria-label", label);
  return badge;
}

function vacancyIdentity(item, lang, open, openCompany) {
  const t = key => text(lang, key);
  const title = node(open ? "h2" : "h1", open ? null : item.title);
  title.id = `vacancy-title-${item.id}`;
  if (open) {
    const button = node("button", item.title, "vacancy-open");
    button.id = `vacancy-open-${item.id}`;
    button.type = "button";
    button.onclick = () => open(item.id);
    button.title = item.title;
    title.append(button);
  } else title.tabIndex = -1;

  const identity = node("div", null, "vacancy-identity");
  identity.append(title);
  if (item.company || !open) {
    const company = node("p", item.company || t("vacancyNoCompany"));
    if (item.company?.trim() && openCompany) {
      company.replaceChildren(nameLink(item.company, () => openCompany(item.company)));
    }
    if (item.company) company.title = item.company;
    identity.append(company);
  }
  if (item.applied) identity.append(appliedBadge(lang));
  return {identity, title};
}

export function vacancyHeading(item, lang, openCompany) {
  return vacancyIdentity(item, lang, null, openCompany).identity;
}

function vacancyScore(item, t) {
  const score = node("div", null, "vacancy-score");
  score.append(node("span", t("vacancyFit")), node("strong", item.score == null ? "—" : `${item.score}/100`));
  if (item.score == null) {
    score.classList.add("vacancy-score-empty");
    score.title = t("vacancyNoFit");
    score.setAttribute("aria-label", `${t("vacancyFit")}. ${score.title}`);
  }
  return score;
}

export function vacancyFacts(item, t, lang) {
  const facts = node("dl", null, "vacancy-facts");
  const unknown = t("vacancyUnspecified");
  const pay = formatVacancyPay(item, lang);
  const basis = formatPayBasis(item.salaryNet, lang, item.salaryBasisUnknown);
  const payLabel = pay ? `${t("vacancyPay")} · ${basis}` : t("vacancyPay");
  facts.append(
    fact(t("vacancyRegion"), item.location, unknown),
    fact(t("vacancyFormat"), formatWorkArrangement(item.workFormat, lang), unknown),
    fact(t("vacancyEmployment"), formatEmploymentType(item.employmentType, lang), unknown),
    fact(payLabel, pay, unknown, "vacancy-pay"),
    fact(t("vacancySource"), sourceName(item, t), unknown)
  );
  const scope = formatRemoteScope(item.remoteScope, lang);
  if (scope) facts.append(fact(t("vacancyRemoteScope"), scope, unknown));
  if (item.requirements) {
    for (const [label, value] of vacancyRequirementFacts(item.requirements, lang)) facts.append(fact(label, value, unknown));
  }
  return facts;
}

function previewSkills(item, {lang, onSkill, selectedSkill}) {
  const skills = node("ul", null, "vacancy-preview-skills");
  skills.setAttribute("aria-label", text(lang, "requiredSkills"));
  const matchedSkills = new Set(item.matchedSkills);
  const visible = item.skills.slice(0, skillLimit);
  const selected = selectedSkill && item.skills.find(name => vacancySkillKey(name) === selectedSkill);
  if (selected && !visible.includes(selected)) visible[skillLimit - 1] = selected;
  for (const name of visible) {
    const skill = node("li");
    const chip = node(onSkill ? "button" : "span", null, "vacancy-skill-chip");
    const matched = matchedSkills.has(name);
    chip.title = name;
    if (matched) {
      chip.setAttribute("data-matched", "");
      chip.setAttribute("aria-label", `${name}, ${lang === "en" ? "in profile or experience" : "есть в профиле или опыте"}`);
      const check = node("span", "✓");
      check.setAttribute("aria-hidden", "true");
      chip.append(check);
    }
    chip.append(node("span", name));
    if (onSkill) {
      chip.id = `vacancy-skill-${item.id}-${encodeURIComponent(name)}`;
      chip.type = "button";
      chip.onclick = () => onSkill(name);
      chip.setAttribute("data-skill", name);
      chip.setAttribute("aria-pressed", String(selectedSkill === vacancySkillKey(name)));
    }
    skill.append(chip);
    skills.append(skill);
  }
  const extra = item.skills.length - skillLimit;
  if (extra > 0) {
    const remaining = node("li", `+${extra}`, "vacancy-extra-skills");
    remaining.title = `${text(lang, "vacancyMoreSkills")} ${extra}`;
    remaining.setAttribute("aria-label", remaining.title);
    skills.append(remaining);
  }
  return skills;
}

function previewScore(item, t, includeLabel) {
  if (item.score == null) {
    const missing = node("span", "—", "vacancy-muted");
    missing.setAttribute("aria-label", t("vacancyNoFit"));
    return missing;
  }
  const score = node("span", null, "vacancy-preview-score");
  if (includeLabel) score.append(node("small", t("vacancyFit")));
  const progress = node("meter", null, "vacancy-score-meter");
  progress.min = 0;
  progress.max = 100;
  progress.value = item.score;
  progress.setAttribute("aria-hidden", "true");
  score.append(progress, node("strong", `${item.score}/100`));
  return score;
}

function previewPay(item, lang) {
  const [amount, period] = formatVacancyPay(item, lang).split(" / ");
  const pay = node("span", amount || "—", amount ? "vacancy-preview-pay" : "vacancy-muted");
  if (period) pay.append(node("small", ` / ${period}`));
  if (amount) pay.title = formatPayBasis(item.salaryNet, lang, item.salaryBasisUnknown);
  else pay.setAttribute("aria-label", text(lang, "vacancyUnspecified"));
  return pay;
}

function previewWorkLocation(item, lang) {
  return item.workLocation && item.workLocation !== "unknown" ? formatWorkLocation(item.workLocation, lang) : "";
}

export function vacancyCards(items, options) {
  const {lang, open} = options;
  const t = key => text(lang, key);
  const grid = node("div", null, "vacancy-grid");
  for (const item of items) {
    const card = node("article", null, "vacancy-card vacancy-card-preview");
    const {identity, title} = vacancyIdentity(item, lang, open, options.openCompany);
    card.setAttribute("aria-labelledby", title.id);
    card.append(identity);
    if (item.salaryMin != null || item.salary != null) card.append(previewPay(item, lang));
    const terms = [formatWorkArrangement(item.workFormat, lang), item.location,
      formatEmploymentType(item.employmentType, lang), previewWorkLocation(item, lang)].filter(Boolean);
    if (terms.length) {
      const detail = node("div", null, "vacancy-preview-terms");
      detail.append(...terms.map(value => node("span", value)));
      card.append(detail);
    }
    if (item.skills.length) card.append(previewSkills(item, options));
    if (item.description) card.append(node("p", item.description, "vacancy-description"));
    const footer = node("div", null, "vacancy-preview-footer");
    footer.append(sourceBadge(item, lang));
    if (item.score != null) footer.append(previewScore(item, t, true));
    card.append(footer);
    grid.append(card);
  }
  return grid;
}

export function vacancyList(items, options) {
  const {lang, open} = options;
  const t = key => text(lang, key);
  const titleLabel = lang === "en" ? "Role and skills" : "Должность и навыки";
  const columns = [titleLabel, t("vacancySource"), t("vacancyFormat"), t("vacancyPay"), t("vacancyFit")];
  const wrapper = node("div", null, "vacancy-list-wrapper");
  const table = node("table", null, "vacancy-list");
  table.setAttribute("role", "table");
  table.setAttribute("aria-label", t("vacancies"));
  const head = node("thead");
  const headers = node("tr");
  for (const label of columns) {
    const column = node("th", label);
    column.scope = "col";
    headers.append(column);
  }
  head.append(headers);
  const body = node("tbody");
  body.setAttribute("role", "rowgroup");
  for (const item of items) {
    const row = node("tr");
    row.setAttribute("role", "row");
    const {identity} = vacancyIdentity(item, lang, open, options.openCompany);
    const summary = node("td");
    summary.setAttribute("role", "cell");
    summary.append(identity);
    if (item.skills.length) summary.append(previewSkills(item, options));
    row.append(summary);
    const terms = node("div", null, "vacancy-list-terms");
    const arrangement = formatWorkArrangement(item.workFormat, lang);
    const employment = formatEmploymentType(item.employmentType, lang);
    const eligibility = previewWorkLocation(item, lang);
    if (arrangement) terms.append(node("span", arrangement));
    if (item.location) terms.append(node("small", item.location));
    if (employment) terms.append(node("small", employment));
    if (eligibility) terms.append(node("small", eligibility));
    if (!terms.children.length) terms.append(node("span", "—", "vacancy-muted"));
    const values = [sourceBadge(item, lang), terms, previewPay(item, lang), previewScore(item, t, false)];
    for (const [index, value] of values.entries()) {
      const cell = node("td");
      cell.setAttribute("role", "cell");
      if (index !== 0) cell.append(node("small", columns[index + 1], "vacancy-list-mobile-label"));
      cell.append(value);
      row.append(cell);
    }
    body.append(row);
  }
  table.append(head, body);
  wrapper.append(table);
  return wrapper;
}

export function vacancyDetail(item, sources, lang, analysisPanel, invoke) {
  const t = key => text(lang, key);
  function descriptionBlock(label, body, kind = "vacancy", source) {
    const section = node("section", null, "vacancy-full-description");
    const renderText = kind === "vacancy" ? (tag, text) => vacancyText(tag, text, {invoke, lang}) : node;
    const heading = node("div", null, "vacancy-card-top");
    heading.append(node("h2", label));
    if (body?.trim()) {
      heading.append(readingButton(() => body, {kind, lang, renderText,
        footer: source?.url ? () => vacancySourceLine(source, {invoke, lang}) : null,
        title: [label, item.title].filter(Boolean).join(" · ")}));
    }
    section.append(heading);
    if (body) section.append(renderText("p", body));
    if (source?.url || source?.site) section.append(vacancySourceLine(source, {invoke, lang}));
    return section;
  }
  const card = node("article", null, "vacancy-card vacancy-card-full");
  card.setAttribute("aria-labelledby", `vacancy-title-${item.id}`);
  const layout = node("div", null, "vacancy-detail-layout");
  const narrative = node("div", null, "vacancy-narrative");
  const terms = node("section", null, "vacancy-terms");
  const heading = node("div", null, "vacancy-card-top");
  heading.append(node("h2", t("vacancyTerms")), vacancyScore(item, t));
  terms.append(heading, vacancyFacts(item, t, lang), skillsSection(item, t));
  if (item.publicationHistory) terms.append(publicationHistory(item.publicationHistory, lang));
  layout.append(narrative, terms);
  card.append(layout);
  if (!item.customDescription && !sources.some(source => source.description)) {
    const description = node("section", null, "vacancy-full-description");
    description.append(node("h2", t("vacancyDescription")), node("p", t("vacancyNoDescription"), "vacancy-muted"));
    narrative.append(description);
  }
  if (item.customDescription) {
    narrative.append(descriptionBlock(t("vacancyDescription"), item.customDescription));
  }
  if (analysisPanel) narrative.append(analysisPanel);
  for (const source of sources) {
    if (source.analysis && !analysisPanel) {
      narrative.append(descriptionBlock(t("vacancyAnalysis"), source.analysis, "text"));
    }
    if (source.description || source.url || source.site) {
      const original = descriptionBlock(t("vacancyOriginal"), source.description, "vacancy", source);
      const posting = linkedInPostingUrl(source.url);
      if (posting && invoke) original.append(linkedInViewer({invoke, lang, input: posting}));
      appendHimalayasLink(original, {url: source.url, lang, invoke});
      narrative.append(original);
    }
  }
  return card;
}
