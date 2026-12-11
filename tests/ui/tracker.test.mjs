import test from "node:test";
import assert from "node:assert/strict";
import {applicationHistory, deadlineStatus} from "../../desktop/components/workspace.mjs";

test("deadline badges follow the local calendar across leap day and midnight", () => {
  const evening = new Date(2028, 1, 29, 23, 59);
  assert.equal(deadlineStatus("2028-02-29", "applied", evening), "today");
  assert.equal(deadlineStatus("2028-02-28", "planned", evening), "overdue");
  assert.equal(deadlineStatus("2028-03-01", "interview", evening), null);
  assert.equal(deadlineStatus("2028-02-29", "interview", new Date(2028, 2, 1)), "overdue");
  assert.equal(deadlineStatus("2028-02-29", "closed", evening), null);
  assert.equal(deadlineStatus(null, "offer", evening), null);
});

test("history links the sent version even when the application status stayed the same", () => {
  const update = {vacancyId: 1, occurredAt: 10, status: "applied"};
  const resume = {id: 42, vacancyId: 1, sentAt: 10, kind: "resume"};
  const letter = {id: 47, vacancyId: 1, sentAt: 30, kind: "letter"};
  const other = {id: 43, vacancyId: 2, sentAt: 20, kind: "resume"};
  const history = applicationHistory([update], [resume, other, letter]);
  assert.deepEqual(history.get(1), [
    {time: 30, version: letter}, {time: 10, version: resume}, {time: 10, event: update},
  ]);
  assert.deepEqual(history.get(2), [{time: 20, version: other}]);
});
