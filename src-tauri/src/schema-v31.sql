-- Keep the previous queue order on upgrade, then append new postings and
-- deferred URLs to the same FIFO independently of scan and retry times.
ALTER TABLE linkedin_search_post ADD COLUMN detail_order INTEGER NOT NULL DEFAULT 0
    CHECK(detail_order >= 0);
WITH ranked AS (
    SELECT id, ROW_NUMBER() OVER (ORDER BY attempted_at, id) AS position
    FROM linkedin_search_post
)
UPDATE linkedin_search_post SET detail_order=ranked.position
FROM ranked WHERE linkedin_search_post.id=ranked.id;
CREATE INDEX linkedin_detail_order ON linkedin_search_post(detail_order);
CREATE TRIGGER enqueue_linkedin_detail AFTER INSERT ON linkedin_search_post
WHEN NEW.detail_order=0
BEGIN
    UPDATE linkedin_search_post
    SET detail_order=(SELECT MAX(detail_order)+1 FROM linkedin_search_post)
    WHERE id=NEW.id;
END;
PRAGMA user_version = 31;
