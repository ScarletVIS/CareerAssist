import {createRewriteState} from "./ai-draft.mjs";

const prefix = "careerassist.documentWorkspace.";

function restoreEditor(data) {
  if (!data || !["resume", "letter"].includes(data.kind)) return null;
  if (data.step === "cases" && Array.isArray(data.caseIds)) {
    return {step: "cases", kind: data.kind, caseIds: data.caseIds.filter(Number.isSafeInteger)};
  }
  if (data.step !== "text" || typeof data.body !== "string" || !Array.isArray(data.sources)) return null;
  const sources = data.sources.filter(source => Number.isSafeInteger(source?.id) && typeof source.title === "string");
  const suggestion = typeof data.suggestion === "string" ? data.suggestion : "";
  const issues = suggestion && Array.isArray(data.skipped) ? data.skipped
    .filter(item => typeof item?.reason === "string" && Number.isInteger(item.source))
    .map(({source, reason}) => ({title: sources[source]?.title ?? "", reason})) : [];
  return {step: "text", kind: data.kind, body: data.body, sources, rewrite: createRewriteState(data.body, suggestion, issues)};
}

export function createDocumentWorkspace(storage) {
  const entries = new Map();
  const keyFor = vacancyId => `${prefix}${vacancyId ?? "general"}`;

  function open(vacancyId) {
    const key = keyFor(vacancyId);
    if (entries.has(key)) return entries.get(key);
    let saved;
    try { saved = JSON.parse(storage.getItem(key)); }
    catch { /* Keep the current session usable if storage is unavailable. */ }
    const state = {
      editor: restoreEditor(saved?.editor),
      showDraft: saved?.showDraft !== false,
      versionId: Number.isSafeInteger(saved?.versionId) ? saved.versionId : null,
      write: null,
      persist() {
        if (entries.get(key) !== state) return true;
        const {editor, versionId} = state;
        const record = editor?.step === "text"
          ? {step: editor.step, kind: editor.kind, body: editor.body, sources: editor.sources, suggestion: editor.rewrite.proposal,
            // Persist only local source references and reason codes alongside
            // a usable proposal. Never store provider errors or rejected text.
            skipped: editor.rewrite.proposal ? editor.rewrite.issues.map(({title, reason}) => ({
              source: editor.sources.findIndex(item => item.title === title), reason,
            })) : []}
          : editor;
        try {
          if (record || versionId != null) storage.setItem(key, JSON.stringify({editor: record, versionId, showDraft: state.showDraft}));
          else storage.removeItem(key);
          return true;
        } catch { return false; }
      },
    };
    entries.set(key, state);
    return state;
  }

  function remove(vacancyId) {
    const key = keyFor(vacancyId);
    entries.delete(key);
    try { storage.removeItem(key); }
    catch { /* The deleted vacancy cannot reopen this draft. */ }
  }

  function clear() {
    entries.clear();
    try {
      for (let index = storage.length - 1; index >= 0; index--) {
        const key = storage.key(index);
        if (key?.startsWith(prefix)) storage.removeItem(key);
      }
    } catch { /* Storage must not block reloading a restored collection. */ }
  }

  function settleWrites() {
    return Promise.allSettled([...entries.values()].map(state => state.write).filter(Boolean));
  }

  return {open, remove, clear, settleWrites};
}
