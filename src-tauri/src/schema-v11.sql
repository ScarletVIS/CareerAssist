CREATE TABLE linkedin_search (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  input TEXT NOT NULL,
  interval_minutes INTEGER NOT NULL CHECK(interval_minutes BETWEEN 30 AND 10080),
  result_limit INTEGER NOT NULL CHECK(result_limit BETWEEN 1 AND 100),
  enabled INTEGER NOT NULL CHECK(enabled IN (0, 1)),
  next_at INTEGER NOT NULL,
  last_error TEXT,
  revision INTEGER NOT NULL DEFAULT 0,
  checkpoint TEXT NOT NULL DEFAULT '[]',
  staged TEXT NOT NULL DEFAULT '[]'
);
CREATE INDEX linkedin_search_due ON linkedin_search(next_at, id) WHERE enabled=1;

CREATE TABLE linkedin_search_post (
  id INTEGER PRIMARY KEY,
  search_id INTEGER NOT NULL REFERENCES linkedin_search(id) ON DELETE CASCADE,
  url TEXT NOT NULL,
  has_description INTEGER NOT NULL CHECK(has_description IN (0, 1)),
  dismissed INTEGER NOT NULL DEFAULT 0 CHECK(dismissed IN (0, 1)),
  draft TEXT NOT NULL,
  UNIQUE(search_id, url)
);
CREATE INDEX linkedin_search_inbox ON linkedin_search_post(search_id, id DESC) WHERE dismissed=0;

CREATE TABLE linkedin_cooldown (
  id INTEGER PRIMARY KEY CHECK(id=1),
  blocked_until INTEGER NOT NULL
);
INSERT INTO linkedin_cooldown(id, blocked_until) VALUES(1, 0);

PRAGMA user_version = 11;
