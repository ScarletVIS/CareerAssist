import {focusSelect} from "./components/paged-select.mjs";
import {applicationCommands} from "./components/application-errors.mjs";
import {text, localizePage} from "./i18n.mjs";
import {renderIntake, renderLinkedInInbox} from "./components/intake.mjs";
import {renderScheduledSources, scheduledQueryLabel} from "./components/scheduled-sources.mjs";
import {renderCatalog} from "./components/catalog.mjs";
import {catalogV3Exchange} from "./components/catalog-v3-exchange.mjs";
import {catalogExchange, startCatalogExchange} from "./components/catalog-exchange.mjs";
import {renderChat} from "./components/vacancy-chat.mjs";
import {renderDocuments} from "./components/documents.mjs";
import {createDocumentWorkspace} from "./components/document-workspace.mjs";
import {createInterviewGeneration, renderInterview} from "./components/interview.mjs";
import {providerError} from "./components/ai-draft.mjs";
import {gmailSync, renderGmail} from "./components/gmail.mjs";
import {renderApplicationSummary} from "./components/application-summary.mjs";
import {renderAutoApply} from "./components/auto-apply.mjs";
import {renderExperienceGaps} from "./components/experience-gaps.mjs";
import {editVacancyDetails, renderFit} from "./components/fit.mjs";
import {appliedBadge, createVacancyRemoval, vacancyDetail, vacancyHeading} from "./components/vacancy-cards.mjs";
import {vacancySourceLine, vacancyText} from "./components/vacancy-links.mjs";
import {renderCompanies} from "./components/companies.mjs";
import {vacancyContext} from "./components/vacancy-navigation.mjs";
import {createVacancyMenu, createVacancyAddMenu, createVacancyCollection} from "./components/vacancy-collection.mjs";
import {createVacancyAnalysis, vacancyAnalysisOptions} from "./components/vacancy-analysis.mjs";
import {refreshApplicationAgenda, renderWorkspace, stopApplicationAgenda} from "./components/workspace.mjs";
import {openImport} from "./components/import.mjs";
import {openCvImport} from "./components/cv-import.mjs";
import {createExperienceChat} from "./components/experience-ai.mjs";
import {bindBackupDialog} from "./components/backup-dialog.mjs";
import {bindUpdateDialog} from "./components/updates.mjs";
import {bindTaskNotifications, siteNotification} from "./components/task-notifications.mjs";
import {createSkillPicker} from "./components/skill-picker.mjs";
import {renderExperience} from "./components/experience.mjs";
import {editCaseDetails, loadExperienceParents} from "./components/case-details.mjs";
import {openSettings, renderSettings} from "./components/settings.mjs";
import {bindSidebarAccount} from "./components/sidebar-account.mjs";
import {renderSourceDirectory} from "./components/source-directory.mjs";
import {searchProfile, telegramSearchOffer} from "./components/telegram-directory.mjs";
import {renderOnboarding} from "./components/onboarding.mjs";
import {createOnboardingProgress} from "./components/onboarding-progress.mjs";
const byId = id => document.getElementById(id);
const {invoke, reportRenderError} = applicationCommands(window, () => lang);
let lang = localStorage.getItem("careerassist.language") === "en" ? "en" : "ru";
const exchangeV3 = catalogV3Exchange(invoke);
const [settings] = await Promise.all([
  openSettings(localStorage, document.documentElement, invoke),
  catalogExchange(invoke).restore(),
]);
const onboarding = createOnboardingProgress(localStorage);
const documentWorkspace = createDocumentWorkspace(localStorage);
const t = key => text(lang, key);
const sidebarAccount = bindSidebarAccount({byId, invoke, t});
const pages = {home: "home", jobs: "vacancies", companies: "companies", "scheduled-search": "scheduled-search", experience: "experience",
  "experience-chat": "experience-chat",
  profile: "profile", applications: "applications", settings: "settings", onboarding: "onboarding"};
