-- Local cache, deliberately outside collection exports and manual tracker history.
CREATE TABLE hh_connection (
    singleton INTEGER PRIMARY KEY CHECK(singleton=1),
    profile TEXT NOT NULL,
    automatic INTEGER NOT NULL CHECK(automatic IN (0,1)),
    read_messages INTEGER NOT NULL CHECK(read_messages IN (0,1)),
    needs_login INTEGER NOT NULL CHECK(needs_login IN (0,1)),
    last_sync INTEGER NOT NULL,
    partial INTEGER NOT NULL CHECK(partial IN (0,1))
);

-- Keep a retryable cleanup record if the process exits after the transaction
-- or Chromium still holds files open when the app removes the old profile.
CREATE TABLE hh_retired_profile (
    profile TEXT PRIMARY KEY NOT NULL
);
CREATE TRIGGER retire_hh_profile_on_disconnect AFTER DELETE ON hh_connection
BEGIN
    INSERT OR IGNORE INTO hh_retired_profile(profile) VALUES(OLD.profile);
END;
CREATE TRIGGER retire_hh_profile_on_change AFTER UPDATE OF profile ON hh_connection
WHEN NEW.profile <> OLD.profile
BEGIN
    INSERT OR IGNORE INTO hh_retired_profile(profile) VALUES(OLD.profile);
END;

CREATE TABLE hh_thread (
    external_id TEXT PRIMARY KEY NOT NULL,
    hh_vacancy_id TEXT NOT NULL,
    vacancy_id INTEGER REFERENCES vacancy(id) ON DELETE SET NULL,
    title TEXT NOT NULL,
    company TEXT NOT NULL,
    status TEXT NOT NULL,
    updated_at INTEGER NOT NULL DEFAULT (unixepoch())
);
CREATE INDEX hh_thread_vacancy ON hh_thread(vacancy_id);

CREATE TABLE hh_status_event (
    id INTEGER PRIMARY KEY,
    thread_id TEXT NOT NULL REFERENCES hh_thread(external_id) ON DELETE CASCADE,
    status TEXT NOT NULL,
    observed_at INTEGER NOT NULL DEFAULT (unixepoch())
);
CREATE INDEX hh_status_history ON hh_status_event(thread_id, id);

CREATE TABLE hh_message (
    id INTEGER PRIMARY KEY,
    thread_id TEXT NOT NULL REFERENCES hh_thread(external_id) ON DELETE CASCADE,
    message_id TEXT NOT NULL,
    author TEXT NOT NULL,
    body TEXT NOT NULL,
    displayed_time TEXT NOT NULL,
    UNIQUE (thread_id, message_id)
);
CREATE INDEX hh_message_order ON hh_message(thread_id, id);

CREATE TRIGGER clear_hh_on_restore AFTER UPDATE OF revision ON collection_restore_state
WHEN NEW.revision <> OLD.revision
BEGIN
    DELETE FROM hh_thread;
    DELETE FROM hh_connection;
END;
PRAGMA user_version = 32;
