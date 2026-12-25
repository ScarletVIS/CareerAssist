CREATE TABLE rehearsal_session (
    id INTEGER PRIMARY KEY AUTOINCREMENT CHECK (id BETWEEN 1 AND 9007199254740991),
    vacancy_id INTEGER NOT NULL REFERENCES vacancy(id) ON DELETE CASCADE,
    mode TEXT NOT NULL CHECK (mode IN ('hr','technical','strict','free','debrief')),
    title TEXT NOT NULL,
    revision TEXT NOT NULL DEFAULT (lower(hex(randomblob(16)))),
    updated_at INTEGER NOT NULL DEFAULT (unixepoch())
);
CREATE INDEX rehearsal_history ON rehearsal_session(vacancy_id,updated_at DESC,id DESC);

CREATE TABLE rehearsal_turn (
    session_id INTEGER NOT NULL REFERENCES rehearsal_session(id) ON DELETE CASCADE,
    position INTEGER NOT NULL CHECK (position >= 0),
    body TEXT NOT NULL,
    reply TEXT NOT NULL,
    saved INTEGER NOT NULL CHECK (saved IN (0,1)),
    PRIMARY KEY(session_id,position)
);

-- Keep recordings out of text history and portable JSON backups.
CREATE TABLE rehearsal_audio (
    session_id INTEGER NOT NULL,
    position INTEGER NOT NULL,
    seconds INTEGER NOT NULL CHECK (seconds BETWEEN 1 AND 600),
    wav BLOB NOT NULL CHECK (length(wav) BETWEEN 45 AND 19204096),
    PRIMARY KEY(session_id,position),
    FOREIGN KEY(session_id,position) REFERENCES rehearsal_turn(session_id,position) ON DELETE CASCADE
);
PRAGMA user_version = 44;
