-- Only analyzed takes have delivery feedback. Keep it local with the recording.
ALTER TABLE interview_take ADD COLUMN delivery TEXT;
PRAGMA user_version = 46;
