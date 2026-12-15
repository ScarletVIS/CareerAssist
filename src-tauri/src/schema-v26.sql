ALTER TABLE telegram_channel_post ADD COLUMN published_at TEXT;

-- A publication day comes from the source. An undated listing is recorded
-- once, on first observation, even when a schedule checks it every day.
CREATE TABLE vacancy_publication (
    vacancy_id INTEGER NOT NULL REFERENCES vacancy(id) ON DELETE CASCADE,
    source TEXT NOT NULL,
    day TEXT NOT NULL CHECK(length(day)=10),
    confirmed INTEGER NOT NULL CHECK(confirmed IN (0,1)),
    PRIMARY KEY(vacancy_id,source,day)
) WITHOUT ROWID;
CREATE INDEX vacancy_publication_source ON vacancy_publication(source,vacancy_id);
PRAGMA user_version=26;
