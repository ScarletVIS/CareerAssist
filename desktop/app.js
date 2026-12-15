import {text, localizePage, localizeError} from "./i18n.mjs";
import {renderIntake, renderLinkedInInbox} from "./components/intake.mjs";
import {renderScheduledSources} from "./components/scheduled-sources.mjs";
import {renderCatalog} from "./components/catalog.mjs";
import {renderChat} from "./components/vacancy-chat.mjs";
import {renderDocuments} from "./components/documents.mjs";
import {createDocumentWorkspace} from "./components/document-workspace.mjs";
import {createInterviewGeneration, renderInterview} from "./components/interview.mjs";
import {providerError} from "./components/ai-draft.mjs";
import {renderPreparedApplications} from "./components/prepared-applications.mjs";
import {gmailSync, renderGmail} from "./components/gmail.mjs";
import {renderApplicationSummary} from "./components/application-summary.mjs";
import {renderTelegramApply} from "./components/telegram-apply.mjs";
import {renderExternalApply} from "./components/external-apply.mjs";
import {renderExperienceGaps} from "./components/experience-gaps.mjs";
import {renderVacancyInbox} from "./components/vacancy-inbox.mjs";
import {editVacancyDetails, renderFit} from "./components/fit.mjs";
import {appliedBadge, createVacancyRemoval, vacancyDetail, vacancyHeading} from "./components/vacancy-cards.mjs";
import {createVacancyAddMenu, createVacancyCollection} from "./components/vacancy-collection.mjs";
import {createVacancyAnalysis, vacancyAnalysisOptions} from "./components/vacancy-analysis.mjs";
import {refreshApplicationAgenda, renderWorkspace, stopApplicationAgenda} from "./components/workspace.mjs";
import {openImport} from "./components/import.mjs";
import {openCvImport} from "./components/cv-import.mjs";
import {createExperienceChat} from "./components/experience-ai.mjs";
import {bindBackupDialog} from "./components/backup-dialog.mjs";
import {bindUpdateDialog} from "./components/updates.mjs";
import {bindTaskNotifications} from "./components/task-notifications.mjs";
import {createSkillPicker} from "./components/skill-picker.mjs";
import {renderExperience} from "./components/experience.mjs";
import {editCaseDetails} from "./components/case-details.mjs";
import {openSettings, renderSettings} from "./components/settings.mjs";
import {renderOnboarding} from "./components/onboarding.mjs";
import {createOnboardingProgress} from "./components/onboarding-progress.mjs";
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
const onboarding = createOnboardingProgress(localStorage);
const documentWorkspace = createDocumentWorkspace(localStorage);
const t = key => text(lang, key);
const pages = {jobs: "vacancies", "scheduled-search": "scheduled-search", experience: "experience",
  "experience-chat": "experience-chat",
  profile: "profile", applications: "applications", settings: "settings", onboarding: "onboarding"};
const editor = byId("editor");
const form = byId("form");
const vacancyFields = byId("vacancy-fields");
const leaveInterview = byId("leave-interview-dialog");
let library = {vacancies: [], cases: [], skills: []};
let libraryRequest = 0;
const vacancyFilters = {query: "", company: "", source: "", format: "", workLocation: "", skill: "", scoreAbove: ""};
const vacancyCollectionView = {start: 0};
const experienceCaseView = {query: "", skill: "", id: null, reveal: null};
const gapSelection = {ids: null};
const applicationView = {id: null};
let reloadVacancyCollection;
let closeVacancyAddMenu;
let closeScheduledSources;
let refreshAutoApplyView;
let refreshPrepared;
let refreshGmail;
let refreshInbox;
let documentsView;
let experienceChat;
let page = "vacancies", activeId = null, activeVersion = null, generation = 0, noticeTimer;
const vacancyViews = ["vacancy", "report", "documents", "chat", "interview"];
let vacancyOrigin = "vacancies";
let interviewDraftPending = false;
let screeningWritePending = false, callRecordingPending = false;
let editKind, editId, readDetails, saving = false;
const taskNotifications = bindTaskNotifications({
  trigger: byId("task-notifications"), dialog: byId("task-notifications-dialog"), getLanguage: () => lang,
});
let collectionRevision = 0;

function collectionNotifier() {
  const revision = collectionRevision;
  return notification => {
    if (revision === collectionRevision) taskNotifications.push(notification);
  };
}

function openTaskPage(target, id = null) {
  if (page !== target || activeId !== id) navigate(target, id);
}

function focusTaskSection(id) {
  const heading = byId(id);
  heading?.focus({preventScroll: true});
  heading?.scrollIntoView({block: "start"});
}

