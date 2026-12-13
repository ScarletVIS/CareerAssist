import {text, localizePage, localizeError} from "./i18n.mjs";
import {renderIntake, renderLinkedInInbox} from "./components/intake.mjs";
import {renderScheduledSources} from "./components/scheduled-sources.mjs";
import {renderCatalog} from "./components/catalog.mjs";
import {renderChat} from "./components/vacancy-chat.mjs";
import {renderDocuments} from "./components/documents.mjs";
import {editVacancyDetails, renderFit} from "./components/fit.mjs";
import {createVacancyRemoval, vacancyDetail} from "./components/vacancy-cards.mjs";
import {createVacancyAddMenu, createVacancyCollection} from "./components/vacancy-collection.mjs";
import {createVacancyAnalysis, vacancyAnalysisOptions} from "./components/vacancy-analysis.mjs";
import {refreshApplicationAgenda, renderWorkspace, stopApplicationAgenda} from "./components/workspace.mjs";
import {openImport} from "./components/import.mjs";
import {openCvImport} from "./components/cv-import.mjs";
import {createExperienceChat} from "./components/experience-ai.mjs";
import {bindBackupDialog} from "./components/backup-dialog.mjs";
import {bindUpdateDialog} from "./components/updates.mjs";
import {createSkillPicker} from "./components/skill-picker.mjs";
import {renderExperience} from "./components/experience.mjs";
import {editCaseDetails} from "./components/case-details.mjs";
import {openSettings, renderSettings} from "./components/settings.mjs";
const byId = id => document.getElementById(id);
async function invoke(command, args) {
  try {
    return await window.__TAURI__.core.invoke(command, args);
  } catch (cause) {
    throw localizeError(lang, cause);
  }
}
let lang = localStorage.getItem("careerassist.language") === "en" ? "en" : "ru";
const settings = await openSettings(localStorage, document.documentElement, invoke);
const t = key => text(lang, key);
const pages = {jobs: "vacancies", "scheduled-search": "scheduled-search", experience: "experience",
  "experience-chat": "experience-chat",
  profile: "profile", applications: "applications", settings: "settings"};
