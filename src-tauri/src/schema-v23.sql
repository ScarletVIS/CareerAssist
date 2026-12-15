CREATE TABLE external_apply_rule (
    singleton INTEGER PRIMARY KEY CHECK(singleton=1),
    enabled INTEGER NOT NULL DEFAULT 0 CHECK(enabled IN (0,1)),
    revision INTEGER NOT NULL DEFAULT 0,
    search_id INTEGER REFERENCES vacancy_search(id) ON DELETE SET NULL,
    resume_id INTEGER REFERENCES document_version(id) ON DELETE SET NULL,
    origins TEXT NOT NULL DEFAULT '[]',
    daily_limit INTEGER NOT NULL DEFAULT 5 CHECK(daily_limit BETWEEN 1 AND 200),
    name TEXT NOT NULL DEFAULT '',
    email TEXT NOT NULL DEFAULT '',
    letter TEXT NOT NULL DEFAULT ''
);
INSERT INTO external_apply_rule(singleton) VALUES(1);

CREATE TABLE external_apply_job (
    hh_url TEXT PRIMARY KEY NOT NULL,
    search_id INTEGER NOT NULL,
    draft TEXT NOT NULL,
    status TEXT NOT NULL CHECK(status IN ('queued','checking','deferred','hhOnly','skipped','pending','sent','uncertain')),
    attempt INTEGER NOT NULL DEFAULT 0,
    next_at INTEGER NOT NULL DEFAULT 0,
    attempted_at INTEGER NOT NULL DEFAULT (unixepoch()),
    destination TEXT,
    message TEXT NOT NULL DEFAULT ''
);
CREATE INDEX external_apply_queue ON external_apply_job(search_id,status,next_at);
CREATE INDEX external_apply_daily ON external_apply_job(attempted_at)
    WHERE status IN ('pending','sent','uncertain');
CREATE UNIQUE INDEX external_apply_destination ON external_apply_job(destination)
    WHERE status IN ('pending','sent','uncertain');

-- Only postings newly discovered under the active schedule enter the submission queue.
CREATE TRIGGER queue_external_apply AFTER INSERT ON vacancy_search_post
WHEN NEW.draft IS NOT NULL AND EXISTS (
    SELECT 1 FROM external_apply_rule r JOIN vacancy_search s ON r.search_id=s.id
    WHERE r.enabled=1 AND r.resume_id IS NOT NULL AND s.id=NEW.search_id
      AND s.provider='hh' AND s.enabled=1 AND s.stopped=0)
BEGIN
    INSERT INTO external_apply_job(hh_url,search_id,draft,status)
    VALUES(NEW.url,NEW.search_id,NEW.draft,'queued') ON CONFLICT(hh_url) DO NOTHING;
END;

-- The legacy schedule editor permits changing the query on the same source ID.
CREATE TRIGGER refresh_external_apply_query AFTER UPDATE OF input ON vacancy_search
WHEN NEW.input <> OLD.input AND EXISTS(SELECT 1 FROM external_apply_rule WHERE search_id=NEW.id)
BEGIN
    UPDATE external_apply_rule SET revision=revision+1 WHERE search_id=NEW.id;
    DELETE FROM external_apply_job WHERE search_id=NEW.id AND status IN ('queued','checking','deferred');
END;

PRAGMA user_version = 23;
