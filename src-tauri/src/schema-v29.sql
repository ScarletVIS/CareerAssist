-- There was no reliable local insertion time before v29. Give old rows a full grace period.
CREATE TABLE vacancy_age (
    vacancy_id INTEGER PRIMARY KEY REFERENCES vacancy(id) ON DELETE CASCADE,
    added_at INTEGER NOT NULL DEFAULT (unixepoch()) CHECK(added_at > 0)
);
INSERT INTO vacancy_age(vacancy_id) SELECT id FROM vacancy;
CREATE INDEX vacancy_age_by_time ON vacancy_age(added_at);
CREATE TRIGGER record_vacancy_age AFTER INSERT ON vacancy BEGIN
    INSERT INTO vacancy_age(vacancy_id) VALUES (NEW.id);
END;
CREATE VIEW archived_vacancy AS
    SELECT a.vacancy_id FROM vacancy_age a
    WHERE added_at <= unixepoch() - 30*86400
      AND NOT EXISTS (SELECT 1 FROM vacancy_inbox i WHERE i.vacancy_id=a.vacancy_id AND i.status='favorite')
      AND NOT EXISTS (SELECT 1 FROM application t WHERE t.vacancy_id=a.vacancy_id)
      AND NOT EXISTS (SELECT 1 FROM document_version d WHERE d.vacancy_id=a.vacancy_id AND d.sent_at IS NOT NULL);

CREATE INDEX inbox_status ON vacancy_inbox(status, vacancy_id DESC);
CREATE INDEX linkedin_pending_url ON linkedin_search_post(url, has_description DESC, id DESC) WHERE dismissed=0;
CREATE INDEX story_by_skill ON story_skill(skill_id);
CREATE INDEX vacancy_by_skill ON vacancy_skill(skill_id,vacancy_id);

-- Derived data only. A missing row is rebuilt on demand using the shared Rust rules.
CREATE TABLE vacancy_rating (
    vacancy_id INTEGER PRIMARY KEY REFERENCES vacancy(id) ON DELETE CASCADE,
    score INTEGER,
    covered_skills INTEGER NOT NULL,
    work_location TEXT NOT NULL
);
CREATE INDEX vacancy_rank ON vacancy_rating(score DESC,covered_skills DESC,vacancy_id DESC);
CREATE INDEX catalog_apply_url ON catalog_vacancy(url,vacancy_id) WHERE url<>'';
CREATE TABLE vacancy_listing (
    vacancy_id INTEGER PRIMARY KEY REFERENCES vacancy(id) ON DELETE CASCADE,
    company_key TEXT NOT NULL,
    searchable TEXT NOT NULL,
    format TEXT NOT NULL,
    source TEXT NOT NULL,
    kind TEXT NOT NULL,
    source_key TEXT NOT NULL
);
CREATE INDEX listing_company ON vacancy_listing(company_key);
CREATE INDEX listing_source ON vacancy_listing(source,kind);
CREATE INDEX listing_format ON vacancy_listing(format);
CREATE INDEX listing_source_key ON vacancy_listing(source_key);

-- One definition of source precedence for the collection, tracker and detail.
CREATE VIEW vacancy_origin AS
WITH origins AS (
    SELECT v.id, v.title, v.company, COALESCE(i.reviewed_description, i.description) AS intake_description,
           COALESCE(i.reviewed_url, i.url) AS intake_url,
           c.description AS catalog_description, c.url AS catalog_url, c.site,
           CASE
             WHEN i.vacancy_id IS NULL THEN CASE WHEN c.vacancy_id IS NULL THEN 'manual' ELSE 'catalog' END
             WHEN c.vacancy_id IS NULL THEN 'intake'
             WHEN trim(COALESCE(i.reviewed_description, i.description)) <> '' OR
                  (COALESCE(i.reviewed_url, i.url) <> '' AND trim(c.description) = '') THEN 'intake'
             ELSE 'catalog'
           END AS kind
    FROM vacancy v
    LEFT JOIN vacancy_intake i ON i.vacancy_id = v.id
    LEFT JOIN catalog_vacancy c ON c.rowid = (
        SELECT rowid FROM catalog_vacancy WHERE vacancy_id = v.id
        ORDER BY trim(description) = '', site LIMIT 1
    )
)
SELECT id, title, company, kind,
       CASE WHEN kind='intake' THEN intake_description ELSE catalog_description END AS description,
       CASE WHEN kind='intake' THEN intake_url ELSE COALESCE(catalog_url, site) END AS url
FROM origins;
PRAGMA user_version = 29;
