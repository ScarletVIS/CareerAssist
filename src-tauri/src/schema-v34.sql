ALTER TABLE telegram_channel ADD COLUMN next_at INTEGER;
-- last_error also holds AI errors, so it cannot identify a pending fetch retry.
ALTER TABLE telegram_channel ADD COLUMN retry_fetch INTEGER NOT NULL DEFAULT 0 CHECK(retry_fetch IN (0,1));
UPDATE telegram_channel SET next_at=last_checked+interval_minutes*60
WHERE last_checked IS NOT NULL;
PRAGMA user_version = 34;