const editor = byId("editor");
const form = byId("form");
const vacancyFields = byId("vacancy-fields");
const leaveInterview = byId("leave-interview-dialog");
let library = {vacancyCount: 0, vacancies: [], caseCount: 0, skillCount: 0};
let libraryRequest = 0;
const vacancyFilters = {archive: "", query: "", company: "", source: "", format: "", workLocation: "", skill: "", scoreAbove: ""};
const vacancyCollectionView = {start: 0};
const experienceCaseView = {query: "", skill: "", id: null, reveal: null};
const gapSelection = {};
const applicationView = {id: null};
let reloadVacancyCollection;
let closeVacancyMenu;
let closeScheduledSources;
let refreshAutoApplyView;
let refreshGmail;
let refreshHh;
let refreshHome;
let documentsView;
let experienceChat;
let page = "home", activeId = null, activeVersion = null, generation = 0, noticeTimer;
const vacancyViews = ["vacancy", "report", "documents", "chat", "interview"];
let vacancyOrigin = "vacancies";
let vacancyOriginThread;
let vacancyOriginCompany;
let companiesView = {};
let closeInterview;
let interviewDraftPending = false;
let interviewWritePending = false, callRecordingPending = false;
let editKind, editId, existingUnspecified, readDetails, saving = false;
const taskNotifications = bindTaskNotifications({
  trigger: byId("task-notifications"), dialog: byId("task-notifications-dialog"), getLanguage: () => lang,
});
let collectionRevision = 0;
const siteAlerts = new window.__TAURI__.core.Channel();
siteAlerts.onmessage = alert => {
  const notification = siteNotification(alert, openTaskPage);
  if (notification) taskNotifications.push(notification);
};
invoke("listen_site_alerts", {channel: siteAlerts}).catch(console.error);

function collectionNotifier() {
  const revision = collectionRevision;
  return notification => {
    if (revision === collectionRevision) taskNotifications.push(notification);
  };
}

function openTaskPage(target, id = null) {
  if (page !== target || activeId !== id) navigate(target, id);
}

