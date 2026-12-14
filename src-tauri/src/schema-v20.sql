CREATE TABLE interview_audio (
  id INTEGER PRIMARY KEY AUTOINCREMENT CHECK (id BETWEEN 1 AND 9007199254740991),
  vacancy_id INTEGER NOT NULL REFERENCES application(vacancy_id) ON DELETE CASCADE,
  created_at INTEGER NOT NULL DEFAULT (unixepoch()),
  interrupted INTEGER NOT NULL CHECK (interrupted IN (0, 1)),
  wav BLOB NOT NULL CHECK (typeof(wav) = 'blob' AND length(wav) BETWEEN 45 AND 134217728)
);
CREATE INDEX interview_audio_application ON interview_audio (vacancy_id, id DESC);

PRAGMA user_version = 20;
