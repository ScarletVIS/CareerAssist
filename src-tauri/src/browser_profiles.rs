//! Device-local profiles are never exchanged with the webview or included in exports.
use crate::{
    browser_engine::{Provider, STORAGE},
    store, with_db,
};
use rusqlite::Connection;
use std::{
    fs,
    path::{Path, PathBuf},
};
use tauri::{AppHandle, Manager};

#[derive(Debug)]
pub(crate) struct ProfileLock(fs::File);

impl Drop for ProfileLock {
    fn drop(&mut self) {
        // A concurrent child process can inherit the open file until exec.
        // Closing our handle alone would leave the profile temporarily locked.
        let _ = self.0.unlock();
    }
}

pub(crate) fn root(app: &AppHandle) -> Result<PathBuf, String> {
    app.path().app_local_data_dir().map_err(|_| STORAGE.into())
}

pub(crate) fn revision(conn: &Connection) -> store::Result<String> {
    Ok(conn.query_row(
        "SELECT revision FROM collection_restore_state WHERE singleton=1",
        [],
        |row| row.get(0),
    )?)
}

impl Provider {
    // These constants are also the allowlist for table and directory names.
    fn key(self) -> &'static str {
        match self {
            Provider::Hh => "hh",
            Provider::Linkedin => "linkedin",
        }
    }
    // Another desktop process can start cleanup while this one is signing in.
    // Keep the lock outside the profile so that replacing the profile stays safe.
    pub(crate) fn lock(self, dir: &Path, busy: &str) -> Result<ProfileLock, String> {
        let file = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join(format!(".{}-browser.lock", self.key())))
            .map_err(|_| STORAGE)?;
        file.try_lock().map_err(|err| match err {
            fs::TryLockError::WouldBlock => busy,
            fs::TryLockError::Error(_) => STORAGE,
        })?;
        Ok(ProfileLock(file))
    }

    pub(crate) fn profile_path(self, dir: &Path, name: &str) -> Result<PathBuf, String> {
        let prefix = format!("{}-profile-", self.key());
        if !name
            .strip_prefix(&prefix)
            .is_some_and(|id| id.len() == 24 && id.bytes().all(|b| b.is_ascii_alphanumeric()))
        {
            return Err(STORAGE.into());
        }
        Ok(dir.join(name))
    }

    pub(crate) fn remove_profile(self, dir: &Path, name: &str) -> Result<(), String> {
        let path = self.profile_path(dir, name)?;
        match fs::remove_dir_all(path) {
            Ok(())=>Ok(()),
            Err(err) if err.kind()==std::io::ErrorKind::NotFound => Ok(()),
            Err(_)=>Err("Не удалось удалить профиль Chromium. Закройте его окно и повторите попытку. / Close Chromium and retry removing the profile.".into())
        }
    }

    pub(crate) fn stage(
        self,
        app: &AppHandle,
        dir: &Path,
    ) -> Result<(tempfile::TempDir, String), String> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).map_err(|_| STORAGE)?;
        }
        let site = self.key();
        let staging = tempfile::Builder::new()
            .prefix(&format!("{site}-profile-"))
            .rand_bytes(24)
            .tempdir_in(dir)
            .map_err(|_| STORAGE)?;
        let name = staging
            .path()
            .file_name()
            .and_then(|v| v.to_str())
            .ok_or(STORAGE)?
            .to_owned();
        self.profile_path(dir, &name)?;
        // A crash during login must not strand a signed-in browser on disk.
        // A successful connection removes this marker in the same transaction.
        with_db(app.state(), |conn| {
            conn.execute(
                &format!("INSERT INTO {site}_retired_profile(profile) VALUES(?1)"),
                [&name],
            )?;
            Ok(())
        })?;
        Ok((staging, name))
    }

    pub(crate) fn cleanup_if_idle(self, app: &AppHandle) -> Result<(), String> {
        let _lock = self.lock(&root(app)?, STORAGE)?;
        self.cleanup(app)
    }

    pub(crate) fn cleanup(self, app: &AppHandle) -> Result<(), String> {
        let dir = root(app)?;
        let site = self.key();
        let pending = with_db(app.state(), |conn| {
            let mut query=conn.prepare(&format!("SELECT profile FROM {site}_retired_profile WHERE profile NOT IN (SELECT profile FROM {site}_connection)"))?;
            Ok(query
                .query_map([], |r| r.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?)
        })?;
        for profile in pending {
            if self.remove_profile(&dir, &profile).is_ok() {
                with_db(app.state(), |conn| {
                    conn.execute(
                        &format!("DELETE FROM {site}_retired_profile WHERE profile=?1"),
                        [&profile],
                    )?;
                    Ok(())
                })?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_generated_paths_for_the_intended_site_can_be_removed() {
        let root = tempfile::tempdir().unwrap();
        let name = "linkedin-profile-123456789012345678901234";
        let path = Provider::Linkedin.profile_path(root.path(), name).unwrap();
        fs::create_dir(&path).unwrap();
        assert!(Provider::Hh.remove_profile(root.path(), name).is_err());
        for invalid in [
            "../",
            "linkedin-profile-../../",
            "browser-runtime",
            "",
            "linkedin-profile-12345678901234567890123/",
        ] {
            assert!(
                Provider::Linkedin
                    .remove_profile(root.path(), invalid)
                    .is_err()
            );
        }
        assert!(path.is_dir());
        Provider::Linkedin
            .remove_profile(root.path(), name)
            .unwrap();
        assert!(!path.exists());
    }

    #[test]
    fn releasing_a_profile_does_not_wait_for_inherited_handles() {
        let dir = tempfile::tempdir().unwrap();
        let lock = Provider::Linkedin.lock(dir.path(), "busy").unwrap();
        let inherited = lock.0.try_clone().unwrap();
        drop(lock);
        let _next = Provider::Linkedin.lock(dir.path(), "busy").unwrap();
        drop(inherited);
        assert_eq!(
            Provider::Linkedin.lock(dir.path(), "busy").unwrap_err(),
            "busy"
        );
    }

    #[test]
    fn browser_locks_exclude_other_instances_only_on_the_same_site() {
        let dir = tempfile::tempdir().unwrap();
        let lock = Provider::Linkedin.lock(dir.path(), "busy").unwrap();
        let _hh = Provider::Hh.lock(dir.path(), "busy").unwrap();
        assert_eq!(
            Provider::Linkedin.lock(dir.path(), "busy").unwrap_err(),
            "busy"
        );
        drop(lock);
        assert!(Provider::Linkedin.lock(dir.path(), "busy").is_ok());
    }
}
