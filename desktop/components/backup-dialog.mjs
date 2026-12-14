export function bindBackupDialog({byId, invoke, beforeRestore, afterRestore, afterExport, notice, t}) {
  const dialog = byId("backup-dialog");
  const cancel = byId("cancel-backup");
  const confirm = byId("confirm-backup");
  const choose = byId("choose-backup");
  const save = byId("export-backup");
  const error = byId("backup-error");
  let token = null;
  let busy = false;

  function showSelection(preview) {
    token = preview?.token ?? null;
    const confirming = token !== null;
    byId("backup-options").hidden = confirming;
    byId("backup-preview").hidden = !confirming;
    confirm.hidden = !confirming;
    byId("backup-heading").textContent = t(confirming ? "confirmRestore" : "backups");
    cancel.textContent = t(confirming ? "cancel" : "close");
    if (confirming) {
      for (const key of ["vacancies", "cases", "experience", "skills", "applications", "documents"]) {
        byId("backup-" + key).textContent = String(preview[key]);
      }
    }
  }

  async function perform(operation) {
    if (busy) return;
    busy = true;
    error.hidden = true;
    for (const control of [cancel, confirm, choose, save]) control.disabled = true;
    try {
      await operation();
    } catch (cause) {
      error.textContent = String(cause);
      error.hidden = false;
    } finally {
      busy = false;
      for (const control of [cancel, confirm, choose, save]) control.disabled = false;
      if (dialog.open && token !== null) cancel.focus();
    }
  }

  byId("open-backup").onclick = () => {
    if (busy) return;
    showSelection(null);
    error.hidden = true;
    dialog.showModal();
  };
  save.onclick = () => perform(async () => {
    if (await invoke("export_backup")) {
      dialog.close();
      notice(t("backupSaved"));
      afterExport?.();
    }
  });
  choose.onclick = () => perform(async () => {
    const preview = await invoke("choose_backup");
    if (preview) showSelection(preview);
  });
  confirm.onclick = () => perform(async () => {
    if (token === null) return;
    const selectedToken = token;
    try {
      if (beforeRestore) await beforeRestore();
      await invoke("restore_backup", {token: selectedToken});
    } catch (cause) {
      showSelection(null);
      throw cause;
    }
    token = null;
    await afterRestore();
    dialog.close();
    notice(t("restored"));
  });
  cancel.onclick = () => { if (!busy) dialog.close(); };
  dialog.addEventListener("cancel", event => { if (busy) event.preventDefault(); });
  dialog.addEventListener("close", () => showSelection(null));
}
