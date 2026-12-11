ALTER TABLE fit_vacancy ADD COLUMN description TEXT NOT NULL DEFAULT ''
  CHECK(length(description) <= 2000);
PRAGMA user_version = 7;
