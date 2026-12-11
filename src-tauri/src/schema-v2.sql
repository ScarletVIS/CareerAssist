CREATE TABLE profile (
  id INTEGER PRIMARY KEY CHECK(id = 1),
  name TEXT NOT NULL,
  role TEXT NOT NULL,
  location TEXT NOT NULL,
  work_format TEXT NOT NULL,
  summary TEXT NOT NULL
);
INSERT INTO profile VALUES (1, '', '', '', '', '');

CREATE TABLE profile_skill (
  profile_id INTEGER NOT NULL REFERENCES profile(id),
  skill_id INTEGER NOT NULL REFERENCES skill(id),
  PRIMARY KEY(profile_id, skill_id)
);
CREATE TABLE application (
  vacancy_id INTEGER PRIMARY KEY REFERENCES vacancy(id),
  status TEXT NOT NULL CHECK(status IN ('planned', 'applied', 'interview', 'offer', 'closed')),
  next_action TEXT NOT NULL
);
PRAGMA user_version = 2;
