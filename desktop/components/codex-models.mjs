import {setSelectOptions} from "./paged-select.mjs";

// Codex model/list exposes only an opaque cursor. Reopening the same picker
// should not restart the CLI for pages that were already shown.
export function showCodexModels(select, invoke, first, {value, automatic, lang, label, onMissing}) {
  const seen = new Set();
  const pages = new Map();
  let complete = first && first.before == null;
  let pinned;
  function rows(items) {
    const entries = [];
    for (const {id, displayName} of items) {
      if (seen.has(id)) continue;
      seen.add(id);
      if (pinned?.[0] === id) pinned[1] = displayName || id;
      else entries.push([id, displayName || id]);
    }
    return entries;
  }
  function check() {
    if (first) onMissing(Boolean(complete && select.value && !seen.has(select.value)));
  }
  async function load(before) {
    const page = await invoke("ai_codex_models", {before});
    if (pages.has(page.before)) throw Error("Repeated model cursor");
    const entries = rows(page.items);
    if (page.before == null) {
      complete = true;
      check();
    }
    return {entries, before:page.before, more:page.before != null};
  }
  const source = first?.before ? {
    before:first.before,
    readOnly:true,
    load(_query, before) {
      if (!pages.has(before)) {
        pages.set(before, load(before).catch(error => {
          pages.delete(before);
          throw error;
        }));
      }
      return pages.get(before);
    },
  } : undefined;
  const entries = [["", automatic], ...rows(first?.items ?? [])];
  if (value && !seen.has(value)) {
    pinned = [value, value];
    entries.splice(1, 0, pinned);
  }
  setSelectOptions(select, entries, {value, label, lang, source});
  check();
  return check;
}
