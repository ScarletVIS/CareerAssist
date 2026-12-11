CREATE TABLE vacancy_intake (
  vacancy_id INTEGER PRIMARY KEY REFERENCES vacancy(id) ON DELETE CASCADE,
  title TEXT NOT NULL,
  company TEXT NOT NULL,
  skills TEXT NOT NULL,
  description TEXT NOT NULL,
  url TEXT NOT NULL
);
CREATE UNIQUE INDEX intake_url ON vacancy_intake(url) WHERE url <> '';
CREATE UNIQUE INDEX intake_block ON vacancy_intake(title, company, skills, description) WHERE url = '';
PRAGMA user_version = 5;
