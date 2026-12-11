CREATE TABLE application_deadline (
  vacancy_id INTEGER PRIMARY KEY REFERENCES application(vacancy_id) ON DELETE CASCADE,
  due_date TEXT NOT NULL
);
CREATE TABLE application_event (
  id INTEGER PRIMARY KEY,
  vacancy_id INTEGER NOT NULL REFERENCES application(vacancy_id) ON DELETE CASCADE,
  occurred_at INTEGER NOT NULL DEFAULT (unixepoch()),
  status TEXT NOT NULL CHECK(status IN ('planned','applied','interview','offer','closed')),
  next_action TEXT NOT NULL,
  due_date TEXT
);
CREATE INDEX application_event_vacancy ON application_event(vacancy_id, id);
