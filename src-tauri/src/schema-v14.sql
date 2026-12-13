ALTER TABLE linkedin_search ADD COLUMN name TEXT NOT NULL DEFAULT '';
ALTER TABLE linkedin_search ADD COLUMN stopped INTEGER NOT NULL DEFAULT 0 CHECK(stopped IN (0, 1));
ALTER TABLE linkedin_search ADD COLUMN last_run INTEGER;
ALTER TABLE linkedin_search ADD COLUMN last_added INTEGER CHECK(last_added >= 0);

ALTER TABLE vacancy_search ADD COLUMN name TEXT NOT NULL DEFAULT '';
ALTER TABLE vacancy_search ADD COLUMN stopped INTEGER NOT NULL DEFAULT 0 CHECK(stopped IN (0, 1));
ALTER TABLE vacancy_search ADD COLUMN last_run INTEGER;
ALTER TABLE vacancy_search ADD COLUMN last_added INTEGER CHECK(last_added >= 0);

ALTER TABLE telegram_channel ADD COLUMN name TEXT NOT NULL DEFAULT '';
ALTER TABLE telegram_channel ADD COLUMN stopped INTEGER NOT NULL DEFAULT 0 CHECK(stopped IN (0, 1));
ALTER TABLE telegram_channel ADD COLUMN last_run INTEGER;
ALTER TABLE telegram_channel ADD COLUMN last_added INTEGER CHECK(last_added >= 0);
ALTER TABLE telegram_channel ADD COLUMN result_limit INTEGER NOT NULL DEFAULT 100 CHECK(result_limit BETWEEN 1 AND 100);

ALTER TABLE linkedin_search_post ADD COLUMN attempted_at INTEGER;
ALTER TABLE vacancy_search_post ADD COLUMN attempted_at INTEGER;
ALTER TABLE telegram_channel_post ADD COLUMN attempted_at INTEGER;

PRAGMA user_version = 14;
