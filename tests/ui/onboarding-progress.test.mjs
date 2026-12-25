import {test} from "node:test";
import assert from "node:assert/strict";
import {createOnboardingProgress} from "../../desktop/components/onboarding-progress.mjs";

const empty = {vacancies: [], caseCount: 0, skillCount: 0};
const noWorkspace = async () => false;
const unexpectedRead = () => assert.fail("Startup should use the saved guide status or the existing library");

function memoryStorage() {
  const data = new Map();
  return {getItem: key => data.get(key) ?? null, setItem: (key, value) => data.set(key, value)};
}

test("первые шаги автоматически открываются только для новой пустой коллекции", async () => {
  const progress = createOnboardingProgress(memoryStorage());
  assert.equal(await progress.shouldOpen(empty, noWorkspace), true);
  assert.equal(await progress.shouldOpen({...empty, vacancies: [{id: 1}]}, unexpectedRead), false);
  assert.equal(await progress.shouldOpen(empty, async () => true), false);
});

test("незавершённый сценарий возобновляется, а просмотр отчёта с кейсом сохраняет прогресс", async () => {
  const storage = memoryStorage();
  const populated = {...empty, vacancies: [{id: 1, skills: ["SQL"]}], caseCount: 1};
  const firstRun = createOnboardingProgress(storage);
  firstRun.start();
  firstRun.viewReport(false);
  const resumed = createOnboardingProgress(storage);
  assert.equal(resumed.reportViewed, false);
  assert.equal(await resumed.shouldOpen(populated, unexpectedRead), true);
  resumed.viewReport(true);
  const completed = createOnboardingProgress(storage);
  assert.equal(completed.reportViewed, true);
  assert.equal(await completed.shouldOpen(populated, unexpectedRead), false);
});

test("переход к вакансиям запоминается и не блокирует ручное прохождение", async () => {
  const storage = memoryStorage();
  createOnboardingProgress(storage).dismiss();
  const dismissed = createOnboardingProgress(storage);
  assert.equal(await dismissed.shouldOpen(empty, unexpectedRead), false);
  dismissed.viewReport(true);
  assert.equal(createOnboardingProgress(storage).reportViewed, true);
});
