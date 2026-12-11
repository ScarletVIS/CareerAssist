ALTER TABLE fit_vacancy ADD COLUMN employment_type TEXT
  CHECK(employment_type IN ('fullTime', 'partTime', 'internship'));
PRAGMA user_version = 8;
