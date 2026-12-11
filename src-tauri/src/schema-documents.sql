CREATE TABLE document_version (
    id INTEGER PRIMARY KEY,
    vacancy_id INTEGER NOT NULL REFERENCES vacancy(id),
    kind TEXT NOT NULL CHECK(kind IN ('resume', 'letter')),
    body TEXT NOT NULL CHECK(length(trim(body)) > 0),
    sent_at INTEGER CHECK(sent_at > 0)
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
