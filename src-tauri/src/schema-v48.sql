-- Existing marks and replies imported from Gmail have no manual classification.
ALTER TABLE application_reply ADD COLUMN details TEXT NOT NULL DEFAULT '{"kind":"received"}';
ALTER TABLE application_event ADD COLUMN reply TEXT;

PRAGMA user_version = 48;
