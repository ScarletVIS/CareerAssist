-- Deleted version IDs must not point to newly created documents in a stale screen.
ALTER TABLE document_version RENAME TO document_version_v20;
ALTER TABLE document_source RENAME TO document_source_v20;
DROP INDEX document_vacancy;

CREATE TABLE document_version (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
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
  SELECT id,vacancy_id,kind,body,sent_at FROM document_version_v20;
INSERT INTO document_source(document_id,position,story_id,title)
  SELECT document_id,position,story_id,title FROM document_source_v20;
DROP TABLE document_source_v20;
DROP TABLE document_version_v20;
PRAGMA user_version = 21;