function importDetails({added, existing, failed, remaining, profileUpdated}) {
  return [
    [`Добавлено — ${added}`, existing && `Уже есть — ${existing}`, failed && `Ошибок — ${failed}`,
      remaining && `Не обработано — ${remaining}`, profileUpdated && "Профиль дополнен"],
    [`Added — ${added}`, existing && `Already present — ${existing}`, failed && `Failed — ${failed}`,
      remaining && `Unprocessed — ${remaining}`, profileUpdated && "Profile updated"],
  ].map(parts => parts.filter(Boolean).join(" · "));
}

const interviewGeneration = createInterviewGeneration({
  invoke,
  makeChannel: () => new window.__TAURI__.core.Channel(),
  onComplete({id, failed, vacancyTitle, company}) {
    taskNotifications.push({
      title: failed ? ["Не удалось подобрать вопросы", "Could not prepare interview questions"]
        : ["Вопросы для собеседования готовы", "Interview questions ready"],
      detail: [vacancyTitle, company].filter(Boolean).join(" · "),
      open() {
        if (page === "interview" && activeId === id) {
          byId("interview-jump-to-preparation")?.click();
          return;
        }
        navigate("interview", id);
      },
    });
  },
});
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
function navigate(next, id = null, {versionId = null, exampleKey = null, restoreVacancyFocus = true} = {}) {
  if (callRecordingPending) {
    notice(t("finishScreeningRecording"));
    return;
  }
  if (screeningWritePending) {
    notice(t("waitScreeningWrite"));
    return;
  }
  if (page === "interview" && interviewDraftPending) {
    if (!leaveInterview.open) {
      byId("stay-in-interview").onclick = () => leaveInterview.close();
      byId("discard-interview").onclick = () => {
        interviewDraftPending = false;
        leaveInterview.close();
        navigate(next, id, {versionId, exampleKey});
      };
      leaveInterview.showModal();
    }
    return;
  }
  const inVacancy = id != null && vacancyViews.includes(next);
  const wasInVacancy = activeId != null && vacancyViews.includes(page);
  const viewChanged = next !== page || id !== activeId || versionId !== activeVersion;
  const returnFocusId = restoreVacancyFocus && next === "vacancies" && wasInVacancy ? activeId : null;
  const returnFocusKey = next === "scheduled-search" && page === "linkedin-inbox" && activeId != null
    ? `linkedin-${activeId}` : undefined;
  if (inVacancy && !wasInVacancy) {
    vacancyOrigin = ["applications", "prepared", "vacancy-inbox", "onboarding", "catalog"].includes(page) ? page : "vacancies";
  }
  page = next;
  activeId = id;
  activeVersion = versionId;
  reloadVacancyCollection = undefined;
  closeVacancyAddMenu?.();
  closeVacancyAddMenu = undefined;
  closeScheduledSources?.();
  closeScheduledSources = undefined;
  refreshAutoApplyView = undefined;
  refreshPrepared = undefined;
  refreshGmail = undefined;
  refreshInbox = undefined;
  documentsView?.abort();
  documentsView = undefined;
  stopApplicationAgenda();
  const current = ++generation;
  message("error", "");
  const focusExperienceSection = next === "experience" && Boolean(document.activeElement.closest(".experience-tabs"));
  const content = node("div");
  content.id = "content";
  byId("content").replaceWith(content);
  if (current > 1 && viewChanged && window.matchMedia("(prefers-reduced-motion: no-preference)").matches) {
    content.dataset.arrival = inVacancy && !wasInVacancy ? "forward"
      : wasInVacancy && next === vacancyOrigin ? "back" : "section";
    const finishArrival = event => {
      if (event.animationName !== "page-enter") return;
      delete content.dataset.arrival;
      content.removeEventListener("animationend", finishArrival);
      content.removeEventListener("animationcancel", finishArrival);
    };
    content.addEventListener("animationend", finishArrival);
    content.addEventListener("animationcancel", finishArrival);
  }
  content.parentElement.classList.toggle("vacancy-collection", next === "vacancies");
  content.parentElement.classList.toggle("experience-chat-page", next === "experience-chat");
  byId("toolbar").replaceChildren();
  let owner = page;
  if (inVacancy) owner = vacancyOrigin;
  if (["catalog", "intake", "vacancy-inbox", "experience-gaps"].includes(page)) owner = "vacancies";
  const onboardingIntake = page === "intake" && id === "onboarding";
  if (page === "onboarding-sample" || onboardingIntake) owner = "onboarding";
  if (["application-summary", "external-apply", "telegram-apply", "prepared", "gmail"].includes(page)) owner = "applications";
  if (page === "saved-feeds" || page === "linkedin-inbox") owner = "scheduled-search";
  if (page === "documents" && id == null) owner = "profile";
  if (owner === "vacancy-inbox" || owner === "catalog") owner = "vacancies";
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
  const originBack = () => navigate(vacancyOrigin, vacancyOrigin === "prepared" ? id : null);
  const backToApplications = () => navigate("applications");
  const openApplication = vacancyId => {
    applicationView.id = vacancyId;
    backToApplications();
  };
  const backLabelFor = origin => origin === "prepared" ? (lang === "en" ? "← Back to shortlist" : "← К подборке") : t({
    vacancy: "backToVacancy", applications: "backToApplications", "vacancy-inbox": "backToVacancyInbox",
    onboarding: "backToOnboarding", catalog: "catalog",
  }[origin] ?? "backToJobs");
  if (inVacancy) {
    context.back = originBack;
    context.backLabel = backLabelFor(vacancyOrigin);
  }
  renderSectionNavigation(next, inVacancy ? id : null);
  const showError = error => { if (isCurrent()) message("error", String(error)); };
  const notifyCollection = collectionNotifier();
  const openCv = () => openCvImport({
    lang, invoke, notice, aiPreferences: () => settings.aiPreferences,
    async afterImport(result) {
      notifyCollection({title: ["Импорт резюме завершён", "Résumé import complete"], detail: importDetails(result),
        open: () => openTaskPage(result.profileUpdated && !result.added ? "profile" : "experience")});
      try {
        await refresh();
        if (isCurrent()) navigate(next, id);
      } catch (error) { showError(error); }
    },
  });
  const openAiExperience = () => navigate("experience-chat");
  if (page === "onboarding") {
    withLibrary(view => {
      const [vacancy] = view.library.vacancies;
      const reportVacancy = view.library.vacancies.find(item => item.skills.length);
      const hasCase = view.library.cases.length > 0;
      const heading = renderOnboarding({...view, hasCase, hasVacancy: Boolean(vacancy),
        reportViewed: hasCase && Boolean(reportVacancy) && onboarding.reportViewed,
        onDemo: () => navigate("onboarding-sample"),
        onAddCase: () => edit("cases"),
        onAddVacancy: () => edit("vacancies"),
        onPasteVacancy: () => navigate("intake", "onboarding"),
        onAddVacancySkills: vacancy && !reportVacancy ? () => edit("vacancies", vacancy) : undefined,
        onReport: reportVacancy ? () => navigate("report", reportVacancy.id) : undefined,
        onDismiss: () => {
          onboarding.dismiss();
          navigate("vacancies");
          const title = byId("toolbar").querySelector("h1");
          title.tabIndex = -1;
          title.focus({preventScroll: true});
        },
      });
      heading.focus({preventScroll: true});
    }).catch(showError);
  } else if (page === "onboarding-sample") {
    showOnboardingSample(context).catch(showError);
  } else if (page === "intake") {
    const guideOptions = onboardingIntake ? {back: () => navigate("onboarding"),
      backLabel: t("backToOnboarding"), enableAnalysisByDefault: false} : {};
    renderIntake({...context, ...guideOptions, refresh: refreshImportedVacancies, view: "manual"});
    if (onboardingIntake) {
      const title = context.toolbar.querySelector("h1");
      title.tabIndex = -1;
      title.focus({preventScroll: true});
    }
  } else if (page === "vacancy-inbox") {
    renderVacancyInbox({...context, back: null,
      openVacancy: vacancyId => navigate("vacancy", vacancyId),
      async prepareApplication(vacancyId) {
        try {
          if (!library.vacancies.some(item => item.id === vacancyId)) await refresh();
          if (!isCurrent()) return;
          if (!library.vacancies.some(item => item.id === vacancyId)) throw new Error(t("vacancyNotFound"));
          navigate("prepared", vacancyId);
        } catch (error) { showError(error); }
      },
      onChanged: refresh,
      openScheduled: () => navigate("scheduled-search"),
    }).then(reload => { if (isCurrent()) refreshInbox = reload; }).catch(showError);
  } else if (page === "experience-gaps") {
    withLibrary(async view => {
      const favoriteIds = await invoke("vacancy_inbox_favorite_ids");
      if (!isCurrent()) return;
      await renderExperienceGaps({...view, favoriteIds, selection: gapSelection, back: null,
        openCase(caseId) {
          experienceCaseView.reveal = caseId;
          navigate("experience", "cases");
        },
        openExperienceChat(prompt) {
          navigate("experience-chat");
          if (prompt && !experienceChat.startWith(prompt)) notice(t("waitExperienceChat"));
        },
      });
    }).catch(showError);
  } else if (page === "prepared") {
    renderPreparedApplications({...context, initialId: id,
      openVacancy: vacancyId => navigate("vacancy", vacancyId),
      openResumes: () => navigate("documents"), openSources: () => navigate("scheduled-search"),
      async afterApplied(vacancyId) {
        applicationView.id = vacancyId;
        await Promise.all([refresh().catch(showError), refreshReminders()]);
      },
    }).then(reload => { if (isCurrent()) refreshPrepared = reload; }).catch(showError);
  } else if (page === "gmail") {
    renderGmail({...context, sync: syncGmail, openTracker: backToApplications})
      .then(reload => { if (isCurrent()) refreshGmail = reload; }).catch(showError);
  } else if (page === "external-apply" || page === "telegram-apply") {
    const render = page === "telegram-apply" ? renderTelegramApply : renderExternalApply;
    render({...context, openSources: () => navigate("scheduled-search"),
      openResumes: () => navigate("documents")}).then(refreshView => {
      if (isCurrent()) refreshAutoApplyView = refreshView;
    }).catch(showError);
  } else if (page === "application-summary") {
    renderApplicationSummary({...context, back: null, openApplication})
      .catch(showError);
  } else if (page === "scheduled-search") {
    closeScheduledSources = renderScheduledSources({...context, settings, returnFocusKey, onImported: refreshScheduledVacancies,
      onAnalysisChanged: syncScheduledSources,
      onScanComplete({source, found, imported, linkedinReady, error}) {
        const title = error ? ["Ошибка проверки источника", "Source check reported an error"]
          : ["Проверка источника завершена", "Source check complete"];
        const name = source.name || source.query;
        const detail = [
          [name, found != null && `Найдено — ${found}`, imported != null && `Добавлено — ${imported}`,
            linkedinReady && `На проверку — ${linkedinReady}`, error && providerError(error, "ru")],
          [name, found != null && `Found — ${found}`, imported != null && `Added — ${imported}`,
            linkedinReady && `Ready for review — ${linkedinReady}`, error && providerError(error, "en")],
        ].map(parts => parts.filter(Boolean).join(" · "));
        notifyCollection({title, detail, open: () => !error && linkedinReady
          ? openTaskPage("linkedin-inbox", source.id) : openTaskPage("scheduled-search")});
      },
      openSettings: () => navigate("settings"), openFeeds: () => navigate("saved-feeds"),
      openLinkedInInbox: id => navigate("linkedin-inbox", id)});
  } else if (page === "linkedin-inbox") {
    renderLinkedInInbox({...context, refresh, back: () => navigate("scheduled-search")}, id);
  } else if (page === "saved-feeds") {
    renderIntake({...context, refresh: refreshImportedVacancies, view: "feeds", back: () => navigate("scheduled-search")});
  } else if (page === "catalog") {
    renderCatalog({...context, async afterBatchImport() {
      await refreshImportedVacancies();
      if (page === "vacancies") await reloadVacancyCollection?.();
    },
      onBatchComplete(result) {
        notifyCollection({title: result.remaining ? ["Импорт из каталога прерван", "Catalog import interrupted"]
          : ["Импорт из каталога завершён", "Catalog import complete"], detail: importDetails(result),
          open: () => openTaskPage("vacancies")});
      },
      async afterImport(result) {
        await refresh();
        if (isCurrent()) { navigate("vacancy",result.id); notice(t(result.existing ? "existingJob" : "imported")); }
      },
    }).catch(showError);
  } else if (page === "experience-chat") {
    experienceChat ??= createExperienceChat({
      invoke, getAiPreferences: () => settings.aiPreferences, afterSave: refresh,
      openExperience: tab => navigate("experience", tab), openSettings: () => navigate("settings"),
      onReply({id, failed, hasDraft, error}) {
        notifyCollection({title: failed ? ["Не удалось получить ответ в чате об опыте", "Experience chat could not get a reply"]
          : hasDraft ? ["В чате об опыте готов черновик", "Draft ready in experience chat"]
            : ["Новый ответ в чате об опыте", "New reply in experience chat"],
        detail: error,
        open() {
          if (page === "experience-chat" && id != null) {
            if (!experienceChat.openChat(id)) notice(t("waitExperienceChat"));
          } else if (id == null) openTaskPage("experience-chat");
          else navigate("experience-chat", id);
        }});
      },
    });
    content.append(experienceChat.element);
    const chat = experienceChat;
    Promise.resolve(chat.activate(lang)).then(() => {
      if (id != null && isCurrent() && !chat.openChat(id)) notice(t("waitExperienceChat"));
    }).catch(showError);
  } else if (page === "settings") renderSettings({...context, settings, onLanguageChange: changeLanguage,
    focusTranscription: id === "transcription",
    onWhisperInstallComplete(succeeded) {
      taskNotifications.push({title: succeeded ? ["Whisper установлен", "Whisper installed"]
        : ["Не удалось установить Whisper", "Could not install Whisper"], collection: false,
      open() {
        if (page === "settings") focusTaskSection("settings-whisper-title");
        else navigate("settings", "transcription");
      }});
    },
  });
  else if (page === "vacancy") showVacancy(context, id).catch(showError);
  else if (page === "chat") renderChat({...context, id,
    onReply({failed, title, company, error}) {
      notifyCollection({title: failed ? ["Не удалось получить ответ по вакансии", "Vacancy chat could not get a reply"]
        : ["Новый ответ в чате по вакансии", "New reply in vacancy chat"],
      detail: [title, company, error].filter(Boolean).join(" · "), open: () => openTaskPage("chat", id)});
    },
  }).catch(showError);
  else if (page === "interview") {
    renderInterview({...context, id, exampleKey, interviewGeneration,
      loadExamples: async () => (await loadReport(id, lang)).getElementById("interview-examples"),
      getAiPreferences: () => settings.aiPreferences,
      openSettings: () => navigate("settings"),
      openTranscriptionSettings: () => navigate("settings", "transcription"),
      setDraftPending(pending) { if (isCurrent()) interviewDraftPending = pending; },
      setScreeningWritePending(pending) {
        if (!isCurrent()) return;
        screeningWritePending = pending;
        byId("open-backup").disabled = callRecordingPending || screeningWritePending;
      },
      setRecordingPending(pending) {
        if (!isCurrent()) return;
        callRecordingPending = pending;
        byId("open-backup").disabled = callRecordingPending || screeningWritePending;
        byId("check-updates").disabled = pending;
        byId("view-update").disabled = pending;
      },
      onScreeningTaskComplete({kind, succeeded, vacancyTitle, company}) {
        const title = kind === "analysis" ? (succeeded ? ["Анализ HR-скрининга готов", "HR screening analysis ready"]
          : ["Не удалось проанализировать HR-скрининг", "Could not analyze the HR screening"])
          : (succeeded ? ["Расшифровка записи готова", "Recording transcription ready"]
            : ["Не удалось расшифровать запись", "Could not transcribe the recording"]);
        notifyCollection({title, detail: [vacancyTitle, company].filter(Boolean).join(" · "), open() {
          if (page === "interview" && activeId === id) focusTaskSection("interview-screening-title");
          else navigate("interview", id);
        }});
      },
      onSaved: refreshReminders,
      openApplication: () => openApplication(id),
    }).catch(showError);
  }
  else if (page === "report") showReport(context, id).catch(showError);
  else if (page === "documents") {
    documentsView = new AbortController();
    renderDocuments(id, {...context, openVersionId: versionId,
      workspace: documentWorkspace, signal: documentsView.signal, notice,
      back: id == null ? () => navigate("profile") : originBack})
      .catch(showError);
  } else if (page === "profile" || page === "applications") {
    withLibrary(view => renderWorkspace(next, {...view, notice, refresh, applicationView, onTrackerChange: refreshReminders,
      openVacancy: id => navigate("vacancy", id), openDocuments: (id, versionId) => navigate("documents", id, {versionId}),
      openInterview: id => navigate("interview", id),
      loadReplies: () => invoke("application_replies"),
      setReply: (id, replied) => invoke("set_application_reply", {id, replied})}))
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
    withLibrary(view => renderExperience({...view, focusSection: focusExperienceSection, tab: id ?? "cases", openTab: tab => navigate("experience", tab), caseView: experienceCaseView,
      editCase: (item, snapshot) => edit("cases", item, snapshot), importCases: () => importCollection("experience"),
      openProfile: () => navigate("profile"), openAiExperience, refresh, notice}))
      .then(() => { if (isCurrent()) context.toolbar.append(button(t("importCv"), openCv)); })
      .catch(showError);
  } else showCollection({...context, returnFocusId}).catch(showError);
}
async function importCollection(kind) {
  const notifyCollection = collectionNotifier();
  try {
    await openImport({kind, lang, invoke, notice, afterImport: async result => {
      const jobs = kind === "vacancy";
      notifyCollection({title: jobs ? ["Импорт вакансий из файла завершён", "Vacancy file import complete"]
        : ["Импорт опыта из файла завершён", "Experience file import complete"], detail: importDetails(result),
      open: () => openTaskPage(jobs ? "vacancies" : "experience")});
      await (kind === "vacancy" ? refreshImportedVacancies() : refresh());
      navigate(page, activeId, {versionId: activeVersion});
    }});
  } catch (error) { message("error", String(error)); }
}

