ALTER TABLE external_apply_rule ADD COLUMN filters TEXT NOT NULL DEFAULT '{}';
ALTER TABLE telegram_apply_rule ADD COLUMN filters TEXT NOT NULL DEFAULT '{}';
ALTER TABLE external_apply_rule DROP COLUMN name;
ALTER TABLE external_apply_rule DROP COLUMN email;
PRAGMA user_version = 37;
