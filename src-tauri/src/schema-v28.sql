ALTER TABLE vacancy_search ADD COLUMN catalog_cursor TEXT NOT NULL DEFAULT '';
PRAGMA user_version = 28;
