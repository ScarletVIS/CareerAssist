CREATE TABLE interview_screening (
  vacancy_id INTEGER PRIMARY KEY REFERENCES application(vacancy_id) ON DELETE CASCADE,
  revision TEXT NOT NULL DEFAULT (lower(hex(randomblob(16)))),
  transcript TEXT NOT NULL,
  analysis TEXT
);

CREATE TABLE collection_restore_state (
  singleton INTEGER PRIMARY KEY CHECK(singleton=1),
  revision TEXT NOT NULL DEFAULT (lower(hex(randomblob(16))))
);
INSERT INTO collection_restore_state(singleton) VALUES (1);

PRAGMA user_version = 19;
