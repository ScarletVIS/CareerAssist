import {text} from "../i18n.mjs";
import {formatEmploymentType, formatPayBasis, formatVacancyPay, formatWorkArrangement} from "./fit.mjs";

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

function skillsSection(item, t) {
  const section = node("div", null, "vacancy-skills");
  const label = node("h3", t("requiredSkills"));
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
  for (const name of item.skills.slice(0, skillLimit)) {
    const skill = node("li", name, "tag");
    skill.title = name;
    skills.append(skill);
  }
  const extra = item.skills.length - skillLimit;
  if (extra > 0) {
    const remaining = node("li", `+${extra}`, "vacancy-extra-skills");
    remaining.title = `${t("vacancyMoreSkills")} ${extra}`;
    remaining.setAttribute("aria-label", remaining.title);
    skills.append(remaining);
  }
  section.append(skills);
  return section;
}

export function vacancyCards(items, {lang, openReport, openDocuments, openChat, edit}) {
  const t = key => text(lang, key);
  const grid = node("div", null, "vacancy-grid");
  for (const item of items) {
    const card = node("article", null, "vacancy-card");
    const title = node("h2", item.title);
    title.id = `vacancy-title-${item.id}`;
    title.title = item.title;
    card.setAttribute("aria-labelledby", title.id);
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

    const facts = node("dl", null, "vacancy-facts");
    const unknown = t("vacancyUnspecified");
    const pay = formatVacancyPay(item, lang);
    const payLabel = pay ? `${t("vacancyPay")} · ${formatPayBasis(item.salaryNet, lang)}` : t("vacancyPay");
    facts.append(
      fact(t("vacancyRegion"), item.location, unknown),
      fact(t("vacancyFormat"), formatWorkArrangement(item.workFormat, lang), unknown),
      fact(t("vacancyEmployment"), formatEmploymentType(item.employmentType, lang), unknown),
      fact(payLabel, pay, unknown, "vacancy-pay"),
      fact(t("vacancySource"), sourceName(item, t), unknown)
    );

    const description = node("p", item.description || t("vacancyNoDescription"), "vacancy-description");
    if (!item.description) description.classList.add("vacancy-muted");
    const actions = node("div", null, "vacancy-actions");
    for (const [label, action, style] of [
      ["vacancyReport", () => openReport(item.id), "primary"],
      ["documents", () => openDocuments(item.id)],
      ["vacancyChat", () => openChat(item.id)],
      ["edit", () => edit(item)]
    ]) {
      const button = node("button", t(label), style);
      button.type = "button";
      button.onclick = action;
      actions.append(button);
    }
    card.append(top, facts, description, skillsSection(item, t), actions);
    grid.append(card);
  }
  return grid;
}
