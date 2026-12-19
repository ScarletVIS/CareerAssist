-- Keep foreign keys enabled while replacing the provider constraints. Dropping
-- vacancy_search cascades to the queue and clears the selected hh.ru rule.
CREATE TEMP TABLE saved_search_posts AS SELECT * FROM vacancy_search_post;
CREATE TEMP TABLE saved_apply_search AS SELECT search_id FROM external_apply_rule;
DROP TRIGGER queue_external_apply;

CREATE TABLE vacancy_search_v41 (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  provider TEXT NOT NULL CHECK(provider IN ('hh','geekjob','getmatch','talanto','himalayas','greenhouse','lever','ashby')),
  input TEXT NOT NULL,
  contact TEXT CHECK((provider='hh') = (contact IS NOT NULL)),
  interval_minutes INTEGER NOT NULL CHECK(interval_minutes BETWEEN 30 AND 10080),
  result_limit INTEGER NOT NULL CHECK(result_limit BETWEEN 1 AND 100),
  enabled INTEGER NOT NULL CHECK(enabled IN (0, 1)),
  next_at INTEGER NOT NULL,
  last_error TEXT,
  revision INTEGER NOT NULL DEFAULT 0,
  name TEXT NOT NULL DEFAULT '',
  stopped INTEGER NOT NULL DEFAULT 0 CHECK(stopped IN (0, 1)),
  last_run INTEGER,
  last_added INTEGER CHECK(last_added >= 0),
  last_found INTEGER CHECK(last_found >= 0),
  filter TEXT NOT NULL DEFAULT '',
  catalog_cursor TEXT NOT NULL DEFAULT ''
);
INSERT INTO vacancy_search_v41 SELECT * FROM vacancy_search;
UPDATE sqlite_sequence SET seq=MAX(seq,COALESCE((SELECT seq FROM sqlite_sequence WHERE name='vacancy_search'),0))
  WHERE name='vacancy_search_v41';
DROP TABLE vacancy_search;
ALTER TABLE vacancy_search_v41 RENAME TO vacancy_search;
CREATE INDEX vacancy_search_due ON vacancy_search(provider, next_at, id) WHERE enabled=1;
UPDATE external_apply_rule SET search_id=(SELECT search_id FROM saved_apply_search);
INSERT INTO vacancy_search_post SELECT * FROM saved_search_posts;
DROP TABLE saved_apply_search;
DROP TABLE saved_search_posts;

-- Restore the v23 triggers after copying posts so old listings never trigger applications.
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

ALTER TABLE vacancy_source_cooldown RENAME TO vacancy_source_cooldown_v40;
CREATE TABLE vacancy_source_cooldown (
  provider TEXT PRIMARY KEY CHECK(provider IN ('hh','geekjob','getmatch','talanto','himalayas','greenhouse','lever','ashby')),
  blocked_until INTEGER NOT NULL
);
INSERT INTO vacancy_source_cooldown SELECT provider,blocked_until FROM vacancy_source_cooldown_v40;
INSERT OR IGNORE INTO vacancy_source_cooldown VALUES ('himalayas',0);
DROP TABLE vacancy_source_cooldown_v40;

DROP VIEW archived_vacancy;
ALTER TABLE vacancy_inbox RENAME TO vacancy_inbox_v40;
CREATE TABLE vacancy_inbox (
  vacancy_id INTEGER PRIMARY KEY REFERENCES vacancy(id) ON DELETE CASCADE,
  provider TEXT NOT NULL CHECK(provider IN ('linkedin','hh','geekjob','getmatch','talanto','himalayas','telegram','greenhouse','lever','ashby')),
  status TEXT NOT NULL DEFAULT 'new' CHECK(status IN ('new','favorite','hidden'))
);
INSERT INTO vacancy_inbox SELECT vacancy_id,provider,status FROM vacancy_inbox_v40;
DROP TABLE vacancy_inbox_v40;

CREATE VIEW archived_vacancy AS
    SELECT a.vacancy_id FROM vacancy_age a
    WHERE added_at <= unixepoch() - 30*86400
      AND NOT EXISTS (SELECT 1 FROM vacancy_inbox i WHERE i.vacancy_id=a.vacancy_id AND i.status='favorite')
      AND NOT EXISTS (SELECT 1 FROM application t WHERE t.vacancy_id=a.vacancy_id)
      AND NOT EXISTS (SELECT 1 FROM document_version d WHERE d.vacancy_id=a.vacancy_id AND d.sent_at IS NOT NULL);

CREATE INDEX inbox_status ON vacancy_inbox(status, vacancy_id DESC);

-- Group previously imported RSS listings with the new job board in the source filter.
UPDATE vacancy_listing SET source_key='himalayas'
WHERE source='himalayas.app' OR source GLOB '*.himalayas.app';
PRAGMA user_version = 41;
