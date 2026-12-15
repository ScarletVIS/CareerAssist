-- Derived from the original, reviewed and shared posting snapshots. The same
-- posting may already be attached to several local cards in older profiles.
CREATE TABLE vacancy_exchange_key (
    kind TEXT NOT NULL CHECK (kind IN ('url', 'description')),
    value TEXT NOT NULL,
    vacancy_id INTEGER NOT NULL REFERENCES vacancy(id) ON DELETE CASCADE,
    PRIMARY KEY (kind, value, vacancy_id)
) WITHOUT ROWID;
CREATE INDEX vacancy_exchange_owner ON vacancy_exchange_key(vacancy_id);
PRAGMA user_version = 25;