const editor = byId("editor");
const form = byId("form");
const vacancyFields = byId("vacancy-fields");
let library = {vacancies: [], cases: [], skills: []};
let libraryRequest = 0;
const vacancyFilters = {query: "", source: "", format: "", skill: ""};
const experienceCaseView = {query: "", skill: "", id: null, reveal: null};
const applicationView = {id: null};
let reloadVacancyCollection;
let closeVacancyAddMenu;
let closeScheduledSources;
let experienceChat;
let page = "vacancies", activeId = null, activeVersion = null, generation = 0, noticeTimer;
let documentsOrigin = "vacancies", vacancyOrigin = "vacancies";
let editKind, editId, readDetails, saving = false;
const picker = createSkillPicker({
  input: byId("skill"),
  addButton: byId("add-skill"),
  chips: byId("chips"),
  suggestions: byId("suggestions"),
  createButton: button,
  removeLabel: name => t("remove") + " " + name,
  onChange: () => message("form-error", "")
});
function node(tag, text, cls) {
  const el = document.createElement(tag);
  if (text != null) el.textContent = text;
  if (cls) el.className = cls;
  return el;
}
function button(text, action, cls) {
  const b = node("button", text, cls);
  b.type = "button";
  b.onclick = action;
  return b;
}
function message(id, text) {
  const el = byId(id);
  el.textContent = text;
  el.hidden = !text;
}
function notice(text) {
  clearTimeout(noticeTimer);
  byId("notice").textContent = text;
  noticeTimer = setTimeout(() => { byId("notice").textContent = ""; }, 3200);
}
async function refresh() {
  const request = ++libraryRequest;
  const snapshot = await invoke("library");
  if (request !== libraryRequest) return;
  library = snapshot;
  updateCounts();
}
function updateCounts() {
  byId("jobs-count").textContent = library.vacancies.length;
}
let trackerGeneration = 0;
let trackerSnapshot;
function showReminders() {
  if (!trackerSnapshot) return;
  const {overdue, today} = trackerSnapshot;
  const messages = [];
  if (overdue) messages.push(t("overdue") + " · " + overdue);
  if (today) messages.push(t("today") + " · " + today);
  byId("due-count").textContent = messages.join(" / ");
}
async function refreshReminders() {
  const request = ++trackerGeneration;
  try {
    const snapshot = await invoke("due_counts");
    if (request !== trackerGeneration) return;
    trackerSnapshot = snapshot;
    showReminders();
  } catch (error) {
    if (request === trackerGeneration) message("error", String(error));
  }
}
document.addEventListener("visibilitychange", () => {
  if (!document.hidden) {
    refreshReminders();
    refreshApplicationAgenda();
  }
});
setInterval(() => { if (!document.hidden) refreshReminders(); }, 60_000);
function navigate(next, id = null, versionId = null) {
  const returnFocusId = next === "vacancies" && page === "vacancy" ? activeId : null;
  if (next === "documents" && page !== "documents") {
    documentsOrigin = ["applications", "vacancy"].includes(page) ? page : "vacancies";
  }
  if (next === "vacancy" && !["vacancy", "report", "chat", "documents"].includes(page)) {
    vacancyOrigin = page === "applications" ? "applications" : "vacancies";
  }
  page = next;
  activeId = id;
  activeVersion = versionId;
  reloadVacancyCollection = undefined;
  closeVacancyAddMenu?.();
  closeVacancyAddMenu = undefined;
  closeScheduledSources?.();
  closeScheduledSources = undefined;
  stopApplicationAgenda();
  const current = ++generation;
  message("error", "");
  const content = byId("content");
  content.parentElement.classList.toggle("vacancy-collection", next === "vacancies");
  content.parentElement.classList.toggle("experience-chat-page", next === "experience-chat");
  content.className = "";
  content.replaceChildren();
  byId("toolbar").replaceChildren();
  let owner = page;
  if (["vacancy", "report", "chat"].includes(page)) owner = vacancyOrigin;
  if (["catalog", "intake"].includes(page)) owner = "vacancies";
  if (page === "saved-feeds" || page === "linkedin-inbox") owner = "scheduled-search";
  if (page === "documents") owner = id == null ? "profile" : documentsOrigin === "vacancy" ? vacancyOrigin : documentsOrigin;
  for (const [tab, target] of Object.entries(pages)) {
    const active = target === owner;
    if (active) byId(tab).setAttribute("aria-current", "page");
    else byId(tab).removeAttribute("aria-current");
  }
  window.scrollTo(0, 0);
  const isCurrent = () => generation === current;
  const context = {invoke, lang, library, content, toolbar: byId("toolbar"),
    isCurrent, aiPreferences: settings.aiPreferences, back: () => navigate("vacancies")};
  const withLibrary = async render => {
    await initialLibrary.catch(() => {});
    if (isCurrent()) return render({...context, library});
  };
  const backToVacancy = () => navigate("vacancy", id);
  const showError = error => { if (isCurrent()) message("error", String(error)); };
  const openCv = () => openCvImport({
    lang, invoke, notice, aiPreferences: () => settings.aiPreferences,
    async afterImport() {
      try {
        await refresh();
        if (isCurrent()) navigate(next, id);
      } catch (error) { showError(error); }
    },
  });
  const openAiExperience = () => navigate("experience-chat");
  if (page === "intake") {
    renderIntake({...context, refresh, view: "manual"});
  } else if (page === "scheduled-search") {
    closeScheduledSources = renderScheduledSources({...context, settings, onImported: refreshScheduledVacancies,
      onAnalysisChanged: syncScheduledSources,
      openSettings: () => navigate("settings"), openFeeds: () => navigate("saved-feeds"),
      openLinkedInInbox: id => navigate("linkedin-inbox", id)});
  } else if (page === "linkedin-inbox") {
    renderLinkedInInbox({...context, refresh, back: () => navigate("scheduled-search")}, id);
  } else if (page === "saved-feeds") {
    renderIntake({...context, refresh, view: "feeds", back: () => navigate("scheduled-search")});
  } else if (page === "catalog") {
    renderCatalog({...context, afterBatchImport: refresh, afterImport: async result => {
      await refresh();
      if (isCurrent()) { navigate("vacancy",result.id); notice(t(result.existing ? "existingJob" : "imported")); }
    }}).catch(showError);
  } else if (page === "experience-chat") {
    experienceChat ??= createExperienceChat({
      invoke, getAiPreferences: () => settings.aiPreferences, afterSave: refresh,
      openExperience: tab => navigate("experience", tab), openSettings: () => navigate("settings"),
    });
    content.append(experienceChat.element);
    experienceChat.activate(lang);
  } else if (page === "settings") renderSettings({...context, settings, onLanguageChange: changeLanguage});
  else if (page === "vacancy") showVacancy({...context, back: () => navigate(vacancyOrigin),
    backLabel: t(vacancyOrigin === "applications" ? "backToApplications" : "backToJobs")}, id).catch(showError);
  else if (page === "chat") renderChat({...context, id, back: backToVacancy, backLabel: t("backToVacancy")}).catch(showError);
  else if (page === "report") showReport(id, current);
  else if (page === "documents") {
    const origin = id == null ? "profile" : documentsOrigin;
    renderDocuments(id, {...context, openVersionId: versionId,
      backLabel: origin === "vacancy" ? t("backToVacancy") : origin === "applications" ? t("backToApplications") : null,
      back: origin === "vacancy" ? backToVacancy : () => navigate(origin)})
      .catch(showError);
  } else if (page === "profile" || page === "applications") {
    withLibrary(view => renderWorkspace(next, {...view, notice, refresh, applicationView, onTrackerChange: refreshReminders,
      openVacancy: id => navigate("vacancy", id), openDocuments: (id, version) => navigate("documents", id, version)}))
      .then(canImport => {
        if (!isCurrent() || next !== "profile") return;
        const actions = node("div", null, "actions");
        if (canImport) actions.append(
          button(t("addExperienceAi"), () => { if (canImport()) openAiExperience(); }),
          button(t("importCv"), () => { if (canImport()) openCv(); }),
        );
        actions.append(button(t("generalResume"), () => navigate("documents")));
        context.toolbar.append(actions);
      })
      .catch(showError);
  } else if (page === "experience") {
    withLibrary(view => renderExperience({...view, tab: id ?? "cases", openTab: tab => navigate("experience", tab), caseView: experienceCaseView,
      editCase: (item, snapshot) => edit("cases", item, snapshot), importCases: () => importCollection("experience"),
      openProfile: () => navigate("profile"), openAiExperience, refresh, notice}))
      .then(() => { if (isCurrent()) context.toolbar.append(button(t("importCv"), openCv)); })
      .catch(showError);
  } else showCollection({...context, returnFocusId}).catch(showError);
}
async function importCollection(kind) {
  try {
    await openImport({kind, lang, invoke, notice, afterImport: async () => {
      await refresh();
      navigate(page, activeId, activeVersion);
    }});
  } catch (error) { message("error", String(error)); }
}

