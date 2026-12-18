import assert from "node:assert/strict";
import test from "node:test";
import {applicationCommands} from "../../desktop/components/application-errors.mjs";

function desktop(handler, language = "ru") {
  const events = {};
  const calls = [];
  const host = {
    __TAURI__: {core: {async invoke(name, args) {
      calls.push([name, args]);
      return handler(name, args);
    }}},
    addEventListener(name, listener) { events[name] = listener; },
  };
  return {...applicationCommands(host, () => language), events, calls};
}

test("command errors reach logs before localization without request data, even when logging fails", async () => {
  const {invoke, calls} = desktop(name => {
    if (name === "report_application_error") throw Error("Log unavailable");
    throw "Введите название вакансии.";
  }, "en");
  const draft = {item: {title: "private"}};
  await assert.rejects(invoke("save_vacancy", draft), cause => cause === "Enter a vacancy title.");
  assert.deepEqual(calls, [["save_vacancy", draft], ["report_application_error",
    {operation: "save_vacancy", reason: "Введите название вакансии."}]]);
});

test("browser installation and broken diagnostic commands cannot recurse", async () => {
  const {invoke, calls} = desktop(() => { throw "failure"; });
  for (const name of ["browser_install", "diagnostic_logs", "clear_diagnostic_logs", "report_application_error"]) {
    await assert.rejects(invoke(name), cause => cause === "failure");
  }
  assert.equal(calls.length, 4);
});

test("success is transparent and a partial search reports the error without its vacancies", async () => {
  const partial = {rows: ["private"], message: "HTTP 503"};
  const {invoke, calls} = desktop(name => name === "job_board_vacancies" ? partial : 5);
  assert.equal(await invoke("save_case"), 5);
  assert.equal(await invoke("job_board_vacancies"), partial);
  assert.deepEqual(calls.slice(2), [["report_application_error", {operation: "job_board_vacancies", reason: "HTTP 503"}]]);
});

test("uncaught UI errors never transmit the stack or original message", () => {
  const {events, calls, reportRenderError} = desktop(() => {});
  reportRenderError("localized IPC error");
  reportRenderError(new RangeError("private"));
  events.error({error: new TypeError("private")});
  events.unhandledrejection({reason: new ReferenceError("private")});
  assert.deepEqual(calls.map(([, event]) => event), [
    {operation: "render_page", reason: "RangeError"},
    {operation: "window_error", reason: "TypeError"},
    {operation: "unhandled_rejection", reason: "ReferenceError"},
  ]);
});

test("a stalled log cannot suppress the command error", {timeout: 2000}, async () => {
  const {invoke} = desktop(name => {
    if (name === "report_application_error") return new Promise(() => {});
    throw "Original failure";
  });
  await assert.rejects(invoke("save_profile"), cause => cause === "Original failure");
});
