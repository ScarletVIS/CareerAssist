const storageKey = "careerassist.onboarding";

export function createOnboardingProgress(storage) {
  let stored;
  try { stored = JSON.parse(storage.getItem(storageKey)); }
  catch { /* The guide remains available if preferences cannot be read. */ }
  let status = ["active", "dismissed"].includes(stored?.status) ? stored.status : null;
  let reportViewed = stored?.reportViewed === true;

  function save() {
    try { storage.setItem(storageKey, JSON.stringify({status, reportViewed})); }
    catch { /* Preferences still apply for the current session. */ }
  }

  return {
    get reportViewed() { return reportViewed; },
    async shouldOpen(library, hasSavedWorkspace) {
      if (status === "dismissed") return false;
      if (status === "active") {
        return !(reportViewed && library.cases.length && library.vacancies.some(vacancy => vacancy.skills.length));
      }
      if (library.vacancies.length || library.cases.length || library.skills.length) return false;
      return !await hasSavedWorkspace();
    },
    start() {
      status = "active";
      save();
    },
    viewReport(hasCase) {
      if (reportViewed || !hasCase) return;
      reportViewed = true;
      save();
    },
    dismiss() {
      status = "dismissed";
      save();
    },
  };
}
