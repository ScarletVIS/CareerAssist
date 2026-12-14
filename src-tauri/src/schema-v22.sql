-- Rebuild the tables with provider CHECK constraints and their dependent queue.
ALTER TABLE vacancy_search RENAME TO vacancy_search_v21;
ALTER TABLE vacancy_search_post RENAME TO vacancy_search_post_v21;
DROP INDEX vacancy_search_due;
DROP INDEX vacancy_search_inbox;
CREATE TABLE vacancy_search (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  provider TEXT NOT NULL CHECK(provider IN ('hh','geekjob','getmatch','greenhouse','lever','ashby')),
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
  filter TEXT NOT NULL DEFAULT ''
);
INSERT INTO vacancy_search(id,provider,input,contact,interval_minutes,result_limit,enabled,next_at,
                          last_error,revision,name,stopped,last_run,last_added,last_found)
  SELECT id,provider,input,contact,interval_minutes,result_limit,enabled,next_at,
         last_error,revision,name,stopped,last_run,last_added,last_found FROM vacancy_search_v21;
-- Keep deleted schedule IDs reserved, including when the last schedule was removed.
UPDATE sqlite_sequence SET seq=MAX(seq,COALESCE((SELECT seq FROM sqlite_sequence WHERE name='vacancy_search_v21'),0))
  WHERE name='vacancy_search';
CREATE INDEX vacancy_search_due ON vacancy_search(provider, next_at, id) WHERE enabled=1;
CREATE TABLE vacancy_search_post (
  id INTEGER PRIMARY KEY,
  search_id INTEGER NOT NULL REFERENCES vacancy_search(id) ON DELETE CASCADE,
  url TEXT NOT NULL,
  draft TEXT,
  attempted_at INTEGER,
  UNIQUE(search_id, url)
);
INSERT INTO vacancy_search_post(id,search_id,url,draft,attempted_at)
  SELECT id,search_id,url,draft,attempted_at FROM vacancy_search_post_v21;
CREATE INDEX vacancy_search_inbox ON vacancy_search_post(search_id, id DESC) WHERE draft IS NOT NULL;
DROP TABLE vacancy_search_post_v21;
DROP TABLE vacancy_search_v21;

ALTER TABLE vacancy_source_cooldown RENAME TO vacancy_source_cooldown_v21;
CREATE TABLE vacancy_source_cooldown (
  provider TEXT PRIMARY KEY CHECK(provider IN ('hh','geekjob','getmatch','greenhouse','lever','ashby')),
  blocked_until INTEGER NOT NULL
);
INSERT INTO vacancy_source_cooldown SELECT provider,blocked_until FROM vacancy_source_cooldown_v21;
INSERT OR IGNORE INTO vacancy_source_cooldown VALUES ('greenhouse',0),('lever',0),('ashby',0);
DROP TABLE vacancy_source_cooldown_v21;

ALTER TABLE vacancy_inbox RENAME TO vacancy_inbox_v21;
CREATE TABLE vacancy_inbox (
  vacancy_id INTEGER PRIMARY KEY REFERENCES vacancy(id) ON DELETE CASCADE,
  provider TEXT NOT NULL CHECK(provider IN ('linkedin','hh','geekjob','getmatch','telegram','greenhouse','lever','ashby')),
  status TEXT NOT NULL DEFAULT 'new' CHECK(status IN ('new','favorite','hidden'))
);
INSERT INTO vacancy_inbox SELECT vacancy_id,provider,status FROM vacancy_inbox_v21;
DROP TABLE vacancy_inbox_v21;
PRAGMA user_version = 22;
