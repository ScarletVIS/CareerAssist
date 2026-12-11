CREATE TABLE vacancy_search (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  provider TEXT NOT NULL CHECK(provider IN ('hh', 'geekjob', 'getmatch')),
  input TEXT NOT NULL,
  contact TEXT CHECK((provider='hh') = (contact IS NOT NULL)),
  interval_minutes INTEGER NOT NULL CHECK(interval_minutes BETWEEN 30 AND 10080),
  result_limit INTEGER NOT NULL CHECK(result_limit BETWEEN 1 AND 100),
  enabled INTEGER NOT NULL CHECK(enabled IN (0, 1)),
  next_at INTEGER NOT NULL,
  last_error TEXT,
  revision INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX vacancy_search_due ON vacancy_search(provider, next_at, id) WHERE enabled=1;

CREATE TABLE vacancy_search_post (
  id INTEGER PRIMARY KEY,
  search_id INTEGER NOT NULL REFERENCES vacancy_search(id) ON DELETE CASCADE,
  url TEXT NOT NULL,
  draft TEXT,
  UNIQUE(search_id, url)
);
CREATE INDEX vacancy_search_inbox ON vacancy_search_post(search_id, id DESC) WHERE draft IS NOT NULL;

CREATE TABLE vacancy_source_cooldown (
  provider TEXT PRIMARY KEY CHECK(provider IN ('hh', 'geekjob', 'getmatch')),
  blocked_until INTEGER NOT NULL
);
INSERT INTO vacancy_source_cooldown(provider, blocked_until)
  VALUES ('hh', 0), ('geekjob', 0), ('getmatch', 0);

PRAGMA user_version = 12;
