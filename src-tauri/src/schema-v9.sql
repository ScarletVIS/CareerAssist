ALTER TABLE vacancy_intake ADD COLUMN analysis TEXT;
ALTER TABLE vacancy_intake ADD COLUMN reviewed_description TEXT;
ALTER TABLE vacancy_intake ADD COLUMN reviewed_url TEXT;
PRAGMA user_version = 9;
