-- One account, résumé, set of filters and daily quota for all selected channels.
CREATE TABLE telegram_apply_channel (
    channel_id INTEGER PRIMARY KEY REFERENCES telegram_channel(id) ON DELETE CASCADE
);
INSERT INTO telegram_apply_channel(channel_id)
    SELECT channel_id FROM telegram_apply_rule WHERE channel_id IS NOT NULL;

DROP TRIGGER queue_telegram_apply;
DROP TRIGGER invalidate_telegram_apply;
ALTER TABLE telegram_apply_rule DROP COLUMN channel_id;

-- A removed channel could leave queued rows behind in an older profile.
DELETE FROM telegram_apply_job WHERE status='queued'
    AND channel_id NOT IN (SELECT channel_id FROM telegram_apply_channel);

CREATE TRIGGER queue_telegram_apply AFTER INSERT ON telegram_channel_post
WHEN NEW.dismissed=0 AND EXISTS (
    SELECT 1 FROM telegram_apply_rule r
    JOIN telegram_apply_channel a ON a.channel_id=NEW.channel_id
    JOIN telegram_channel c ON c.id=a.channel_id
    WHERE r.enabled=1 AND r.resume_id IS NOT NULL AND c.enabled=1 AND c.stopped=0)
BEGIN
    INSERT INTO telegram_apply_job(post_url,channel_id,title,description,status)
    VALUES(NEW.url,NEW.channel_id,NEW.title,NEW.description,'queued') ON CONFLICT(post_url) DO NOTHING;
END;

CREATE TRIGGER invalidate_telegram_apply AFTER UPDATE OF filter,channel ON telegram_channel
WHEN (NEW.filter<>OLD.filter OR NEW.channel<>OLD.channel) AND
     EXISTS(SELECT 1 FROM telegram_apply_channel WHERE channel_id=NEW.id)
BEGIN
    UPDATE telegram_apply_rule SET revision=revision+1;
    DELETE FROM telegram_apply_job WHERE channel_id=NEW.id AND status='queued';
END;

CREATE TRIGGER remove_telegram_apply_channel BEFORE DELETE ON telegram_channel
WHEN EXISTS(SELECT 1 FROM telegram_apply_channel WHERE channel_id=OLD.id)
BEGIN
    UPDATE telegram_apply_rule SET revision=revision+1,
        enabled=enabled AND EXISTS(SELECT 1 FROM telegram_apply_channel WHERE channel_id<>OLD.id);
    DELETE FROM telegram_apply_job WHERE channel_id=OLD.id AND status='queued';
END;
PRAGMA user_version = 40;
