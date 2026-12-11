CREATE TABLE experience_entry (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  kind TEXT NOT NULL CHECK(kind IN ('workplace','project','achievement')),
  title TEXT NOT NULL,
  description TEXT NOT NULL,
  company TEXT NOT NULL,
  role TEXT NOT NULL,
  employment TEXT NOT NULL,
  work_format TEXT NOT NULL,
  start_month TEXT NOT NULL,
  end_month TEXT NOT NULL,
  ongoing INTEGER NOT NULL CHECK(ongoing IN (0,1)),
  team_size INTEGER CHECK(team_size > 0),
  workplace_id INTEGER REFERENCES experience_entry(id) ON DELETE SET NULL,
  project_id INTEGER REFERENCES experience_entry(id) ON DELETE SET NULL,
  CHECK(workplace_id IS NULL OR kind IN ('project','achievement')),
  CHECK(project_id IS NULL OR kind = 'achievement'),
  CHECK(project_id IS NULL OR workplace_id IS NULL)
);
CREATE TABLE experience_skill (
  entry_id INTEGER NOT NULL REFERENCES experience_entry(id) ON DELETE CASCADE,
  skill_id INTEGER NOT NULL REFERENCES skill(id),
  PRIMARY KEY(entry_id, skill_id)
);
CREATE INDEX experience_skill_by_skill ON experience_skill(skill_id);
CREATE TABLE story_detail (
  story_id INTEGER PRIMARY KEY REFERENCES story(id) ON DELETE CASCADE,
  workplace_id INTEGER REFERENCES experience_entry(id) ON DELETE SET NULL,
  project_id INTEGER REFERENCES experience_entry(id) ON DELETE SET NULL,
  kind TEXT NOT NULL,
  importance INTEGER CHECK(importance BETWEEN 1 AND 5),
  problem TEXT NOT NULL,
  mistake TEXT NOT NULL,
  lesson TEXT NOT NULL,
  CHECK(project_id IS NULL OR workplace_id IS NULL)
);
