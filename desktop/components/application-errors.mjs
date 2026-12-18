import {localizeError} from "../i18n.mjs";

const excluded = new Set(["diagnostic_logs", "clear_diagnostic_logs", "report_application_error", "browser_install"]);

// Keep the reporting path independent of invoke() so a broken log cannot recurse.
// Never send request arguments, response bodies, stacks or page contents.
export function applicationCommands(host, language) {
  const call = (command, args) => host.__TAURI__.core.invoke(command, args);
  async function report(operation, reason) {
    let timeout;
    try {
      await Promise.race([
        call("report_application_error", {operation, reason}),
        new Promise(resolve => { timeout = setTimeout(resolve, 300); }),
      ]);
    } catch { /* Preserve the original failure even if diagnostics are unavailable. */ }
    finally { clearTimeout(timeout); }
  }
  function interfaceError(operation, error) {
    const type = error instanceof Error ? error.name : "";
    return report(operation, ["TypeError", "ReferenceError", "SyntaxError", "RangeError", "QuotaExceededError"]
      .includes(type) ? type : "Error");
  }
  host.addEventListener("error", event => {
    void interfaceError("window_error", event.error);
  });
  host.addEventListener("unhandledrejection", event => {
    // Rejections from Tauri are already logged before localization below.
    if (event.reason instanceof Error) void interfaceError("unhandled_rejection", event.reason);
  });
  async function invoke(command, args) {
    let result;
    try {
      result = await call(command, args);
    } catch (cause) {
      if (!excluded.has(command)) {
        const reason = cause instanceof Error ? cause.message : cause;
        await report(command, typeof reason === "string" && reason.length <= 2048 ? reason : "");
      }
      throw localizeError(language(), cause);
    }
    // These searches can return rows from earlier pages together with a failure.
    if ((command === "job_board_vacancies" || command === "linkedin_browser_vacancies")
        && typeof result?.message === "string" && result.message) {
      await report(command, result.message.slice(0, 2048));
    }
    return result;
  }
  function reportRenderError(error) {
    if (error instanceof Error) void interfaceError("render_page", error);
  }
  return {invoke, reportRenderError};
}
