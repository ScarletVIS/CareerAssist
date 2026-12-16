-- Only the local profile identifier is stored here. The browser owns the session.
CREATE TABLE linkedin_connection (
    singleton INTEGER PRIMARY KEY CHECK(singleton=1),
    profile TEXT NOT NULL,
    needs_login INTEGER NOT NULL CHECK(needs_login IN (0,1))
);

CREATE TABLE linkedin_retired_profile (
    profile TEXT PRIMARY KEY NOT NULL
);
CREATE TRIGGER retire_linkedin_profile_on_disconnect AFTER DELETE ON linkedin_connection
BEGIN
    INSERT OR IGNORE INTO linkedin_retired_profile(profile) VALUES(OLD.profile);
END;
CREATE TRIGGER retire_linkedin_profile_on_change AFTER UPDATE OF profile ON linkedin_connection
WHEN NEW.profile <> OLD.profile
BEGIN
    INSERT OR IGNORE INTO linkedin_retired_profile(profile) VALUES(OLD.profile);
END;

CREATE TRIGGER clear_linkedin_on_restore AFTER UPDATE OF revision ON collection_restore_state
WHEN NEW.revision <> OLD.revision
BEGIN
    DELETE FROM linkedin_connection;
END;
PRAGMA user_version = 33;
