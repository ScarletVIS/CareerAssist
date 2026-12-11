CREATE TABLE vacancy_analysis (
  vacancy_id INTEGER PRIMARY KEY REFERENCES vacancy(id) ON DELETE CASCADE,
  analysis TEXT NOT NULL
);

CREATE TABLE telegram_channel (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  channel TEXT NOT NULL UNIQUE,
  interval_minutes INTEGER NOT NULL,
  filter TEXT NOT NULL,
  enabled INTEGER NOT NULL,
  last_checked INTEGER,
  last_error TEXT,
  revision INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE telegram_channel_post (
  channel_id INTEGER NOT NULL REFERENCES telegram_channel(id) ON DELETE CASCADE,
  url TEXT NOT NULL,
  post_id INTEGER NOT NULL,
  title TEXT NOT NULL,
  description TEXT NOT NULL,
  body_key TEXT,
  dismissed INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (channel_id, url)
);
CREATE UNIQUE INDEX telegram_pending_body ON telegram_channel_post(body_key) WHERE body_key IS NOT NULL;
CREATE INDEX telegram_channel_inbox ON telegram_channel_post(channel_id, dismissed, post_id DESC);
CREATE INDEX telegram_channel_post_url ON telegram_channel_post(url);

CREATE TABLE vacancy_intake_key (
  kind TEXT NOT NULL CHECK (kind IN ('telegram', 'description')),
  value TEXT NOT NULL,
  vacancy_id INTEGER NOT NULL REFERENCES vacancy_intake(vacancy_id) ON DELETE CASCADE,
  PRIMARY KEY (kind, value, vacancy_id)
) WITHOUT ROWID;
CREATE INDEX vacancy_intake_key_owner ON vacancy_intake_key(vacancy_id);
CREATE INDEX intake_reviewed_url ON vacancy_intake(reviewed_url) WHERE reviewed_url <> '';

PRAGMA user_version = 10;
