import {text} from "../i18n.mjs";
import {formatEmploymentType, formatPayBasis, formatVacancyPay, formatWorkArrangement, vacancyRequirementFacts} from "./fit.mjs";

const skillLimit = 10;

function node(tag, content, className) {
  const element = document.createElement(tag);
  if (content != null) element.textContent = content;
  if (className) element.className = className;
  return element;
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

function skillsSection(item, t, full) {
  const section = node("div", null, "vacancy-skills");
  const label = node(full ? "h2" : "h3", t("requiredSkills"));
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
  for (const name of full ? item.skills : item.skills.slice(0, skillLimit)) {
    const skill = node("li", name, "tag");
    skill.title = name;
    skills.append(skill);
  }
  const extra = item.skills.length - skillLimit;
  if (!full && extra > 0) {
    const remaining = node("li", `+${extra}`, "vacancy-extra-skills");
    remaining.title = `${t("vacancyMoreSkills")} ${extra}`;
    remaining.setAttribute("aria-label", remaining.title);
    skills.append(remaining);
  }
  section.append(skills);
  return section;
}

function cardHeader(item, t, open) {
  const title = node(open ? "h2" : "h1", open ? null : item.title);
  title.id = `vacancy-title-${item.id}`;
  if (open) {
    const button = node("button", item.title, "vacancy-open");
    button.type = "button";
    button.onclick = () => open(item.id);
    button.title = item.title;
    title.append(button);
  } else title.tabIndex = -1;

  const top = node("div", null, "vacancy-card-top");
  const identity = node("div", null, "vacancy-identity");
  const company = node("p", item.company || t("vacancyNoCompany"));
  if (item.company) company.title = item.company;
  identity.append(title, company);
  const score = node("div", null, "vacancy-score");
  score.append(node("span", t("vacancyFit")), node("strong", item.score == null ? "—" : `${item.score}/100`));
  if (item.score == null) {
    score.classList.add("vacancy-score-empty");
    score.title = t("vacancyNoFit");
    score.setAttribute("aria-label", `${t("vacancyFit")}. ${score.title}`);
  }
  top.append(identity, score);
  return {top, title};
}

function vacancyFacts(item, t, lang) {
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
  if (item.requirements) {
    for (const [label, value] of vacancyRequirementFacts(item.requirements, lang)) facts.append(fact(label, value, unknown));
  }
  return facts;
}

export function vacancyCards(items, {lang, open}) {
  const t = key => text(lang, key);
  const grid = node("div", null, "vacancy-grid");
  for (const item of items) {
    const card = node("article", null, "vacancy-card vacancy-card-preview");
    const {top, title} = cardHeader(item, t, open);
    card.setAttribute("aria-labelledby", title.id);
    const description = node("p", item.description || t("vacancyNoDescription"), "vacancy-description");
    if (!item.description) description.classList.add("vacancy-muted");
    card.append(top, vacancyFacts(item, t, lang), description, skillsSection(item, t, false));
    grid.append(card);
  }
  return grid;
}

export function vacancyDetail(item, sources, lang, analysisPanel) {
  const t = key => text(lang, key);
  const card = node("article", null, "vacancy-card vacancy-card-full");
  const {top, title} = cardHeader(item, t);
  card.setAttribute("aria-labelledby", title.id);
  card.append(top, vacancyFacts(item, t, lang), skillsSection(item, t, true));
  if (!item.customDescription && !sources.some(source => source.description)) {
    card.append(node("p", t("vacancyNoDescription"), "vacancy-muted"));
  }
  if (item.customDescription) {
    const description = node("section", null, "vacancy-full-description");
    description.append(node("h2", t("vacancyDescription")), node("p", item.customDescription));
    card.append(description);
  }
  if (analysisPanel) card.append(analysisPanel);
  for (const source of sources) {
    if (source.analysis && !analysisPanel) {
      const analysis = node("section", null, "vacancy-full-description");
      analysis.append(node("h2", t("vacancyAnalysis")), node("p", source.analysis));
      card.append(analysis);
    }
    if (source.description || source.url || source.site) {
      const original = node("section", null, "vacancy-full-description");
      original.append(node("h2", t("vacancyOriginal")));
      if (source.description) original.append(node("p", source.description));
      if (source.url || source.site) original.append(node("small", source.url || source.site));
      card.append(original);
    }
  }
  return card;
}
