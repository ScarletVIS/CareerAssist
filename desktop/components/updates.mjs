const deferredKey = "careerassist.deferredUpdate";

// Only create known elements. The publisher's Markdown is untrusted text.
function appendInline(block, text) {
  let offset = 0;
  for (const match of text.matchAll(/\*\*([^*]+)\*\*|`([^`]+)`/g)) {
    const element = block.ownerDocument.createElement(match[1] ? "strong" : "code");
    element.textContent = match[1] ?? match[2];
    block.append(text.slice(offset, match.index), element);
    offset = match.index + match[0].length;
  }
  block.append(text.slice(offset));
}

function renderNotes(container, source) {
  container.replaceChildren();
  container.scrollTop = 0;
  const append = (parent, tag) => {
    const child = parent.ownerDocument.createElement(tag);
    parent.append(child);
    return child;
  };
  let list, paragraph;
  for (const line of source.split(/\r?\n/)) {
    const heading = /^#{1,6}\s+(.+)/.exec(line);
    const bullet = /^[-*+]\s+(.+)/.exec(line);
    if (!bullet) list = null;
    if (heading || bullet || !line.trim()) paragraph = null;
    if (heading) {
      appendInline(append(container, "h3"), heading[1]);
    } else if (bullet) {
      list ??= append(container, "ul");
      appendInline(append(list, "li"), bullet[1]);
    } else if (line.trim()) {
      if (paragraph) paragraph.append("\n");
      paragraph ??= append(container, "p");
      appendInline(paragraph, line);
    }
  }
}

export function bindUpdateDialog({byId, invoke, storage, t, language, onNoticeChange}) {
  const dialog = byId("update-dialog");
  const close = byId("close-update");
  let pinnedVersion = null;
  let phase = "idle", installed = "", update = null, error = "", deferred = "";
  try { deferred = storage.getItem(deferredKey) || ""; } catch { /* Storage may be unavailable. */ }

  function render() {
    const available = update ? t("availableVersion") + " " + update.version : "";
    const version = update && update.version !== deferred ? update.version : null;
    if (version !== pinnedVersion) {
      pinnedVersion = version;
      onNoticeChange?.(version ? {version, open: () => showAvailable(version)} : null);
    }
    byId("update-current").textContent = installed ? t("currentVersion") + " " + installed : "";

    const status = {
      idle: "", checking: t("checkingUpdate"), current: t("upToDate"), unconfigured: t("noUpdateChannel"),
      available, confirm: available + ". " + t("beforeUpdate"), installing: t("installingUpdate"),
      checkFailed: t("checkUpdateFailed"), installFailed: t("installUpdateFailed"),
    };
    const notes = byId("update-notes");
    const english = update?.notes?.trim();
    const russian = update?.notesRu?.trim();
    const source = language() === "ru" ? russian || english : english || russian;
    notes.hidden = !source || phase !== "available";
    byId("update-heading").textContent = t(notes.hidden ? "updates" : "whatsNew");
    byId("update-status").textContent = status[phase];
    if (!notes.hidden && dialog.open) renderNotes(notes, source);
    const diagnostic = byId("update-error");
    const [ru, en] = error.split(" / ");
    diagnostic.textContent = en && /[а-яё]/iu.test(ru) ? (language() === "en" ? en : ru) : error;
    diagnostic.hidden = !error;
    byId("prepare-update").hidden = byId("defer-update").hidden = phase !== "available";
    byId("retry-update").hidden = !["checkFailed", "installFailed", "unconfigured", "current"].includes(phase);
    byId("confirm-update").hidden = phase !== "confirm";
    close.disabled = phase === "installing";
  }

  async function check() {
    if (["checking", "confirm", "installing"].includes(phase)) return;
    phase = "checking";
    error = "";
    render();
    try {
      const result = await invoke("check_update");
      installed = result.currentVersion;
      update = result.configured ? result.update : null;
      phase = !result.configured ? "unconfigured" : update ? "available" : "current";
    } catch (cause) {
      update = null;
      error = cause instanceof Error ? cause.message : String(cause);
      phase = "checkFailed";
    }
    render();
  }

  function showAvailable(version) {
    if (!update || version !== pinnedVersion || dialog.open) return false;
    dialog.showModal();
    render();
    return true;
  }

  function open() {
    if (!dialog.open) dialog.showModal();
    return check();
  }
  byId("retry-update").onclick = check;
  byId("defer-update").onclick = () => {
    if (phase !== "available") return;
    deferred = update.version;
    try { storage.setItem(deferredKey, deferred); } catch { /* Keep the choice for this session. */ }
    dialog.close();
    render();
  };
  byId("prepare-update").onclick = () => {
    if (phase !== "available") return;
    phase = "confirm";
    render();
    close.focus();
  };
  byId("confirm-update").onclick = async () => {
    if (phase !== "confirm") return;
    phase = "installing";
    render();
    try {
      await invoke("install_update", {version: update.version});
      // Native installation owns the restart. Keep the action locked until then.
    } catch (cause) {
      update = null;
      error = cause instanceof Error ? cause.message : String(cause);
      phase = "installFailed";
      render();
    }
  };
  close.onclick = () => { if (phase !== "installing") dialog.close(); };
  dialog.addEventListener("cancel", event => { if (phase === "installing") event.preventDefault(); });
  dialog.addEventListener("close", () => {
    if (phase === "confirm") phase = "available";
    render();
  });
  return {open, render, checkInBackground: () => { if (!dialog.open) return check(); }};
}
