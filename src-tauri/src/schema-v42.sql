ALTER TABLE external_apply_rule ADD COLUMN interval_minutes INTEGER NOT NULL DEFAULT 0
    CHECK (interval_minutes BETWEEN 0 AND 10080);
ALTER TABLE telegram_apply_rule ADD COLUMN interval_minutes INTEGER NOT NULL DEFAULT 0
    CHECK (interval_minutes BETWEEN 0 AND 10080);

-- Keep the previous selection, including paused schedules. Never enroll other searches on upgrade.
CREATE TABLE external_apply_search (
    search_id INTEGER PRIMARY KEY REFERENCES vacancy_search(id) ON DELETE CASCADE
);
INSERT INTO external_apply_search(search_id)
    SELECT s.id FROM external_apply_rule r JOIN vacancy_search s ON s.id=r.search_id
    WHERE s.provider='hh';

DROP TRIGGER queue_external_apply;
DROP TRIGGER refresh_external_apply_query;

DELETE FROM external_apply_job WHERE status IN ('queued','checking','deferred')
    AND search_id NOT IN (SELECT search_id FROM external_apply_search);

CREATE TRIGGER queue_external_apply AFTER INSERT ON vacancy_search_post
WHEN NEW.draft IS NOT NULL AND EXISTS (
    SELECT 1 FROM external_apply_rule r
    JOIN external_apply_search a ON a.search_id=NEW.search_id
    JOIN vacancy_search s ON s.id=a.search_id
    WHERE r.enabled=1 AND r.resume_id IS NOT NULL AND s.provider='hh' AND s.enabled=1 AND s.stopped=0)
BEGIN
    INSERT INTO external_apply_job(hh_url,search_id,draft,status)
    VALUES(NEW.url,NEW.search_id,NEW.draft,'queued') ON CONFLICT(hh_url) DO NOTHING;
END;

CREATE TRIGGER refresh_external_apply_query AFTER UPDATE OF input ON vacancy_search
WHEN NEW.input<>OLD.input AND EXISTS(SELECT 1 FROM external_apply_search WHERE search_id=NEW.id)
BEGIN
    UPDATE external_apply_rule SET revision=revision+1;
    DELETE FROM external_apply_job WHERE search_id=NEW.id AND status IN ('queued','checking','deferred');
END;

CREATE TRIGGER remove_external_apply_search BEFORE DELETE ON vacancy_search
WHEN EXISTS(SELECT 1 FROM external_apply_search WHERE search_id=OLD.id)
BEGIN
    UPDATE external_apply_rule SET revision=revision+1,
        enabled=enabled AND EXISTS(SELECT 1 FROM external_apply_search WHERE search_id<>OLD.id);
    DELETE FROM external_apply_job WHERE search_id=OLD.id AND status IN ('queued','checking','deferred');
END;

PRAGMA user_version = 42;
