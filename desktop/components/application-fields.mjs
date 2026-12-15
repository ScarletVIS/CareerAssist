import {setSelectOptions} from "./paged-select.mjs";

export function element(tag, text, className) {
  const node = document.createElement(tag);
  if (text != null) node.textContent = text;
  if (className) node.className = className;
  return node;
}

export function button(text, handler) {
  const node = element("button", text);
  node.type = "button";
  node.onclick = handler;
  return node;
}

export function field(parent, text, tag, props) {
  const label = element("label", text);
  const control = Object.assign(element(tag), props);
  label.append(control);
  parent.append(label);
  return control;
}

export function choiceField(form, label, entries, {lang, value, required = false, source}) {
  const select = field(form, label, "select", {required});
  setSelectOptions(select, entries, {label, lang, source, value: String(value ?? "")});
  return select;
}

function resumeChoice(doc) {
  return [String(doc.id), `#${doc.id} · ${doc.title}`];
}

export async function resumeCatalog(invoke, selectedId = null) {
  const first = await invoke("resume_options", {before:null, query:"", selectedId});
  const initial = first.items.map(resumeChoice);
  const remembered = new Map();
  if (first.selected) remembered.set(String(first.selected.id), resumeChoice(first.selected));
  const source = first.more ? {
    before: first.items.at(-1).id,
    remember(row) { remembered.set(row[0], row); },
    async load(query, before) {
      const page = await invoke("resume_options", {before, query, selectedId:null});
      return {entries:page.items.map(resumeChoice), before:page.items.at(-1)?.id, more:page.more};
    },
  } : undefined;
  return {
    available: initial.length > 0,
    latest: first.items[0]?.id ?? 0,
    field(parent, label, placeholder, {lang, value, required}) {
      const rows = [placeholder, ...initial];
      const pinned = remembered.get(String(value));
      if (pinned && !initial.some(([id]) => id === pinned[0])) rows.splice(1, 0, pinned);
      return choiceField(parent, label, rows, {lang, value, required, source});
    },
  };
}

export function generalResumeField(form, resumes, selectedId, lang, tr, openResumes) {
  const prompt = resumes.available ? tr("Выберите резюме", "Choose a résumé") : tr("Нет сохранённых резюме", "No saved résumés");
  const select = resumes.field(form, tr("Версия общего резюме", "General résumé version"),
    ["", prompt], {lang, required:true, value:selectedId});
  form.append(button(tr("Открыть общие резюме", "Manage general résumés"), openResumes));
  return {select, available:resumes.available};
}
