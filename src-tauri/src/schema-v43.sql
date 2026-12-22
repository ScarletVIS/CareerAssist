-- Earlier releases treated a rule without a schedule or résumé as off, even
-- when a foreign key deletion left the stored enabled flag set.
UPDATE external_apply_rule SET enabled=0
    WHERE resume_id IS NULL OR NOT EXISTS(SELECT 1 FROM external_apply_search);
UPDATE telegram_apply_rule SET enabled=0
    WHERE resume_id IS NULL OR NOT EXISTS(SELECT 1 FROM telegram_apply_channel);

ALTER TABLE external_apply_rule ADD COLUMN require_confirmation INTEGER NOT NULL DEFAULT 0
    CHECK (require_confirmation IN (0,1));
ALTER TABLE telegram_apply_rule ADD COLUMN require_confirmation INTEGER NOT NULL DEFAULT 0
    CHECK (require_confirmation IN (0,1));

-- A preview has no delivery reservation. Keep it on its original job so that
-- deleting queued work (pause, restore or removal) also removes the preview.
ALTER TABLE external_apply_job ADD COLUMN review_id TEXT;
ALTER TABLE external_apply_job ADD COLUMN review_data TEXT;
ALTER TABLE telegram_apply_job ADD COLUMN review_id TEXT;
ALTER TABLE telegram_apply_job ADD COLUMN review_data TEXT;
CREATE UNIQUE INDEX external_review_id ON external_apply_job(review_id) WHERE review_id IS NOT NULL;
CREATE UNIQUE INDEX telegram_review_id ON telegram_apply_job(review_id) WHERE review_id IS NOT NULL;

CREATE TRIGGER clear_external_review AFTER UPDATE OF status ON external_apply_job
WHEN NEW.review_id IS NOT NULL AND NEW.status<>'checking'
BEGIN
    UPDATE external_apply_job SET review_id=NULL,review_data=NULL WHERE hh_url=NEW.hh_url;
END;
CREATE TRIGGER clear_telegram_review AFTER UPDATE OF status ON telegram_apply_job
WHEN NEW.review_id IS NOT NULL AND NEW.status<>'queued'
BEGIN
    UPDATE telegram_apply_job SET review_id=NULL,review_data=NULL WHERE post_url=NEW.post_url;
END;

-- Turning review off authorizes future jobs only. Rebuild drafts after rule
-- edits, invalidating old decision IDs even when the résumé stays the same.
CREATE TRIGGER reset_external_reviews AFTER UPDATE OF revision,require_confirmation ON external_apply_rule
WHEN OLD.require_confirmation=1
BEGIN
    -- Keep the URL so a second search cannot enqueue the same job after the switch.
    UPDATE external_apply_job SET status='skipped',review_id=NULL,review_data=NULL,
        message='Режим подтверждения выключен. / Approval mode turned off.'
      WHERE NEW.enabled=1 AND NEW.require_confirmation=0 AND status IN ('queued','checking','deferred');
    UPDATE external_apply_job SET status='queued',review_id=NULL,review_data=NULL,next_at=0
      WHERE review_id IS NOT NULL;
END;
CREATE TRIGGER reset_telegram_reviews AFTER UPDATE OF revision,require_confirmation ON telegram_apply_rule
WHEN OLD.require_confirmation=1
BEGIN
    UPDATE telegram_apply_job SET status='skipped',review_id=NULL,review_data=NULL,
        message='Режим подтверждения выключен. / Approval mode turned off.'
      WHERE NEW.enabled=1 AND NEW.require_confirmation=0 AND status='queued';
    UPDATE telegram_apply_job SET review_id=NULL,review_data=NULL WHERE review_id IS NOT NULL;
END;

-- Existing subscriptions keep their scope on upgrade. Enroll new schedules
-- before the collector inserts its first result. Never replay historical posts.
CREATE TRIGGER enroll_external_search AFTER INSERT ON vacancy_search
WHEN NEW.provider='hh' AND NEW.enabled=1 AND NEW.stopped=0 AND (SELECT enabled FROM external_apply_rule)
BEGIN
    INSERT INTO external_apply_search(search_id) VALUES(NEW.id) ON CONFLICT DO NOTHING;
END;
CREATE TRIGGER resume_external_search AFTER UPDATE OF enabled,stopped ON vacancy_search
WHEN NEW.provider='hh' AND NEW.enabled=1 AND NEW.stopped=0 AND (OLD.enabled=0 OR OLD.stopped=1)
     AND (SELECT enabled FROM external_apply_rule)
BEGIN
    INSERT INTO external_apply_search(search_id) VALUES(NEW.id) ON CONFLICT DO NOTHING;
END;
CREATE TRIGGER enroll_telegram_channel AFTER INSERT ON telegram_channel
WHEN NEW.enabled=1 AND NEW.stopped=0 AND (SELECT enabled FROM telegram_apply_rule)
BEGIN
    INSERT INTO telegram_apply_channel(channel_id) VALUES(NEW.id) ON CONFLICT DO NOTHING;
END;
CREATE TRIGGER resume_telegram_channel AFTER UPDATE OF enabled,stopped ON telegram_channel
WHEN NEW.enabled=1 AND NEW.stopped=0 AND (OLD.enabled=0 OR OLD.stopped=1)
     AND (SELECT enabled FROM telegram_apply_rule)
BEGIN
    INSERT INTO telegram_apply_channel(channel_id) VALUES(NEW.id) ON CONFLICT DO NOTHING;
END;

-- An enabled rule can wait for a source even if the last schedule was removed.
DROP TRIGGER remove_external_apply_search;
CREATE TRIGGER remove_external_apply_search BEFORE DELETE ON vacancy_search
WHEN EXISTS(SELECT 1 FROM external_apply_search WHERE search_id=OLD.id)
BEGIN
    DELETE FROM external_apply_job WHERE search_id=OLD.id AND status IN ('queued','checking','deferred');
END;
DROP TRIGGER remove_telegram_apply_channel;
CREATE TRIGGER remove_telegram_apply_channel BEFORE DELETE ON telegram_channel
WHEN EXISTS(SELECT 1 FROM telegram_apply_channel WHERE channel_id=OLD.id)
BEGIN
    DELETE FROM telegram_apply_job WHERE channel_id=OLD.id AND status='queued';
END;
PRAGMA user_version = 43;
