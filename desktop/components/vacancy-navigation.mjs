export function nameLink(name, open) {
  const control = document.createElement(open ? "button" : "span");
  control.textContent = name;
  if (open) {
    control.type = "button";
    control.className = "vacancy-name-link";
    control.onclick = open;
  }
  return control;
}

export function vacancyContext({id, title, company}, {openVacancy, openCompany}) {
  const line = document.createElement("p");
  line.className = "page-context";
  if (title) line.append(nameLink(title, openVacancy && (() => openVacancy(id))));
  if (company?.trim()) {
    if (title) line.append(nameLink(" · "));
    line.append(nameLink(company, openCompany && (() => openCompany(company))));
  }
  return line;
}