function renderSectionNavigation(view, vacancyId) {
  const container = byId("section-navigation");
  const restoreFocus = container.contains(document.activeElement);
  container.replaceChildren();
  let label, sections;
  if (vacancyId != null) {
    label = lang === "en" ? "Vacancy sections" : "Разделы вакансии";
    sections = [
      ["vacancy", lang === "en" ? "Overview" : "Обзор"],
      ["report", t("vacancyReport")], ["documents", t("documents")],
      ["chat", t("vacancyChat")], ["interview", t("interview")],
    ];
  } else if (["vacancies", "vacancy-inbox", "experience-gaps", "catalog"].includes(view)) {
    label = t("vacancies");
    sections = [
      ["vacancies", lang === "en" ? "Collection" : "Коллекция"],
      ["vacancy-inbox", t("newVacancyInbox")], ["experience-gaps", t("experienceGaps")],
      ["catalog", t("catalog")],
    ];
  } else if (["applications", "application-summary", "external-apply", "telegram-apply", "prepared", "gmail"].includes(view)) {
    label = t("applications");
    sections = [
      ["applications", lang === "en" ? "Tracker" : "Трекер"],
      ["prepared", lang === "en" ? "Ready to apply" : "Готовые отклики"],
      ["external-apply", lang === "en" ? "Automatic applications" : "Автоотклики"],
      ["telegram-apply", lang === "en" ? "Telegram applications" : "Автоотклики Telegram"],
      ["gmail", "Gmail"],
      ["application-summary", lang === "en" ? "Weekly summary" : "Недельная сводка"],
    ];
  } else return;
  const navigation = node("nav", null, "section-navigation");
  navigation.setAttribute("aria-label", label);
  for (const [target, caption] of sections) {
    const control = button(caption, () => {
      if (target !== view) navigate(target, vacancyId);
    });
    if (target === view) control.setAttribute("aria-current", "page");
    navigation.append(control);
  }
  container.append(navigation);
  if (restoreFocus) navigation.querySelector("[aria-current]").focus();
}

