-- Resolve Telegram posts already queued when a job board imports the same role.
ALTER TABLE telegram_channel_post ADD COLUMN posting_key TEXT;
CREATE INDEX telegram_linked_post ON telegram_channel_post(posting_key) WHERE posting_key IS NOT NULL;
PRAGMA user_version = 35;
