ALTER TABLE linkedin_cooldown ADD COLUMN rate_limit_streak INTEGER NOT NULL DEFAULT 0
  CHECK(rate_limit_streak IN (0, 1, 2, 3, 4, 5));

PRAGMA user_version = 30;
