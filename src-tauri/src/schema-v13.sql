-- Keep an ID referenced by a stale screen or pending command from passing to a new vacancy.
CREATE TABLE vacancy_id_floor (
  singleton INTEGER PRIMARY KEY CHECK(singleton = 1),
  last_deleted_id INTEGER NOT NULL
);
INSERT INTO vacancy_id_floor VALUES (1, 0);
PRAGMA user_version = 13;
