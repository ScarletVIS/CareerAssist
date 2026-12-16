//! Shared launch boundary for locally installed, native text assistants.
use std::{
    env, io,
    path::{Path, PathBuf},
    process::Stdio,
};
use tokio::process::Command;

pub(super) const INSTRUCTIONS: &str = "You are a text assistant. Complete the requested task using only the supplied material. Do not use tools or access external resources.";

fn executable(path: PathBuf) -> Option<PathBuf> {
    if !path.is_absolute() || !path.is_file() {
        return None;
    }
    // Execute native programs directly. Do not pass input to a Windows .cmd wrapper.
    #[cfg(windows)]
    if !path.extension()?.eq_ignore_ascii_case("exe") {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if path.metadata().ok()?.permissions().mode() & 0o111 == 0 {
            return None;
        }
    }
    // Shell/npm launchers can leave a detached native process after a timeout.
    // Run the actual CLI binary so dropping the Child terminates the session.
    let mut magic = [0u8; 4];
    io::Read::read_exact(&mut std::fs::File::open(&path).ok()?, &mut magic).ok()?;
    #[cfg(windows)]
    let native = magic.starts_with(b"MZ");
    #[cfg(target_os = "macos")]
    let native = matches!(
        u32::from_be_bytes(magic),
        0xfeed_face
            | 0xcefa_edfe
            | 0xfeed_facf
            | 0xcffa_edfe
            | 0xcafe_babe
            | 0xbeba_feca
            | 0xcafe_babf
            | 0xbfba_feca
    );
    #[cfg(not(any(windows, target_os = "macos")))]
    let native = &magic == b"\x7fELF";
    if !native {
        return None;
    }
    path.canonicalize().ok()
}

pub(super) fn find(name: &str, override_key: &str) -> Option<PathBuf> {
    if let Some(path) = env::var_os(override_key) {
        return executable(path.into());
    }
    let filename = format!("{name}{}", env::consts::EXE_SUFFIX);
    let mut dirs: Vec<_> = env::split_paths(&env::var_os("PATH").unwrap_or_default()).collect();
    if let Some(home) = env::home_dir() {
        dirs.push(home.join(".local/bin"));
        if name == "codex" {
            dirs.push(home.join(".codex/packages/standalone/current/bin"));
        }
    }
    #[cfg(target_os = "macos")]
    dirs.extend(["/opt/homebrew/bin".into(), "/usr/local/bin".into()]);
    dirs.into_iter()
        .find_map(|dir| executable(dir.join(&filename)))
}

pub(super) fn command(
    binary: &Path,
    state_key: &str,
    state_dir: &Path,
    cwd: &Path,
) -> io::Result<Command> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(state_dir)?;
    let mut cmd = Command::new(binary);
    cmd.env_clear()
        .env(state_key, state_dir)
        .current_dir(cwd)
        .kill_on_drop(true)
        .stderr(Stdio::null());
    // Keep the OS facilities for TLS, the system browser, and the user's credential store.
    // In particular, never pass API keys, provider URL overrides or harness variables.
    for key in [
        "HOME",
        "USERPROFILE",
        "PATH",
        "SYSTEMROOT",
        "SYSTEMDRIVE",
        "ProgramFiles",
        "ProgramFiles(x86)",
        "WINDIR",
        "LOCALAPPDATA",
        "APPDATA",
        "TMPDIR",
        "TEMP",
        "TMP",
        "LANG",
        "LC_ALL",
        "DISPLAY",
        "WAYLAND_DISPLAY",
        "XDG_RUNTIME_DIR",
        "DBUS_SESSION_BUS_ADDRESS",
    ] {
        if let Some(value) = env::var_os(key) {
            cmd.env(key, value);
        }
    }
    #[cfg(windows)]
    cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    Ok(cmd)
}
