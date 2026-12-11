CREATE TABLE fit_profile (
  id INTEGER PRIMARY KEY REFERENCES profile(id) CHECK (id = 1),
  conditions TEXT NOT NULL
);
CREATE TABLE fit_vacancy (
  vacancy_id INTEGER PRIMARY KEY REFERENCES vacancy(id) ON DELETE CASCADE,
  conditions TEXT NOT NULL
);
