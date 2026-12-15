CREATE TABLE telegram_apply_rule (
    singleton INTEGER PRIMARY KEY CHECK(singleton=1),
    enabled INTEGER NOT NULL DEFAULT 0 CHECK(enabled IN (0,1)),
    revision INTEGER NOT NULL DEFAULT 0,
    channel_id INTEGER REFERENCES telegram_channel(id) ON DELETE SET NULL,
    resume_id INTEGER REFERENCES document_version(id) ON DELETE SET NULL,
    account_id TEXT NOT NULL DEFAULT '',
    daily_limit INTEGER NOT NULL DEFAULT 5 CHECK(daily_limit BETWEEN 1 AND 200),
    message TEXT NOT NULL DEFAULT ''
);
INSERT INTO telegram_apply_rule(singleton) VALUES(1);

CREATE TABLE telegram_apply_job (
    post_url TEXT PRIMARY KEY NOT NULL,
    channel_id INTEGER NOT NULL,
    title TEXT NOT NULL,
    description TEXT NOT NULL,
    recipient TEXT NOT NULL DEFAULT '',
    body_key TEXT,
    status TEXT NOT NULL CHECK(status IN ('queued','skipped','pending','sent','uncertain','paused')),
    message TEXT NOT NULL DEFAULT '',
    attempted_at INTEGER NOT NULL DEFAULT (unixepoch())
);
CREATE INDEX telegram_apply_queue ON telegram_apply_job(channel_id) WHERE status='queued';
CREATE INDEX telegram_apply_daily ON telegram_apply_job(attempted_at)
    WHERE status IN ('sent','uncertain','pending');
CREATE UNIQUE INDEX telegram_apply_copy ON telegram_apply_job(recipient,body_key)
    WHERE status IN ('sent','uncertain','pending');

-- The channel collector has already filtered the text and rejected repeat posts.
CREATE TRIGGER queue_telegram_apply AFTER INSERT ON telegram_channel_post
WHEN NEW.dismissed=0 AND EXISTS (
    SELECT 1 FROM telegram_apply_rule r JOIN telegram_channel c ON r.channel_id=c.id
    WHERE r.enabled=1 AND r.resume_id IS NOT NULL AND c.id=NEW.channel_id
      AND c.enabled=1 AND c.stopped=0)
BEGIN
    INSERT INTO telegram_apply_job(post_url,channel_id,title,description,status)
    VALUES(NEW.url,NEW.channel_id,NEW.title,NEW.description,'queued') ON CONFLICT(post_url) DO NOTHING;
END;

CREATE TRIGGER invalidate_telegram_apply AFTER UPDATE OF filter,channel ON telegram_channel
WHEN (NEW.filter<>OLD.filter OR NEW.channel<>OLD.channel) AND
     EXISTS(SELECT 1 FROM telegram_apply_rule WHERE channel_id=NEW.id)
BEGIN
    UPDATE telegram_apply_rule SET revision=revision+1 WHERE channel_id=NEW.id;
    DELETE FROM telegram_apply_job WHERE channel_id=NEW.id AND status='queued';
END;
PRAGMA user_version = 24;
