-- Previous rules did not authorize sharing each posting with an AI provider.
ALTER TABLE external_apply_rule ADD COLUMN letter_provider TEXT;
ALTER TABLE telegram_apply_rule ADD COLUMN letter_provider TEXT;
UPDATE external_apply_rule SET enabled=0, revision=revision+1 WHERE enabled=1;
UPDATE telegram_apply_rule SET enabled=0, revision=revision+1 WHERE enabled=1;
DELETE FROM external_apply_job WHERE status IN ('queued','checking','deferred');
DELETE FROM telegram_apply_job WHERE status='queued';
PRAGMA user_version = 38;