function openInterviewSection(id, interviewSection) {
  if (page !== "interview" || activeId !== id) return navigate("interview", id, {interviewSection});
  const button = byId(`interview-section-${interviewSection}`);
  button?.click();
  focusTaskSection(button?.id);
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
  onComplete({id, kind, failed, vacancyTitle, company}) {
    if (!failed) void refreshReminders();
    taskNotifications.push({
      title: failed ? ["Не удалось подобрать вопросы", "Could not prepare interview questions"]
        : ["Вопросы для собеседования готовы", "Interview questions ready"],
      detail: [vacancyTitle, company].filter(Boolean).join(" · "),
      open: () => openInterviewSection(id, kind),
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
  byId("jobs-count").textContent = library.vacancyCount ?? 0;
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
    refreshHome?.();
  }
});
setInterval(() => { if (!document.hidden) refreshReminders(); }, 60_000);
function navigate(next, id = null, {versionId = null, exampleKey = null, interviewSection, restoreVacancyFocus = true,
  initialVacancyId = null, hhThread = null, directoryMode, initialProvider, addedSourceKey} = {}) {
  if (callRecordingPending) {
    notice(t("finishScreeningRecording"));
    return;
  }
  if (interviewWritePending) {
    notice(t("waitInterviewWrite"));
    return;
  }
  if (page === "interview" && interviewDraftPending) {
    if (!leaveInterview.open) {
      byId("stay-in-interview").onclick = () => leaveInterview.close();
      byId("discard-interview").onclick = () => {
        interviewDraftPending = false;
        leaveInterview.close();
        navigate(next, id, {versionId, exampleKey, interviewSection, initialVacancyId, hhThread, directoryMode, initialProvider, addedSourceKey});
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
  if (next === "companies" && id != null && !(wasInVacancy && vacancyOriginCompany === id)) {
    companiesView.detail = undefined;
  }
  if (inVacancy && !wasInVacancy) {
    vacancyOriginThread = page === "applications" ? hhThread : null;
    vacancyOriginCompany = page === "companies" ? activeId : null;
    vacancyOrigin = ["home", "companies", "applications", "onboarding", "catalog"].includes(page) ? page : "vacancies";
  }
  page = next;
  activeId = id;
  activeVersion = versionId;
  reloadVacancyCollection = undefined;
  closeVacancyMenu?.();
  closeVacancyMenu = undefined;
  closeScheduledSources?.();
  closeScheduledSources = undefined;
  refreshAutoApplyView = undefined;
  refreshGmail = undefined;
  refreshHh = undefined;
  catalogExchange(invoke).changed = undefined;
  exchangeV3.changed = undefined;
  refreshHome = undefined;
  closeInterview?.();
  closeInterview = undefined;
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
  if (["intake", "experience-gaps"].includes(owner)) owner = "vacancies";
  if (owner === "catalog") owner = "settings";
  const onboardingIntake = page === "intake" && id === "onboarding";
  if (page === "onboarding-sample" || onboardingIntake) owner = "onboarding";
  if (["auto-apply", "gmail"].includes(owner)) owner = "applications";
  if (page === "linkedin-inbox" || page === "source-directory") owner = "scheduled-search";
  if (page === "documents" && id == null) owner = "profile";
  for (const [tab, target] of Object.entries(pages)) {
    const active = target === owner;
    if (active) byId(tab).setAttribute("aria-current", "page");
    else byId(tab).removeAttribute("aria-current");
  }
  window.scrollTo(0, 0);
  const isCurrent = () => generation === current;
  const revision = collectionRevision;
  const registerHhRefresh = reload => { if (isCurrent()) refreshHh = reload; };
  const context = {invoke, lang, library, content, toolbar: byId("toolbar"),
    openCompany: name => navigate("companies", name),
    openVacancy: id => navigate("vacancy", id),
    openInterview: id => navigate("interview", id),
    isCurrent, aiPreferences: settings.aiPreferences, back: () => navigate("vacancies")};
  const withLibrary = async render => {
    await initialLibrary.catch(() => {});
    if (!isCurrent()) return;
    let data = library;
    if (page === "documents" || (page === "experience" && (id == null || id === "cases" || id === "skills"))) {
      data = {...library, cases: await invoke("list_cases")};
    }
    if (isCurrent()) return render({...context, library: data});
  };
  const originBack = () => navigate(vacancyOrigin, vacancyOriginCompany,
    {hhThread: vacancyOriginThread});
  const backToApplications = () => navigate("applications");
  const openApplication = vacancyId => {
    applicationView.id = vacancyId;
    backToApplications();
  };
  const backLabelFor = origin => t({
    home: "backToHome", companies: "backToCompany", vacancy: "backToVacancy", applications: "backToApplications",
    onboarding: "backToOnboarding", catalog: "backToJobAssist",
  }[origin] ?? "backToJobs");
  if (inVacancy) {
    context.back = originBack;
    context.backLabel = backLabelFor(vacancyOrigin);
  }
  const sectionNavigation = renderSectionNavigation(next, inVacancy ? id : null);
  const showError = error => {
    reportRenderError(error);
    if (isCurrent()) message("error", String(error));
  };
  const notifyCollection = collectionNotifier();
  const openDirectory = mode => navigate("source-directory", null, {directoryMode: mode});
  const searchOffer = (profile, canLeave = () => true) => telegramSearchOffer({...context,
    openProfile: () => navigate("profile"), openDirectory: mode => { if (canLeave()) openDirectory(mode); }}, profile);
  const openCv = () => openCvImport({
    lang, invoke, notice, aiPreferences: () => settings.aiPreferences,
    async afterImport(result) {
      if (result.profileUpdated) void sidebarAccount.refresh();
      notifyCollection({title: ["Импорт резюме завершён", "Résumé import complete"], detail: importDetails(result),
        open: () => openTaskPage(result.profileUpdated && !result.added ? "profile" : "experience")});
      try {
        await refresh();
        if (isCurrent()) navigate(next, id);
      } catch (error) { showError(error); }
    },
  });
  const openAiExperience = () => {
    navigate("experience-chat");
    if (!experienceChat.startWith("")) notice(t("waitExperienceChat"));
  };
  if (page === "onboarding") {
    withLibrary(async view => {
      const profile = await invoke("get_profile").catch(() => null);
      if (!isCurrent()) return;
      const [vacancy] = view.library.vacancies;
      const reportVacancy = view.library.vacancies.find(item => item.skills.length);
      const hasCase = view.library.caseCount > 0;
      const heading = renderOnboarding({...view, searchOffer: profile && searchOffer(profile), hasCase, hasVacancy: Boolean(vacancy),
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
    const linkedInOptions = id === "linkedin" ? {initialProvider: "linkedin",
      back: () => navigate("settings", "linkedin"), backLabel: lang === "en" ? "Back to settings" : "К настройкам"} : {};
    renderIntake({...context, ...guideOptions, ...linkedInOptions, refresh: refreshImportedVacancies, view: "manual"});
    if (onboardingIntake) {
      const title = context.toolbar.querySelector("h1");
      title.tabIndex = -1;
      title.focus({preventScroll: true});
    }
  } else if (page === "experience-gaps") {
    renderExperienceGaps({...context, selection: gapSelection, back: null,
      openCase(caseId) {
        experienceCaseView.reveal = caseId;
        navigate("experience", "cases");
      },
      openExperienceChat(prompt) {
        navigate("experience-chat");
        if (prompt && !experienceChat.startWith(prompt)) notice(t("waitExperienceChat"));
      },
    }).catch(showError);
  } else if (page === "gmail") {
    renderGmail({...context, sync: syncGmail, openTracker: backToApplications,
      openSettings: () => navigate("settings", "gmail")})
      .then(reload => { if (isCurrent()) refreshGmail = reload; }).catch(showError);
  } else if (page === "auto-apply") {
    renderAutoApply({...context, afterSent: () => refreshAfterApplication().catch(showError), openSources: () => navigate("scheduled-search"),
      openProfile: () => navigate("profile"), openSettings: () => navigate("settings", "ai"),
      openResumes: () => navigate("documents")}).then(refreshView => {
      if (isCurrent()) refreshAutoApplyView = refreshView;
    }).catch(showError);
  } else if (page === "home") {
    let request = 0;
    let day, refreshSources;
    refreshHome = (full = false) => {
      const today = new Date().toDateString();
      if (!full && day === today) return refreshSources?.();
      day = today;
      const serial = ++request;
      return withLibrary(view => renderApplicationSummary({...view,
        isCurrent: () => isCurrent() && serial === request, background: serial > 1,
        onSourcesReady: refresh => { refreshSources = refresh; },
        openSection: target => navigate(target)})).catch(showError);
    };
    refreshHome();
  } else if (page === "source-directory") {
    renderSourceDirectory({...context, settings, mode: directoryMode, initialProvider, refresh: refreshImportedVacancies,
      onSourceSaved(source) {
        navigate("scheduled-search", null, {addedSourceKey: `${source.provider}-${source.id}`});
        notice(lang === "en" ? "Source added." : "Источник добавлен.");
        void syncScheduledSources();
      },
      back: () => navigate("scheduled-search"),
      openProfile: () => navigate("profile"), openSettings: () => navigate("settings", "ai"),
      onAdded(count) {
        navigate("scheduled-search");
        notice(lang === "en" ? `Telegram channels added · ${count}` : `Подключено Telegram-каналов · ${count}`);
        void syncScheduledSources();
      },
    });
  } else if (page === "scheduled-search") {
    closeScheduledSources = renderScheduledSources({...context, settings, returnFocusKey,
      addedSourceKey, sectionNavigation, onImported: refreshScheduledVacancies,
      onAnalysisChanged: syncScheduledSources,
      onScanComplete({source, found, imported, linkedinReady, error}) {
        // CAPTCHA already has a dedicated notification, including for background checks.
        if (["hh", "linkedin"].includes(source.provider) && error?.includes("CAPTCHA")) return;
        const title = error ? ["Ошибка проверки источника", "Source check reported an error"]
          : ["Проверка источника завершена", "Source check complete"];
        const name = lang => source.name || scheduledQueryLabel(source, lang);
        const detail = [
          [name("ru"), found != null && `Найдено — ${found}`, imported != null && `Добавлено — ${imported}`,
            linkedinReady && `На проверку — ${linkedinReady}`, error && providerError(error, "ru")],
          [name("en"), found != null && `Found — ${found}`, imported != null && `Added — ${imported}`,
            linkedinReady && `Ready for review — ${linkedinReady}`, error && providerError(error, "en")],
        ].map(parts => parts.filter(Boolean).join(" · "));
        notifyCollection({title, detail, open: () => !error && linkedinReady
          ? openTaskPage("linkedin-inbox", source.id) : openTaskPage("scheduled-search")});
      },
      openSettings: () => navigate("settings", "ai"),
      openLinkedInInbox: id => navigate("linkedin-inbox", id)});
  } else if (page === "linkedin-inbox") {
    renderLinkedInInbox({...context, refresh, back: () => navigate("scheduled-search")}, id);
  } else if (page === "catalog") {
    renderCatalog({...context, back: () => navigate("settings", "jobassist"), async afterBatchImport() {
      await refreshImportedVacancies();
      refreshHome?.(true);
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
      openExperience: tab => navigate("experience", tab), openSettings: () => navigate("settings", "ai"),
      onReply({id, failed, hasDraft, error}) {
        notifyCollection({title: failed ? ["Не удалось получить ответ в чате с ИИ", "AI chat could not get a reply"]
          : hasDraft ? ["В чате об опыте готов черновик", "Draft ready in experience chat"]
            : ["Новый ответ в чате с ИИ", "New reply in AI chat"],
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
    onAnalysisChanged: () => void invoke("invalidate_search_analysis").catch(showError),
    focusAi: id === "ai", onCheckUpdates: updates.open, onBackup: backups.open,
    focusJobAssist: id === "jobassist", openJobAssist: () => navigate("catalog"),
    focusGmail: id === "gmail", syncGmail, openGmail: () => navigate("gmail"),
    focusHh: id === "hh", registerHhRefresh, openTracker: backToApplications,
    focusLinkedIn: id === "linkedin", openLinkedInIntake: () => navigate("intake", "linkedin"),
    openLinkedInSearch: () => navigate("source-directory", null, {initialProvider: "linkedin"}),
    onHhChange(state, error) {
      if (revision !== collectionRevision) return;
      if (error) return reportHhError(error, revision);
      updateHhViews(state);
      if (!isCurrent()) refreshHh?.(state);
    },
    focusTranscription: id === "transcription",
    focusRecording: id === "recording",
    onWhisperInstallComplete(succeeded) {
      taskNotifications.push({title: succeeded ? ["Whisper установлен", "Whisper installed"]
        : ["Не удалось установить Whisper", "Could not install Whisper"], collection: false,
      open() {
        if (page === "settings") {
          byId("settings-tab-ai")?.click();
          focusTaskSection("settings-whisper-title");
        } else navigate("settings", "transcription");
      }});
    },
  }).then(reload => { if (isCurrent()) refreshGmail = reload; }).catch(showError);
  else if (page === "companies") renderCompanies({...context, company: id, state: companiesView,
    back: () => navigate("companies")}).catch(showError);
  else if (page === "vacancy") showVacancy(context, id).catch(showError);
  else if (page === "chat") renderChat({...context, id,
    onReply({failed, title, company, error}) {
      notifyCollection({title: failed ? ["Не удалось получить ответ по вакансии", "Vacancy chat could not get a reply"]
        : ["Новый ответ в чате по вакансии", "New reply in vacancy chat"],
      detail: [title, company, error].filter(Boolean).join(" · "), open: () => openTaskPage("chat", id)});
    },
  }).catch(showError);
  else if (page === "interview") {
    renderInterview({...context, id, exampleKey, initialSection: interviewSection, interviewGeneration,
      loadExamples: async () => (await loadReport(id, lang)).getElementById("interview-examples"),
      getAiPreferences: () => settings.aiPreferences,
      openSettings: () => navigate("settings", "ai"),
      openTranscriptionSettings: () => navigate("settings", "transcription"),
      openRecordingSettings: () => navigate("settings", "recording"),
      registerInterviewClose(close) { closeInterview = close; },
      setDraftPending(pending) { if (isCurrent()) interviewDraftPending = pending; },
      setInterviewWritePending(pending) { if (isCurrent()) interviewWritePending = pending; },
      setRecordingPending(pending) { if (isCurrent()) callRecordingPending = pending; },
      onScreeningTaskComplete({kind, succeeded, vacancyTitle, company}) {
        const title = kind === "analysis" ? (succeeded ? ["Анализ HR-скрининга готов", "HR screening analysis ready"]
          : ["Не удалось проанализировать HR-скрининг", "Could not analyze the HR screening"])
          : (succeeded ? ["Расшифровка записи готова", "Recording transcription ready"]
            : ["Не удалось расшифровать запись", "Could not transcribe the recording"]);
        notifyCollection({title, detail: [vacancyTitle, company].filter(Boolean).join(" · "), open: () => openInterviewSection(id, "screening")});
      },
      onSaved: refreshReminders,
      openApplication: () => openApplication(id),
    }).catch(showError);
  }
  else if (page === "report") showReport(context, id).catch(showError);
  else if (page === "documents") {
    documentsView = new AbortController();
    withLibrary(view => renderDocuments(id, {...view, openVersionId: versionId,
      workspace: documentWorkspace, signal: documentsView.signal, notice,
      back: id == null ? () => navigate("profile") : originBack}))
      .catch(showError);
  } else if (page === "profile" || page === "applications") {
    let profileOffer;
    withLibrary(view => renderWorkspace(next, {...view, notice, applicationView, initialVacancyId,
      offerSearch(profile, canLeave, focus) {
        profileOffer?.remove();
        if (!searchProfile(profile)) return;
        profileOffer = searchOffer(profile, canLeave);
        content.prepend(profileOffer);
        if (focus) profileOffer.querySelector("button").focus();
      },
      refresh: async () => {
        if (next === "profile") void sidebarAccount.refresh();
        await refresh();
      },
      onTrackerChange: refreshReminders,
      openDocuments: (id, versionId) => navigate("documents", id, {versionId}),
      loadReplies: () => invoke("application_replies"),
      initialHhThread: hhThread, registerHhRefresh,
      loadHhState: () => invoke("browser_state"),
      syncHh: async () => {
        try { return await syncHh(isCurrent); }
        catch (error) {
          if (!isCurrent()) await reportHhError(error, revision);
          throw error;
        }
      },
      openHhVacancy: (vacancyId, externalId) => navigate("vacancy", vacancyId, {hhThread: externalId}),
    }))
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
  } else if (["vacancies", "experience-gaps"].includes(view)) {
    label = t("vacancies");
    sections = [
      ["vacancies", lang === "en" ? "Collection" : "Коллекция"],
      ["experience-gaps", t("experienceGaps")],
    ];
  } else if (["scheduled-search", "source-directory"].includes(view)) {
    label = t("scheduledSearch");
    sections = [
      ["scheduled-search", lang === "en" ? "Sources" : "Источники"],
      ["source-directory", lang === "en" ? "Channel directory" : "Каталог каналов"],
    ];
  } else if (["applications", "auto-apply", "gmail"].includes(view)) {
    label = t("applications");
    sections = [
      ["applications", lang === "en" ? "Tracker" : "Трекер"],
      ["auto-apply", lang === "en" ? "Automatic applications" : "Автоотклики"],
      ["gmail", "Gmail"],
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
  return navigation;
}

function showCollection({content, toolbar, isCurrent, lang, returnFocusId, openCompany, openVacancy}) {
  const menu = createVacancyAddMenu({lang, add: () => edit("vacancies"), paste: () => navigate("intake"),
    importFile: () => importCollection("vacancy")});
  closeVacancyMenu = menu.close;
  toolbar.append(node("h1", t("vacancies")), menu.element);
  const collection = createVacancyCollection({lang, layout: settings.vacancyLayout, filters: vacancyFilters,
    viewState: vacancyCollectionView, invoke, isCurrent, onError: error => message("error", String(error)),
    open: openVacancy, openCompany, onLayoutChange: layout => settings.setVacancyLayout(layout)});
  content.append(collection.element);
  reloadVacancyCollection = collection.reload;
  return reloadVacancyCollection(returnFocusId);
}
async function refreshScheduledVacancies() {
  await refresh();
  refreshHome?.(true);
  if (page === "vacancies") await reloadVacancyCollection?.();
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
        detail: [`Добавлено — ${imported}`, `Added — ${imported}`], open: () => navigate("vacancies")});
      for (const {id, name, count} of linkedinReady) {
        notifyCollection({title: ["Новые вакансии LinkedIn на проверку", "New LinkedIn vacancies ready for review"],
          detail: [`${name || "Рекомендации LinkedIn"} · Новых — ${count}`, `${name || "LinkedIn recommendations"} · New — ${count}`], open: () => navigate("linkedin-inbox", id)});
      }
      if (imported) await refreshScheduledVacancies();
    } catch (error) {
      console.error(error);
    }
  }));
  if (!document.hidden) refreshHome?.();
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
    library = {...library, vacancyCount: Math.max(0, library.vacancyCount - 1), vacancies: library.vacancies.filter(vacancy => vacancy.id !== id)};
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
  const menu = createVacancyMenu({label: t("vacancyActions"), caption: "…",
    controls: [button(t("edit"), () => edit("vacancies", item)), removal.trigger]});
  closeVacancyMenu = menu.close;
  const tracker = node("button", null, "primary");
  tracker.type = "button";
  tracker.id = "track-current";
  setApplicationAction(tracker, item);
  actions.append(tracker, menu.element);
  const heading = vacancyHeading(item, lang, context.openCompany);
  toolbar.append(heading, actions);
  const analysisPanel = createVacancyAnalysis({...context, item, sources, analysis,
    async onSaved() {
      await refresh();
      if (isCurrent()) navigate("vacancy", id);
    }});
  content.append(vacancyDetail({...item, publicationHistory: history}, sources, lang, analysisPanel, invoke), removal.dialog);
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
async function showReport({content, toolbar, back, backLabel, isCurrent, lang, openVacancy, openCompany}, id) {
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
  const roleTitle = main.querySelector("h1");
  const company = main.querySelector(".company");
  heading.append(vacancyContext({id, title: roleTitle?.textContent, company: company?.textContent}, {openVacancy, openCompany}));
  roleTitle?.remove();
  company?.remove();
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
  if (skills.querySelector(".requirements li")) onboarding.viewReport(library.caseCount > 0);
  const sources = await invoke("vacancy_sources", {id});
  if (!isCurrent()) return;
  for (const source of sources.filter(s => s.description || s.url)) {
    const original = node("details", null, "card report-source");
    original.append(node("summary", t("vacancyOriginal")), vacancyText("p", source.description, {invoke, lang}),
      vacancySourceLine(source, {invoke, lang}));
    content.append(original);
  }
  await renderFit({content, invoke, lang, id, isCurrent});
}
async function edit(kind, item = {}, snapshot) {
  let parents;
  if (kind === "cases") {
    const current = generation;
    snapshot ??= {caseDetails: {}};
    try { parents = await loadExperienceParents(invoke, lang, snapshot.caseDetails[item?.id]); }
    catch (error) { if (generation === current) message("error", String(error)); return; }
    if (generation !== current || editor.open) return;
  }
  item ??= {};
  editKind = kind;
  editId = item.id ?? null;
  existingUnspecified = editId != null && item.skills?.length === 0;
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
  else readDetails = editCaseDetails(byId("case-context"), byId("case-reflection"), snapshot, item.id, lang, parents);
  picker.reset(item.skills || [], invoke);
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
  onNoticeChange(release) {
    taskNotifications.setUpdate(release && {version: release.version,
      open() {
        if (callRecordingPending) { notice(t("finishScreeningRecording")); return; }
        if (interviewWritePending) { notice(t("waitInterviewWrite")); return; }
        release.open();
      }});
  },
});
localizePage(lang);
void sidebarAccount.refresh({reset: true});
void invoke("set_tray_language", {language: lang}).catch(console.error);
function changeLanguage(value) {
  lang = value;
  localStorage.setItem("careerassist.language", lang);
  localizePage(lang);
  sidebarAccount.render();
  taskNotifications.refreshLanguage();
  void invoke("set_tray_language", {language: lang}).catch(console.error);
  updates.render();
  showReminders();
  navigate(page, page === "settings" ? null : activeId, {versionId: activeVersion});
  focusSelect(byId("settings-language"));
}
const initialLibrary = refresh();
initialLibrary.then(async () => {
  if (!generation) {
    const guide = await onboarding.shouldOpen(library, () => invoke("onboarding_has_saved_workspace"))
      .catch(error => { console.error(error); return false; });
    if (!generation) {
      if (guide) onboarding.start();
      navigate(guide ? "onboarding" : "home");
    }
  }
  return refreshReminders();
}).catch(e => message("error", String(e)));
updates.checkInBackground();
setInterval(updates.checkInBackground, 6 * 60 * 60 * 1000);
syncScheduledSources();
setInterval(syncScheduledSources, 30_000);
exchangeV3.onImported = refreshScheduledVacancies;
void exchangeV3.refresh().catch(() => {});
const prepareCatalogRestore = startCatalogExchange({
  invoke,
  async onImported() {
    await refresh();
    refreshHome?.(true);
    if (page === "vacancies") await reloadVacancyCollection?.();
  },
  onComplete({added, published}, error) {
    taskNotifications.push({
      title: error ? ["Ошибка обмена с jobAssist", "jobAssist exchange error"]
        : ["Обмен с jobAssist завершён", "jobAssist exchange complete"],
      detail: error ? [providerError(error, "ru"), providerError(error, "en")]
        : [`Добавлено — ${added} · Опубликовано — ${published}`, `Added — ${added} · Published — ${published}`],
      open: () => openTaskPage("catalog"),
    });
  },
});

function refreshOpenTracker() {
  if (page === "applications" && !document.querySelector('.application-editor:not([hidden]), .application-task[open], .application-agenda[aria-busy="true"]')) {
    navigate("applications");
  }
}

const syncGmail = gmailSync(invoke, count => {
  taskNotifications.push({title: ["Ответы из Gmail", "Replies from Gmail"],
    detail: [`Новых ответов — ${count}`, `New replies — ${count}`], open: () => navigate("applications")});
  refreshOpenTracker();
  refreshHome?.(true);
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

function updateHhViews(state) {
  if (!state.changed) return;
  refreshScheduledVacancies().catch(console.error);
  refreshReminders();
  if (page === "vacancy" && state.items.some(item => item.vacancyId === activeId)) {
    refreshVacancyApplication().catch(console.error);
  }
}

async function syncHh(isCurrent) {
  const scheduled = !isCurrent;
  const revision = collectionRevision;
  const state = await invoke(scheduled ? "browser_tick" : "browser_sync");
  if (!state || revision !== collectionRevision) return state;
  updateHhViews(state);
  if (scheduled || !isCurrent()) refreshHh?.(state);
  if (scheduled && state.changed) {
    taskNotifications.push({title: ["Обновления на hh.ru", "hh.ru updates"],
      detail: [`Обновлено откликов — ${state.changed}`, `Applications updated — ${state.changed}`],
      open: () => openTaskPage("applications")});
  }
  return state;
}

async function reportHhError(error, revision) {
  if (revision !== collectionRevision) return;
  const refreshView = refreshHh;
  if (refreshView) {
    const cached = await invoke("browser_state", {summaryOnly: page === "settings"}).catch(() => null);
    if (revision !== collectionRevision) return;
    // Settings loads only connection metadata. Never replace the tracker's
    // conversations with that summary when switching views during a request.
    if (refreshView === refreshHh) return refreshView(cached, error);
  }
  if (String(error).includes("CAPTCHA")) return;
  taskNotifications.push({title: ["Не удалось проверить hh.ru", "Could not check hh.ru"],
    detail: [providerError(error, "ru"), providerError(error, "en")], open: () => navigate("settings", "hh")});
}

async function checkHh() {
  const revision = collectionRevision;
  let delay = 30_000;
  try {
    await syncHh();
  } catch (error) {
    if (revision !== collectionRevision) return;
    delay = 10 * 60 * 1000;
    await reportHhError(error, revision);
  } finally {
    // A cheap local check. Rust launches Chromium only after ten minutes and explicit opt-in.
    setTimeout(checkHh, delay);
  }
}
checkHh();

function setApplicationAction(control, {id, tracked}) {
  control.textContent = t(tracked ? "openApplication" : "addApplication");
  control.onclick = tracked ? () => navigate("interview", id)
    : () => navigate("applications", null, {initialVacancyId: id});
}

async function refreshVacancyApplication() {
  const [item] = await invoke("vacancy_cards", {id: activeId});
  if (page !== "vacancy" || item?.id !== activeId) return;
  const tracker = byId("track-current");
  if (tracker) setApplicationAction(tracker, item);
  const identity = byId("toolbar").querySelector(".vacancy-identity");
  if (item.applied && identity && !identity.querySelector(".vacancy-applied")) {
    identity.append(appliedBadge(lang));
  }
}

async function refreshAfterApplication() {
  await Promise.all([refreshScheduledVacancies(), refreshReminders()]);
  refreshOpenTracker();
  if (page === "vacancy") await refreshVacancyApplication();
}

function startApplicationScheduler(channel, command) {
  let notified = false;
  let running = false;
  async function tick() {
    if (running) return;
    running = true;
    try {
      const sent = await invoke(command, {options: vacancyAnalysisOptions(settings.aiPreferences), language: lang});
      if (sent > 0) await refreshAfterApplication();
      if (page === "auto-apply") await refreshAutoApplyView?.(channel);
      const telegram = channel === "telegram";
      const unified = channel === "unified";
      const pending = await invoke("apply_review_pending", unified ? {telegram, unified} : {telegram});
      if (pending && !notified && page !== "auto-apply") {
        taskNotifications.push({title: ["Отклики ждут подтверждения", "Applications awaiting approval"],
          detail: unified ? ["Gmail и сайты", "Gmail and websites"] : telegram ? "Telegram" : "hh.ru", open: () => openTaskPage("auto-apply")});
      }
      notified = pending;
    } catch (cause) {
      if (page === "auto-apply") message("error", providerError(cause, lang));
      else console.error(cause);
    } finally {
      running = false;
    }
  }
  tick();
  setInterval(tick, 30_000);
}
startApplicationScheduler("external", "external_apply_tick");
startApplicationScheduler("telegram", "telegram_apply_tick");
startApplicationScheduler("unified", "unified_apply_tick");

const backups = bindBackupDialog({
  byId, invoke, notice, t,
  async beforeRestore() {
    await documentWorkspace.settleWrites();
    await Promise.all([prepareCatalogRestore(), exchangeV3.prepareRestore()]);
  },
  afterExport() {
    taskNotifications.push({title: [text("ru", "backupSaved"), text("en", "backupSaved")], collection: false});
  },
  async afterRestore() {
    companiesView = {};
    // Clear old cards before reloading so a failed read cannot reopen an outdated record.
    void sidebarAccount.refresh({reset: true});
    library = {vacancyCount: 0, vacancies: [], caseCount: 0, skillCount: 0};
    experienceCaseView.id = experienceCaseView.reveal = applicationView.id = null;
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
    await catalogExchange(invoke).restore();
    try {
      await refresh();
      navigate("vacancies");
      await refreshReminders();
    } catch (error) {
      message("error", t("reloadFailed") + " " + String(error));
    }
  }
});
