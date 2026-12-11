CREATE TABLE catalog_vacancy (
  site TEXT NOT NULL,
  remote_id INTEGER NOT NULL CHECK(remote_id BETWEEN 1 AND 9007199254740991),
  vacancy_id INTEGER NOT NULL REFERENCES vacancy(id) ON DELETE CASCADE,
  description TEXT NOT NULL,
  url TEXT,
  PRIMARY KEY(site, remote_id),
  UNIQUE(vacancy_id, site)
);

CREATE TABLE publication_pending (
  site TEXT NOT NULL,
  vacancy_id INTEGER NOT NULL REFERENCES vacancy(id) ON DELETE CASCADE,
  description TEXT NOT NULL DEFAULT '' CHECK(length(description) <= 20000),
  claim TEXT NOT NULL DEFAULT (lower(hex(randomblob(16)))),
  PRIMARY KEY(site, vacancy_id)
);

CREATE TABLE vacancy_chat (
  vacancy_id INTEGER PRIMARY KEY REFERENCES vacancy(id) ON DELETE CASCADE,
  revision TEXT NOT NULL DEFAULT (lower(hex(randomblob(16))))
);
CREATE TABLE chat_turn (
  vacancy_id INTEGER NOT NULL REFERENCES vacancy_chat(vacancy_id) ON DELETE CASCADE,
  position INTEGER NOT NULL CHECK(position >= 0),
  question TEXT NOT NULL,
  answer TEXT NOT NULL,
  PRIMARY KEY(vacancy_id, position)
);

-- Rebuild the parent and its child together so foreign keys remain active during migration.
ALTER TABLE document_version RENAME TO document_version_v3;
ALTER TABLE document_source RENAME TO document_source_v3;
DROP INDEX document_vacancy;
CREATE TABLE document_version (
  id INTEGER PRIMARY KEY,
  vacancy_id INTEGER REFERENCES vacancy(id),
  kind TEXT NOT NULL CHECK(kind IN ('resume', 'letter')),
  body TEXT NOT NULL CHECK(length(trim(body)) > 0),
  sent_at INTEGER CHECK(sent_at > 0),
  CHECK(vacancy_id IS NOT NULL OR (kind = 'resume' AND sent_at IS NULL))
);
CREATE INDEX document_vacancy ON document_version(vacancy_id, id);
CREATE TABLE document_source (
  document_id INTEGER NOT NULL REFERENCES document_version(id) ON DELETE CASCADE,
  position INTEGER NOT NULL CHECK(position >= 0),
  story_id INTEGER NOT NULL REFERENCES story(id),
  title TEXT NOT NULL,
  PRIMARY KEY(document_id, position),
  UNIQUE(document_id, story_id)
);
INSERT INTO document_version(id,vacancy_id,kind,body,sent_at)
  SELECT id,vacancy_id,kind,body,sent_at FROM document_version_v3;
INSERT INTO document_source(document_id,position,story_id,title)
  SELECT document_id,position,story_id,title FROM document_source_v3;
DROP TABLE document_source_v3;
DROP TABLE document_version_v3;
PRAGMA user_version = 4;
