CREATE TABLE vacancy (
  id INTEGER PRIMARY KEY,
  title TEXT NOT NULL,
  company TEXT NOT NULL
);
CREATE TABLE story (
  id INTEGER PRIMARY KEY,
  title TEXT NOT NULL,
  action TEXT NOT NULL,
  result TEXT NOT NULL
);
CREATE TABLE skill (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL,
  normalized TEXT NOT NULL UNIQUE
);
CREATE TABLE vacancy_skill (
  vacancy_id INTEGER NOT NULL REFERENCES vacancy(id),
  skill_id INTEGER NOT NULL REFERENCES skill(id),
  PRIMARY KEY(vacancy_id, skill_id)
);
CREATE TABLE story_skill (
  story_id INTEGER NOT NULL REFERENCES story(id),
  skill_id INTEGER NOT NULL REFERENCES skill(id),
  PRIMARY KEY(story_id, skill_id)
);
PRAGMA user_version = 1;
