CREATE TABLE interview_preparation (
  vacancy_id INTEGER PRIMARY KEY REFERENCES application(vacancy_id) ON DELETE CASCADE,
  revision TEXT NOT NULL DEFAULT (lower(hex(randomblob(16)))),
  questions TEXT NOT NULL
);

PRAGMA user_version = 17;