function showCollection({content, toolbar, isCurrent, lang, returnFocusId}) {
  const menu = createVacancyAddMenu({lang, add: () => edit("vacancies"), paste: () => navigate("intake"),
    importFile: () => importCollection("vacancy"), openCatalog: () => navigate("catalog")});
  closeVacancyAddMenu = menu.close;
  toolbar.append(node("h1", t("vacancies")), menu.element);
  const collection = createVacancyCollection({lang, layout: settings.vacancyLayout, filters: vacancyFilters,
    open: id => navigate("vacancy", id), onLayoutChange: layout => settings.setVacancyLayout(layout)});
  content.append(collection.element);
  let request = 0;
  let loaded = false;
  reloadVacancyCollection = async focusId => {
    const serial = ++request;
    try {
      const vacancies = await invoke("vacancy_cards");
      if (!isCurrent() || serial !== request) return;
      collection.update(vacancies, focusId);
      loaded = true;
    } catch (error) {
      if (!isCurrent() || serial !== request) return;
      if (!loaded && library.vacancies.length && !vacancyFilters.source && !vacancyFilters.format) {
        collection.update(library.vacancies, focusId);
      }
      throw error;
    }
  };
  return reloadVacancyCollection(returnFocusId);
}
async function refreshScheduledVacancies() {
  await refresh();
  if (page === "vacancies") await reloadVacancyCollection?.();
}
async function syncScheduledSources() {
  const options = vacancyAnalysisOptions(settings.aiPreferences);
  const language = lang;
  const telegramAnalysisChannels = settings.telegramAnalysisChannels;
  await Promise.all([true, false].map(async linkedinOnly => {
    try {
      const imported = await invoke("sync_scheduled_sources", {options, language, linkedinOnly, telegramAnalysisChannels});
      if (imported) await refreshScheduledVacancies();
    } catch (error) {
      console.error(error);
    }
  }));
}
async function showVacancy(context, id) {
  const {content, toolbar, lang, isCurrent, back, backLabel} = context;
  toolbar.append(button(backLabel, back));
  const [[item], sources, analysis] = await Promise.all([
    invoke("vacancy_cards", {id}),
    invoke("vacancy_sources", {id}),
    invoke("vacancy_analysis", {id})
  ]);
  if (!isCurrent()) return;
  if (!item) throw new Error(t("vacancyNotFound"));
  const removal = createVacancyRemoval({item, lang, invoke, onDeleted() {
    library = {...library, vacancies: library.vacancies.filter(vacancy => vacancy.id !== id)};
    updateCounts();
    refresh().catch(console.error);
    if (applicationView.id === id) applicationView.id = null;
    refreshReminders();
    if (isCurrent()) {
      back();
      notice(t("vacancyDeleted"));
    }
  }});
  const actions = node("div", null, "actions");
  actions.append(
    button(t("vacancyReport"), () => navigate("report", id), "primary"),
    button(t("documents"), () => navigate("documents", id)),
    button(t("vacancyChat"), () => navigate("chat", id)),
    button(t("edit"), () => edit("vacancies", item)),
    removal.trigger
  );
  toolbar.append(actions);
  const analysisPanel = createVacancyAnalysis({...context, item, sources, analysis,
    async onSaved() {
      await refresh();
      if (isCurrent()) navigate("vacancy", id);
    }});
  content.append(vacancyDetail(item, sources, lang, analysisPanel), removal.dialog);
  content.querySelector("h1").focus();
}
async function showReport(id, current) {
  byId("toolbar").append(button(t("backToVacancy"), () => navigate("vacancy", id)), button(t("addCase"), () => edit("cases")));
  try {
    const html = await invoke("report", {id, lang});
    if (generation !== current) return;
    const doc = new DOMParser().parseFromString(html, "text/html");
    const content = byId("content");
    content.className = "report";
    content.replaceChildren(...doc.querySelector("main").children);
    const sources = await invoke("vacancy_sources",{id});
    if (generation !== current) return;
    for (const source of sources.filter(s => s.description || s.url)) {
      const original=node("details");
      original.append(node("summary",t("vacancyOriginal")),node("p",source.description),node("small",source.url || source.site));
      content.append(original);
    }
    await renderFit({content, invoke, lang, id, isCurrent: () => generation === current});
  } catch (error) { if (generation === current) message("error", String(error)); }
}
async function edit(kind, item = {}, snapshot) {
  if (kind === "cases" && !snapshot) {
    const current = generation;
    try { snapshot = await invoke("list_experience"); }
    catch (error) { if (generation === current) message("error", String(error)); return; }
    if (generation !== current || editor.open) return;
  }
  item ??= {};
  editKind = kind;
  editId = item.id ?? null;
  const job = kind === "vacancies";
  form.reset();
  message("form-error", "");
  byId("form-title").textContent = t(job ? (editId ? "editJob" : "newJob") : (editId ? "editCase" : "newCase"));
  byId("title-label").textContent = t(job ? "jobTitle" : "caseTitle");
  byId("skills-label").textContent = t(job ? "requiredSkills" : "caseSkills");
  byId("company-field").hidden = !job;
  byId("story-fields").hidden = job;
  vacancyFields.hidden = !job || (editId !== null && !("customDescription" in item));
  vacancyFields.open = false;
  const details = byId("vacancy-details");
  details.replaceChildren();
  for (const name of ["title", "company", "action", "result"]) form.elements.namedItem(name).value = item[name] || "";
  if (job) readDetails = vacancyFields.hidden ? null : editVacancyDetails(details, item, lang, t("vacancyDescription"));
  else readDetails = editCaseDetails(byId("case-context"), byId("case-reflection"), snapshot, item.id, lang);
  picker.reset(item.skills || [], library.skills);
  editor.showModal();
  form.elements.namedItem("title").focus();
}
byId("cancel").onclick = () => { if (!saving) editor.close(); };
editor.addEventListener("cancel", e => { if (saving) e.preventDefault(); });
vacancyFields.addEventListener("invalid", () => { vacancyFields.open = true; }, true);
form.onsubmit = async e => {
  e.preventDefault();
  if (saving) return;
  const selected = picker.commit();
  const existingUnspecified = editId != null && library[editKind].some(item => item.id === editId && item.skills.length === 0);
  if (!selected.length && !existingUnspecified) { message("form-error", t("missingSkill")); byId("skill").focus(); return; }
  const values = new FormData(form);
  const job = editKind === "vacancies";
  const item = {id:editId, title:values.get("title"), skills:selected};
  if (job) item.company = values.get("company");
  else { item.action = values.get("action"); item.result = values.get("result"); }
  const submit = form.querySelector('[type="submit"]');
  saving = true;
  submit.disabled = true;
  try {
    const savedId = await invoke(job ? "save_vacancy" : "save_case", {item, details: readDetails?.()});
    if (!job && page === "experience") experienceCaseView.id = experienceCaseView.reveal = savedId;
    editor.close();
    await refresh();
    navigate(page, activeId, activeVersion);
    notice(t(job ? "jobSaved" : "caseSaved"));
  } catch (error) { message(editor.open ? "form-error" : "error", String(error)); }
  finally { saving = false; submit.disabled = false; }
};
for (const [tab, target] of Object.entries(pages)) {
  byId(tab).onclick = () => navigate(target);
}
const updates = bindUpdateDialog({byId, invoke, storage: localStorage, t, language: () => lang});
localizePage(lang);
function changeLanguage(value) {
  lang = value;
  localStorage.setItem("careerassist.language", lang);
  localizePage(lang);
  updates.render();
  showReminders();
  navigate(page, activeId, activeVersion);
  byId("settings-language")?.focus();
}
const initialLibrary = refresh();
initialLibrary.then(() => {
  if (page === "vacancies") navigate("vacancies");
  return refreshReminders();
}).catch(e => message("error", String(e)));
updates.checkInBackground();
setInterval(updates.checkInBackground, 6 * 60 * 60 * 1000);
syncScheduledSources();
setInterval(syncScheduledSources, 30_000);

bindBackupDialog({
  byId, invoke, notice, t,
  async afterRestore() {
    // Clear old cards before reloading so a failed read cannot reopen an outdated record.
    library = {vacancies: [], cases: [], skills: []};
    experienceCaseView.id = experienceCaseView.reveal = applicationView.id = null;
    experienceChat = undefined;
    updateCounts();
    navigate("vacancies");
    try {
      await refresh();
      navigate("vacancies");
      await refreshReminders();
    } catch (error) {
      message("error", t("reloadFailed") + " " + String(error));
    }
  }
});
