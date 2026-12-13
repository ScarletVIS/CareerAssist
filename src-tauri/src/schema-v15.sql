ALTER TABLE linkedin_search ADD COLUMN last_found INTEGER CHECK(last_found >= 0);
ALTER TABLE vacancy_search ADD COLUMN last_found INTEGER CHECK(last_found >= 0);
ALTER TABLE telegram_channel ADD COLUMN last_found INTEGER CHECK(last_found >= 0);

PRAGMA user_version = 15;
