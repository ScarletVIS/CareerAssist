const deferredKey = "careerassist.deferredUpdate";

export function bindUpdateDialog({byId, invoke, storage, t, language, onAvailable}) {
  const dialog = byId("update-dialog");
  const close = byId("close-update");
  const announcedVersions = new Set();
  let phase = "idle", installed = "", update = null, error = "", deferred = "";
  try { deferred = storage.getItem(deferredKey) || ""; } catch { /* Storage may be unavailable. */ }

  function render() {
    const available = update ? t("availableVersion") + " " + update.version : "";
    const showNotice = !!update && update.version !== deferred && !dialog.open;
    byId("update-notification").hidden = !showNotice;
    byId("update-announcement").textContent = showNotice ? available : "";
    byId("update-current").textContent = installed ? t("currentVersion") + " " + installed : "";

    const status = {
      idle: "", checking: t("checkingUpdate"), current: t("upToDate"), unconfigured: t("noUpdateChannel"),
      available, confirm: available + ". " + t("beforeUpdate"), installing: t("installingUpdate"),
      checkFailed: t("checkUpdateFailed"), installFailed: t("installUpdateFailed"),
    };
    byId("update-status").textContent = status[phase];
    const notes = byId("update-notes");
    notes.textContent = update?.notes || "";
    notes.hidden = !notes.textContent || phase !== "available";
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
    const version = update?.version;
    if (version && version !== deferred && !announcedVersions.has(version)) {
      announcedVersions.add(version);
      onAvailable?.({version, open: () => version !== deferred && showAvailable(version)});
    }
  }

  function showAvailable(version) {
    if (!update || version !== update.version || dialog.open) return false;
    dialog.showModal();
    render();
    return true;
  }

  byId("check-updates").onclick = () => {
    if (!dialog.open) dialog.showModal();
    return check();
  };
  byId("view-update").onclick = () => showAvailable(update?.version);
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
  return {render, checkInBackground: () => { if (!dialog.open) return check(); }};
}
