-- Each take keeps the original transcript, independent of subsequent answer edits.
-- Like rehearsal audio, it stays local and is excluded from portable JSON backups.
CREATE TABLE interview_take (
    id INTEGER PRIMARY KEY AUTOINCREMENT CHECK (id BETWEEN 1 AND 9007199254740991),
    vacancy_id INTEGER NOT NULL REFERENCES interview_preparation(vacancy_id) ON DELETE CASCADE,
    question_index INTEGER NOT NULL CHECK (question_index BETWEEN 0 AND 12),
    path TEXT NOT NULL,
    transcript TEXT NOT NULL,
    created_at INTEGER NOT NULL DEFAULT (unixepoch()),
    -- Canonical WAV, 44-byte header and 32,000 bytes of PCM per second.
    seconds INTEGER GENERATED ALWAYS AS ((length(wav) - 44 + 31999) / 32000) STORED,
    wav BLOB NOT NULL CHECK (length(wav) BETWEEN 46 AND 19200044 AND length(wav) % 2 = 0)
);
CREATE INDEX interview_take_history ON interview_take(vacancy_id, id DESC);
PRAGMA user_version = 45;
