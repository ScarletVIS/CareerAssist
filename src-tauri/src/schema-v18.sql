CREATE TABLE vacancy_inbox (
  vacancy_id INTEGER PRIMARY KEY REFERENCES vacancy(id) ON DELETE CASCADE,
  provider TEXT NOT NULL CHECK(provider IN ('linkedin','hh','geekjob','getmatch','telegram')),
  status TEXT NOT NULL DEFAULT 'new' CHECK(status IN ('new','favorite','hidden'))
);

CREATE TABLE linkedin_inbox_state (
  url TEXT PRIMARY KEY NOT NULL,
  status TEXT NOT NULL CHECK(status IN ('favorite','hidden'))
) WITHOUT ROWID;

CREATE INDEX linkedin_search_post_url ON linkedin_search_post(url);
CREATE TRIGGER clean_linkedin_inbox_state AFTER DELETE ON linkedin_search_post
WHEN NOT EXISTS (SELECT 1 FROM linkedin_search_post WHERE url=OLD.url)
BEGIN
  DELETE FROM linkedin_inbox_state WHERE url=OLD.url;
END;

WITH scheduled(url, provider) AS (
  SELECT url, 'linkedin' FROM linkedin_search_post
  UNION
  SELECT p.url, s.provider
  FROM vacancy_search_post p JOIN vacancy_search s ON p.search_id=s.id
  UNION
  SELECT url, 'telegram' FROM telegram_channel_post
)
INSERT INTO vacancy_inbox(vacancy_id,provider)
SELECT i.vacancy_id, MIN(s.provider)
FROM scheduled s
JOIN vacancy_intake i ON i.url=s.url OR i.reviewed_url=s.url
WHERE s.url<>''
GROUP BY i.vacancy_id
HAVING COUNT(DISTINCT s.provider)=1;

CREATE TABLE application_reply (
  vacancy_id INTEGER PRIMARY KEY REFERENCES application(vacancy_id) ON DELETE CASCADE,
  received_at INTEGER NOT NULL DEFAULT (unixepoch()) CHECK(received_at BETWEEN 1 AND 8640000000000)
);

PRAGMA user_version = 18;
