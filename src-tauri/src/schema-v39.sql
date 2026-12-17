-- Existing schedules keep using the public endpoint, even on a connected desktop.
ALTER TABLE linkedin_search ADD COLUMN linkedin_mode TEXT NOT NULL DEFAULT 'public'
    CHECK (linkedin_mode IN ('public','account','recommendations'));

-- Restoring a collection also deletes the browser binding. Invalidate active
-- scans and keep their inboxes until the user explicitly resumes them.
CREATE TRIGGER pause_linkedin_on_disconnect AFTER DELETE ON linkedin_connection
BEGIN
    UPDATE linkedin_search SET enabled=0, revision=revision+1,
        last_error='Подключите LinkedIn заново и возобновите поиск. / Reconnect LinkedIn and resume this search.'
    WHERE enabled=1 AND linkedin_mode<>'public';
END;

CREATE TRIGGER pause_linkedin_on_change AFTER UPDATE OF profile ON linkedin_connection
WHEN NEW.profile <> OLD.profile
BEGIN
    UPDATE linkedin_search SET enabled=0, revision=revision+1,
        last_error='Профиль LinkedIn изменился. Проверьте аккаунт и возобновите поиск. / LinkedIn profile changed. Check your account and resume this search.'
    WHERE enabled=1 AND linkedin_mode<>'public';
END;

PRAGMA user_version = 39;
