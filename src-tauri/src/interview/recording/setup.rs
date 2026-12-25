use super::{AUDIO_SOURCE, audio_sources, command, linux};
use serde::Serialize;
use std::{io::ErrorKind, path::Path, process::Stdio, time::Duration};
use tokio::{process::Command, sync::Mutex};

const PKEXEC: &str = "/usr/bin/pkexec";
const APT: &str = "/usr/bin/apt-get";
const INSTALL_FAILED: &str = "Не удалось установить пакеты для записи. Проверьте подключение к сети и доступ к менеджеру пакетов. / Could not install recording packages. Check your network connection and package manager access.";
const INSTALL_CANCELLED: &str = "Установка отменена или не разрешена системой. / Installation was cancelled or denied by the system.";
static INSTALL: Mutex<()> = Mutex::const_new(());

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
enum Issue {
    Server,
    Devices,
    Ffmpeg,
    Tools,
    Installing,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RecordingSetup {
    supported: bool,
    missing_packages: Vec<&'static str>,
    can_install: bool,
    issue: Option<Issue>,
}

fn debian_family(os_release: &str) -> bool {
    os_release.lines().any(|line| {
        let Some(("ID" | "ID_LIKE", value)) = line.split_once('=') else {
            return false;
        };
        value
            .trim_matches(['"', '\''])
            .split_whitespace()
            .any(|name| matches!(name, "debian" | "ubuntu"))
    })
}

fn installer_available() -> bool {
    Path::new(PKEXEC).is_file()
        && Path::new(APT).is_file()
        && std::fs::read_to_string("/etc/os-release").is_ok_and(|release| debian_family(&release))
}

async fn probe(program: &str, args: &[&str]) -> Result<String, ErrorKind> {
    let output = tokio::time::timeout(
        Duration::from_secs(5),
        command(program)
            .args(args)
            .env("LC_ALL", "C")
            .stdout(Stdio::piped())
            .output(),
    )
    .await
    .map_err(|_| ErrorKind::TimedOut)?
    .map_err(|error| {
        // Reinstalling a system binary won't fix a desktop session's PATH.
        if error.kind() == ErrorKind::NotFound && Path::new("/usr/bin").join(program).is_file() {
            ErrorKind::Other
        } else {
            error.kind()
        }
    })?;
    if !output.status.success() {
        return Err(ErrorKind::Other);
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn check_tools(
    pactl: Result<String, ErrorKind>,
    ffmpeg: Result<String, ErrorKind>,
) -> RecordingSetup {
    let mut status = RecordingSetup {
        supported: true,
        ..Default::default()
    };
    if matches!(pactl, Err(ErrorKind::NotFound)) {
        status.missing_packages.push("pulseaudio-utils");
    }
    if matches!(ffmpeg, Err(ErrorKind::NotFound)) {
        status.missing_packages.push("ffmpeg");
    }
    if status.missing_packages.is_empty() {
        status.issue = match (pactl, ffmpeg) {
            (Ok(_), Ok(devices)) => {
                let pulse_input = devices.lines().any(|line| {
                    let mut columns = line.split_whitespace();
                    columns.next().is_some_and(|flags| flags.contains('D'))
                        && columns.next() == Some("pulse")
                });
                (!pulse_input).then_some(Issue::Ffmpeg)
            }
            _ => Some(Issue::Tools),
        };
    }
    status
}

async fn inspect() -> RecordingSetup {
    let (pactl, ffmpeg) = tokio::join!(
        probe("pactl", &["--version"]),
        probe("ffmpeg", &["-hide_banner", "-devices"]),
    );
    let mut status = check_tools(pactl, ffmpeg);
    if !status.missing_packages.is_empty() {
        status.can_install = installer_available();
    } else if status.issue.is_none()
        && let Err(error) = audio_sources().await
    {
        status.issue = Some(if error == AUDIO_SOURCE {
            Issue::Devices
        } else {
            Issue::Server
        });
    }
    status
}

#[tauri::command]
pub(crate) async fn interview_recording_setup() -> Result<RecordingSetup, String> {
    if !cfg!(target_os = "linux") {
        return Ok(RecordingSetup::default());
    }
    if INSTALL.try_lock().is_err() {
        return Ok(RecordingSetup {
            supported: true,
            issue: Some(Issue::Installing),
            ..Default::default()
        });
    }
    Ok(inspect().await)
}

// Neither the package list nor the command line comes from the webview.
fn install_command(status: &RecordingSetup) -> Command {
    let mut installer = Command::new(PKEXEC);
    installer
        .current_dir("/")
        .args([
            "--disable-internal-agent",
            APT,
            "--yes",
            "--no-remove",
            "install",
        ])
        .args(&status.missing_packages)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    installer
}

#[tauri::command]
pub(crate) async fn interview_recording_install() -> Result<RecordingSetup, String> {
    linux()?;
    let _guard = INSTALL.try_lock().map_err(|_| {
        "Установка компонентов записи уже идёт. / Recording package installation is already in progress."
    })?;
    let status = inspect().await;
    if !status.can_install {
        return Ok(status);
    }
    let result = install_command(&status)
        .status()
        .await
        .map_err(|_| INSTALL_FAILED)?;
    match result.code() {
        Some(0) => Ok(inspect().await),
        Some(126 | 127) => Err(INSTALL_CANCELLED.into()),
        _ => Err(INSTALL_FAILED.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automatic_install_requires_a_debian_family_identifier() {
        assert!(debian_family("ID=ubuntu\n"));
        assert!(debian_family("ID=linuxmint\nID_LIKE=\"ubuntu debian\""));
        assert!(!debian_family("NAME=debian\nID_LIKE=fedora\nID=ubuntuish"));
    }

    #[test]
    fn installer_only_requests_missing_packages_and_disallows_removals() {
        let status = check_tools(Err(ErrorKind::NotFound), Ok(" DE pulse".into()));
        let cmd = install_command(&status);
        let cmd = cmd.as_std();
        assert_eq!(cmd.get_program(), "/usr/bin/pkexec");
        assert_eq!(cmd.get_current_dir(), Some(Path::new("/")));
        assert_eq!(
            cmd.get_args().collect::<Vec<_>>(),
            [
                "--disable-internal-agent",
                "/usr/bin/apt-get",
                "--yes",
                "--no-remove",
                "install",
                "pulseaudio-utils"
            ]
        );
        let both = check_tools(Err(ErrorKind::NotFound), Err(ErrorKind::NotFound));
        assert_eq!(both.missing_packages, ["pulseaudio-utils", "ffmpeg"]);
        assert_eq!(both.issue, None);
    }

    #[test]
    fn unusable_tools_are_distinct_from_missing_packages() {
        let status = check_tools(Err(ErrorKind::PermissionDenied), Ok(" DE pulse".into()));
        assert_eq!(status.issue, Some(Issue::Tools));
        assert!(status.missing_packages.is_empty());
        let check = |devices: &str| check_tools(Ok(String::new()), Ok(devices.into())).issue;
        assert_eq!(check(" D  alsa\n  E pulse"), Some(Issue::Ffmpeg));
        assert_eq!(check(" D  pulse  Pulse audio input"), None);
        assert_eq!(check(" DE pulse  Pulse audio"), None);
    }

    #[tokio::test]
    #[cfg(target_os = "linux")]
    async fn a_second_install_cannot_start_while_one_is_running() {
        let _guard = INSTALL.lock().await;
        let status = interview_recording_setup().await.unwrap();
        assert_eq!(status.issue, Some(Issue::Installing));
        assert!(!status.can_install);
        assert!(interview_recording_install().await.is_err());
    }
}