function showCollection({content, toolbar, isCurrent, lang, returnFocusId}) {
  const menu = createVacancyAddMenu({lang, add: () => edit("vacancies"), paste: () => navigate("intake"),
    importFile: () => importCollection("vacancy"), openCatalog: () => navigate("catalog")});
  closeVacancyAddMenu = menu.close;
  toolbar.append(node("h1", t("vacancies")), menu.element);
  const collection = createVacancyCollection({lang, layout: settings.vacancyLayout, filters: vacancyFilters,
    viewState: vacancyCollectionView,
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
      if (!loaded && library.vacancies.length && !vacancyFilters.company && !vacancyFilters.source && !vacancyFilters.format &&
          !vacancyFilters.workLocation && !vacancyFilters.scoreAbove) {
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
  if (page === "prepared") await refreshPrepared?.();
  if (page === "vacancy-inbox") await refreshInbox?.();
}
async function refreshImportedVacancies() {
  vacancyCollectionView.start = 0;
  await refresh();
  if (page === "onboarding") navigate("onboarding");
}
async function syncScheduledSources() {
  const notifyCollection = collectionNotifier();
  const options = vacancyAnalysisOptions(settings.aiPreferences);
  const language = lang;
  const telegramAnalysisChannels = settings.telegramAnalysisChannels;
  await Promise.all([true, false].map(async linkedinOnly => {
    try {
      const {imported, linkedinReady} = await invoke("sync_scheduled_sources", {options, language, linkedinOnly, telegramAnalysisChannels});
      if (imported) notifyCollection({title: ["Автопоиск добавил вакансии", "Scheduled search added vacancies"],
        detail: [`Добавлено — ${imported}`, `Added — ${imported}`], open: () => navigate("vacancy-inbox")});
      for (const {id, name, count} of linkedinReady) {
        notifyCollection({title: ["Новые вакансии LinkedIn на проверку", "New LinkedIn vacancies ready for review"],
          detail: [`${name} · Новых — ${count}`, `${name} · New — ${count}`], open: () => navigate("linkedin-inbox", id)});
      }
      if (imported) await refreshScheduledVacancies();
    } catch (error) {
      console.error(error);
    }
  }));
}
async function showVacancy(context, id) {
  const {content, toolbar, lang, isCurrent, back, backLabel} = context;
  toolbar.append(button(backLabel, back, "section-back"));
  const [[item], sources, analysis, history] = await Promise.all([
    invoke("vacancy_cards", {id}),
    invoke("vacancy_sources", {id}),
    invoke("vacancy_analysis", {id}),
    invoke("publication_history", {id})
  ]);
  if (!isCurrent()) return;
  if (!item) throw new Error(t("vacancyNotFound"));
  const removal = createVacancyRemoval({item, lang, invoke, onDeleted() {
    documentWorkspace.remove(id);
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
  const actions = node("div", null, "page-actions vacancy-record-actions");
  actions.append(
    button(t("edit"), () => edit("vacancies", item)),
    removal.trigger
  );
  if (!item.applied) {
    const prepare = button(lang === "en" ? "Prepare application" : "Подготовить отклик", () => navigate("prepared", id));
    prepare.id = "prepare-current";
    actions.prepend(prepare);
  }
  const heading = vacancyHeading(item, lang);
  toolbar.append(heading, actions);
  const analysisPanel = createVacancyAnalysis({...context, item, sources, analysis,
    async onSaved() {
      await refresh();
      if (isCurrent()) navigate("vacancy", id);
    }});
  content.append(vacancyDetail({...item, publicationHistory: history}, sources, lang, analysisPanel), removal.dialog);
  if (!byId("section-navigation").contains(document.activeElement)) heading.querySelector("h1").focus();
}
async function loadReport(id, lang) {
  const html = await invoke("report", {id, lang});
  return new DOMParser().parseFromString(html, "text/html");
}
async function showOnboardingSample({content, toolbar, isCurrent, lang}) {
  const heading = node("div");
  const title = node("h1", t("onboardingSample"));
  title.tabIndex = -1;
  heading.append(title, node("p", t("onboardingSampleNote"), "page-context"));
  toolbar.append(button(t("backToOnboarding"), () => navigate("onboarding"), "section-back"), heading);
  title.focus({preventScroll: true});

  const html = await invoke("onboarding_sample_report", {lang});
  if (!isCurrent()) return;
  const doc = new DOMParser().parseFromString(html, "text/html");
  const main = doc.querySelector("main");
  const identity = [main.querySelector("h1"), main.querySelector(".company")];
  heading.append(node("p", identity.map(el => el.textContent).join(" · "), "page-context"));
  identity.forEach(el => el.remove());

  const evidence = main.querySelector("#interview-examples");
  evidence.className = "card report-section onboarding-sample-evidence";
  const skillSection = node("section", null, "card report-section");
  content.className = "report onboarding-sample";
  content.append(main.querySelector(".summary"));
  skillSection.append(main.querySelector("h2"), main.querySelector(".requirements"));
  content.append(skillSection, evidence);
  for (const link of skillSection.querySelectorAll("a[data-example-key]")) {
    link.onclick = event => {
      const example = byId(link.hash.slice(1));
      if (!example || !evidence.contains(example)) return;
      event.preventDefault();
      example.tabIndex = -1;
      example.focus({preventScroll: true});
      example.scrollIntoView({block: "nearest"});
    };
  }
}
async function showReport({content, toolbar, back, backLabel, isCurrent, lang}, id) {
  const heading = node("div");
  const title = node("h1", t("vacancyReport"));
  heading.append(title);
  const actions = node("div", null, "actions page-actions");
  actions.append(button(t("addCase"), () => edit("cases")));
  toolbar.append(button(backLabel, back, "section-back"), heading, actions);
  if (vacancyOrigin === "onboarding" && !byId("section-navigation").contains(document.activeElement)) {
    title.tabIndex = -1;
    title.focus({preventScroll: true});
  }
  const doc = await loadReport(id, lang);
  if (!isCurrent()) return;
  const main = doc.querySelector("main");
  const identity = [main.querySelector("h1"), main.querySelector(".company")].filter(Boolean);
  heading.append(node("p", identity.map(el => el.textContent).join(" · "), "page-context"));
  identity.forEach(el => el.remove());
  doc.getElementById("interview-examples").remove();
  content.className = "report";
  content.append(main.querySelector(".summary"));
  const skills = node("section", null, "card report-section");
  skills.append(...main.children);
  for (const link of skills.querySelectorAll(".requirements a[data-example-key]")) {
    link.onclick = event => {
      event.preventDefault();
      navigate("interview", id, {exampleKey: link.dataset.exampleKey});
    };
  }
  content.append(skills);
  if (skills.querySelector(".requirements li")) onboarding.viewReport(library.cases.length > 0);
  const sources = await invoke("vacancy_sources", {id});
  if (!isCurrent()) return;
  for (const source of sources.filter(s => s.description || s.url)) {
    const original = node("details", null, "card report-source");
    original.append(node("summary", t("vacancyOriginal")), node("p", source.description), node("small", source.url || source.site));
    content.append(original);
  }
  await renderFit({content, invoke, lang, id, isCurrent});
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
    if (job && item.id == null) vacancyCollectionView.start = 0;
    if (!job && page === "experience") experienceCaseView.id = experienceCaseView.reveal = savedId;
    editor.close();
    await refresh();
    navigate(page, activeId, {versionId: activeVersion});
    notice(t(job ? "jobSaved" : "caseSaved"));
  } catch (error) { message(editor.open ? "form-error" : "error", String(error)); }
  finally { saving = false; submit.disabled = false; }
};
for (const [tab, target] of Object.entries(pages)) {
  byId(tab).onclick = () => {
    if (!generation || target !== page || activeId !== null || !byId("error").hidden) navigate(target);
  };
}
const updates = bindUpdateDialog({byId, invoke, storage: localStorage, t, language: () => lang,
  onAvailable({version, open}) {
    taskNotifications.push({title: ["Доступно обновление CareerAssist", "CareerAssist update available"], detail: version, collection: false,
      open() {
        if (callRecordingPending) { notice(t("finishScreeningRecording")); return; }
        if (screeningWritePending) { notice(t("waitScreeningWrite")); return; }
        if (!open()) notice(lang === "en" ? "This release is no longer offered." : "Эта версия больше не предлагается к установке.");
      }});
  },
});
localizePage(lang);
void invoke("set_tray_language", {language: lang}).catch(console.error);
function changeLanguage(value) {
  lang = value;
  localStorage.setItem("careerassist.language", lang);
  localizePage(lang);
  taskNotifications.refreshLanguage();
  void invoke("set_tray_language", {language: lang}).catch(console.error);
  updates.render();
  showReminders();
  navigate(page, activeId, {versionId: activeVersion});
  byId("settings-language")?.focus();
}
const initialLibrary = refresh();
initialLibrary.then(async () => {
  if (!generation) {
    const guide = await onboarding.shouldOpen(library, () => invoke("onboarding_has_saved_workspace"))
      .catch(error => { console.error(error); return false; });
    if (!generation) {
      if (guide) onboarding.start();
      navigate(guide ? "onboarding" : "vacancies");
    }
  }
  return refreshReminders();
}).catch(e => message("error", String(e)));
updates.checkInBackground();
setInterval(updates.checkInBackground, 6 * 60 * 60 * 1000);
syncScheduledSources();
setInterval(syncScheduledSources, 30_000);

function refreshOpenTracker() {
  if (page === "applications" && !document.querySelector(".application-editor:not([hidden]), [data-reply-action]:disabled")) {
    navigate("applications");
  }
}

const syncGmail = gmailSync(invoke, count => {
  taskNotifications.push({title: ["Ответы из Gmail", "Replies from Gmail"],
    detail: [`Новых ответов — ${count}`, `New replies — ${count}`], open: () => navigate("applications")});
  refreshOpenTracker();
});

async function checkGmail() {
  try {
    const result = await syncGmail();
    refreshGmail?.(result);
  } catch (error) {
    if (refreshGmail) refreshGmail(null, error);
    else taskNotifications.push({title: ["Не удалось проверить Gmail", "Could not check Gmail"],
      detail: [providerError(error, "ru"), providerError(error, "en")], open: () => navigate("gmail")});
  }
}
checkGmail();
setInterval(checkGmail, 10 * 60 * 1000);

function startApplicationScheduler(view, command) {
  let running = false;
  async function tick() {
    if (running) return;
    running = true;
    try {
      const sent = await invoke(command);
      if (sent > 0) {
        await Promise.all([refreshScheduledVacancies(), refreshReminders()]);
        refreshOpenTracker();
        if (page === "vacancy") {
          const [item] = await invoke("vacancy_cards", {id: activeId});
          if (page === "vacancy" && item?.id === activeId && item.applied) {
            const identity = byId("toolbar").querySelector(".vacancy-identity");
            if (identity && !identity.querySelector(".vacancy-applied")) {
              identity.append(appliedBadge(lang));
              byId("prepare-current")?.remove();
            }
          }
        }
      }
      if (page === view) await refreshAutoApplyView?.();
    } catch (cause) {
      if (page === view) message("error", providerError(cause, lang));
      else console.error(cause);
    } finally {
      running = false;
    }
  }
  tick();
  setInterval(tick, 30_000);
}
startApplicationScheduler("external-apply", "external_apply_tick");
startApplicationScheduler("telegram-apply", "telegram_apply_tick");

bindBackupDialog({
  byId, invoke, notice, t,
  beforeRestore: documentWorkspace.settleWrites,
  afterExport() {
    taskNotifications.push({title: [text("ru", "backupSaved"), text("en", "backupSaved")], collection: false});
  },
  async afterRestore() {
    // Clear old cards before reloading so a failed read cannot reopen an outdated record.
    library = {vacancies: [], cases: [], skills: []};
    experienceCaseView.id = experienceCaseView.reveal = applicationView.id = null;
    gapSelection.ids = null;
    experienceChat = undefined;
    interviewGeneration.clear();
    documentWorkspace.clear();
    collectionRevision++;
    taskNotifications.clear({keepGlobal: true});
    taskNotifications.push({title: [text("ru", "restored"), text("en", "restored")], open: () => openTaskPage("vacancies")});
    interviewDraftPending = false;
    vacancyCollectionView.start = 0;
    updateCounts();
    navigate("vacancies", null, {restoreVacancyFocus: false});
    try {
      await refresh();
      navigate("vacancies");
      await refreshReminders();
    } catch (error) {
      message("error", t("reloadFailed") + " " + String(error));
    }
  }
});
