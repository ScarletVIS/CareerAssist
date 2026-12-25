-- Existing consent stays scoped to the original two rules. No historical replay.
CREATE TABLE unified_apply_rule (
    singleton INTEGER PRIMARY KEY CHECK(singleton=1),
    test_after_id INTEGER NOT NULL DEFAULT 0,
    dry_run INTEGER NOT NULL DEFAULT 0 CHECK(dry_run IN (0,1)),
    enabled INTEGER NOT NULL DEFAULT 0 CHECK(enabled IN (0,1)),
    revision INTEGER NOT NULL DEFAULT 0,
    config TEXT,
    contacts TEXT,
    resume_id INTEGER REFERENCES document_version(id) ON DELETE SET NULL
);
INSERT INTO unified_apply_rule(singleton) VALUES(1);

CREATE TABLE unified_apply_job (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    provider TEXT NOT NULL CHECK(provider IN ('telegram','geekjob','getmatch','talanto')),
    source_id INTEGER NOT NULL,
    url TEXT NOT NULL,
    draft TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'queued' CHECK(status IN
        ('queued','review','pending','sent','uncertain','skipped','manual','tested')),
    recipient TEXT NOT NULL DEFAULT '',
    message TEXT NOT NULL DEFAULT '',
    attempted_at INTEGER NOT NULL DEFAULT (unixepoch()),
    next_at INTEGER NOT NULL DEFAULT 0,
    review_id TEXT UNIQUE,
    review_data TEXT,
    CHECK((status='review')=(review_id IS NOT NULL AND review_data IS NOT NULL))
);
CREATE INDEX unified_apply_history ON unified_apply_job(attempted_at DESC,id DESC) WHERE status<>'review';
CREATE INDEX unified_apply_queue ON unified_apply_job(status,next_at);
CREATE INDEX unified_apply_daily ON unified_apply_job(attempted_at) WHERE status IN ('pending','sent','uncertain');
CREATE UNIQUE INDEX unified_apply_seen ON unified_apply_job(url);

-- Claims outlive schedules and application restarts, including ambiguous delivery outcomes.
CREATE TABLE apply_claim (
    identity TEXT PRIMARY KEY,
    owner TEXT NOT NULL,
    simulated INTEGER NOT NULL CHECK(simulated IN (0,1))
);
CREATE INDEX apply_claim_owner ON apply_claim(owner);

CREATE TRIGGER queue_unified_search AFTER INSERT ON vacancy_search_post
WHEN NEW.draft IS NOT NULL
BEGIN
    INSERT INTO unified_apply_job(provider,source_id,url,draft)
    SELECT s.provider,s.id,NEW.url,NEW.draft FROM vacancy_search s CROSS JOIN unified_apply_rule r
    WHERE s.id=NEW.search_id AND s.enabled=1 AND s.stopped=0 AND r.enabled=1
        AND s.provider IN ('geekjob','getmatch','talanto')
        AND s.provider IN (SELECT value FROM json_each(r.config,'$.providers'))
    ON CONFLICT DO NOTHING;
END;
CREATE TRIGGER queue_unified_telegram AFTER INSERT ON telegram_channel_post
WHEN NEW.dismissed=0
BEGIN
    INSERT INTO unified_apply_job(provider,source_id,url,draft)
    SELECT 'telegram',c.id,NEW.url,json_object('url',NEW.url,'title',NEW.title,'description',NEW.description,
        'skills',json_array(),'company','')
    FROM telegram_channel c CROSS JOIN unified_apply_rule r
    WHERE c.id=NEW.channel_id AND c.enabled=1 AND c.stopped=0 AND r.enabled=1
        AND 'telegram' IN (SELECT value FROM json_each(r.config,'$.providers'))
    ON CONFLICT DO NOTHING;
END;

CREATE VIEW active_unified_apply AS
    SELECT j.* FROM unified_apply_job j CROSS JOIN unified_apply_rule r
    WHERE r.enabled=1 AND (r.dry_run=1 OR r.resume_id IS NOT NULL)
    AND j.status IN ('queued','review') AND (
      (j.provider='telegram' AND EXISTS(
          SELECT 1 FROM telegram_channel c WHERE c.id=j.source_id AND c.enabled=1 AND c.stopped=0))
      OR EXISTS(SELECT 1 FROM vacancy_search s WHERE s.id=j.source_id AND s.provider=j.provider
          AND s.enabled=1 AND s.stopped=0));

CREATE TRIGGER discard_unified_search AFTER DELETE ON vacancy_search BEGIN
    DELETE FROM unified_apply_job WHERE provider=OLD.provider AND source_id=OLD.id AND status IN ('queued','review');
END;
CREATE TRIGGER discard_unified_telegram AFTER DELETE ON telegram_channel BEGIN
    DELETE FROM unified_apply_job WHERE provider='telegram' AND source_id=OLD.id AND status IN ('queued','review');
END;
CREATE TRIGGER reset_unified_search AFTER UPDATE OF input, filter ON vacancy_search
WHEN NEW.input<>OLD.input OR NEW.filter<>OLD.filter BEGIN
    DELETE FROM unified_apply_job WHERE provider=OLD.provider AND source_id=OLD.id AND status IN ('queued','review');
END;
CREATE TRIGGER reset_unified_telegram AFTER UPDATE OF channel, filter ON telegram_channel
WHEN NEW.channel<>OLD.channel OR NEW.filter<>OLD.filter BEGIN
    DELETE FROM unified_apply_job WHERE provider='telegram' AND source_id=OLD.id AND status IN ('queued','review');
END;
PRAGMA user_version = 47;
