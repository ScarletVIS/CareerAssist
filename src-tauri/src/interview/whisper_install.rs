use flate2::read::GzDecoder;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Read},
    os::unix::fs::{DirBuilderExt, PermissionsExt},
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tempfile::TempDir;
use tokio::{io::AsyncWriteExt, process::Command, time::timeout};

const INSTALL_FAILED: &str = "Не удалось сохранить Whisper в профиле CareerAssist. / Could not install Whisper in the CareerAssist profile.";
const DOWNLOAD_FAILED: &str = "Не удалось скачать Whisper. Проверьте подключение и повторите попытку. / Could not download Whisper. Check your connection and try again.";
const VERIFY_FAILED: &str = "Не удалось проверить загруженные файлы Whisper. Повторите установку. / Could not verify the downloaded Whisper files. Try installing again.";
const RUNTIME_FAILED: &str = "Загруженный Whisper не запускается в этой системе. Можно выбрать установленную программу вручную. / Downloaded Whisper does not run on this system. You can select an installed executable manually.";
const UNSUPPORTED: &str = "Установка Whisper доступна на Linux x86-64 и ARM64. / Whisper installation is available on Linux x86-64 and ARM64.";
pub(super) const INSTALL_INCOMPLETE: &str = "Файлы установленного Whisper отсутствуют или повреждены. Установите Whisper заново в настройках. / The installed Whisper files are missing or damaged. Reinstall Whisper in Settings.";

const DIRECTORY: &str = "whisper-b5907";
const BINARY: &str = "whisper-cli";
const MODEL_FILE: &str = "ggml-base.bin";
const MAX_TAR_SIZE: u64 = 80 * 1024 * 1024;

struct Artifact {
    url: &'static str,
    bytes: u64,
    sha256: &'static str,
}

const MODEL: Artifact = Artifact {
    url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-base.bin",
    bytes: 147_951_465,
    sha256: "60ed5bc3dd14eea856493d334349b405782ddcaf0028d4b5df4088345fba2efe",
};

struct Runtime {
    root: &'static str,
    archive: Artifact,
    backends: &'static [&'static str],
}

const RUNTIME_FILES: &[(&str, &str)] = &[
    (BINARY, BINARY),
    ("LICENSE", "LICENSE"),
    ("libwhisper.so.1.9.6", "libwhisper.so.1"),
    ("libggml.so.1.0.0", "libggml.so.1"),
    ("libggml-base.so.1.0.0", "libggml-base.so.1"),
];

const X64: Runtime = Runtime {
    root: "whisper-bin-ubuntu-x64/",
    archive: Artifact {
        url: "https://github.com/ggml-org/whisper.cpp/releases/download/b5907/whisper-bin-ubuntu-x64.tar.gz",
        bytes: 10_413_708,
        sha256: "a6199027fe5b4239c84171d2bca4c0ff44ec86a515494d5a39b237b212d429bd",
    },
    backends: &[
        "libggml-cpu-alderlake.so",
        "libggml-cpu-cannonlake.so",
        "libggml-cpu-cascadelake.so",
        "libggml-cpu-cooperlake.so",
        "libggml-cpu-haswell.so",
        "libggml-cpu-icelake.so",
        "libggml-cpu-ivybridge.so",
        "libggml-cpu-piledriver.so",
        "libggml-cpu-sandybridge.so",
        "libggml-cpu-sapphirerapids.so",
        "libggml-cpu-skylakex.so",
        "libggml-cpu-sse42.so",
        "libggml-cpu-x64.so",
        "libggml-cpu-zen4.so",
    ],
};

const ARM64: Runtime = Runtime {
    root: "whisper-bin-ubuntu-arm64/",
    archive: Artifact {
        url: "https://github.com/ggml-org/whisper.cpp/releases/download/b5907/whisper-bin-ubuntu-arm64.tar.gz",
        bytes: 4_623_550,
        sha256: "da2e86ac058e1db0281167355428665b82c0d92e4506d186a3894bec55ceefef",
    },
    backends: &["libggml-cpu.so"],
};

fn runtime() -> Option<&'static Runtime> {
    match std::env::consts::ARCH {
        "x86_64" => Some(&X64),
        "aarch64" => Some(&ARM64),
        _ => None,
    }
}

pub(super) fn supported() -> bool {
    runtime().is_some()
}

pub(super) fn paths(profile: &Path) -> (PathBuf, PathBuf) {
    let root = profile.join(DIRECTORY);
    (root.join(BINARY), root.join(MODEL_FILE))
}

pub(super) fn complete(profile: &Path, executable: &Path, model: &Path) -> bool {
    let (managed_executable, managed_model) = paths(profile);
    let runtime_complete = executable != managed_executable
        || runtime().is_some_and(|runtime| layout_exists(&profile.join(DIRECTORY), runtime));
    let model_complete = model != managed_model
        || fs::symlink_metadata(model)
            .is_ok_and(|metadata| metadata.is_file() && metadata.len() == MODEL.bytes);
    runtime_complete && model_complete
}

pub(super) fn configure_command(command: &mut Command, executable: &Path) {
    if let Some(directory) = executable.parent() {
        command
            .env("LD_LIBRARY_PATH", directory)
            .env_remove("GGML_BACKEND_PATH");
    }
}

fn files(runtime: &Runtime) -> impl Iterator<Item = (&'static str, &'static str)> {
    RUNTIME_FILES
        .iter()
        .copied()
        .chain(runtime.backends.iter().map(|name| (*name, *name)))
}

fn extract(archive: File, target: &Path, runtime: &Runtime) -> io::Result<()> {
    let decoder = GzDecoder::new(archive).take(MAX_TAR_SIZE);
    let mut archive = tar::Archive::new(decoder);
    for entry in archive.entries()? {
        let mut entry = entry?;
        let entry_path = entry.path_bytes();
        let Some(name) = entry_path.strip_prefix(runtime.root.as_bytes()) else {
            continue;
        };
        let Some((_, target_name)) = files(runtime).find(|(from, _)| from.as_bytes() == name)
        else {
            continue;
        };
        // Match archive paths against fixed names. The installed libraries get their SONAME
        // directly, so archive links, flags, and extended permissions are never restored.
        if !entry.header().entry_type().is_file()
            || entry.size() == 0
            || entry.size() > MAX_TAR_SIZE
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut out = File::create_new(target.join(target_name))?;
        if io::copy(&mut entry, &mut out)? != entry.size() {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        let mode = if target_name == BINARY { 0o700 } else { 0o600 };
        out.set_permissions(fs::Permissions::from_mode(mode))?;
        out.sync_all()?;
    }
    if !layout_exists(target, runtime) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(())
}

fn layout_exists(target: &Path, runtime: &Runtime) -> bool {
    files(runtime).all(|(_, name)| {
        fs::symlink_metadata(target.join(name)).is_ok_and(|file| file.is_file() && file.len() != 0)
    })
}

fn verified(artifact: &Artifact, bytes: u64, hash: Sha256) -> bool {
    use std::fmt::Write;

    if bytes != artifact.bytes {
        return false;
    }
    let mut hex = String::with_capacity(64);
    for byte in hash.finalize() {
        write!(hex, "{byte:02x}").expect("writing to a String cannot fail");
    }
    hex == artifact.sha256
}

async fn download(
    client: &reqwest::Client,
    artifact: &Artifact,
    path: &Path,
) -> Result<(), String> {
    let mut response = client
        .get(artifact.url)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|_| DOWNLOAD_FAILED)?;
    if response
        .content_length()
        .is_some_and(|size| size != artifact.bytes)
    {
        return Err(VERIFY_FAILED.into());
    }
    let mut file = tokio::fs::File::create_new(path)
        .await
        .map_err(|_| INSTALL_FAILED)?;
    let mut bytes = 0;
    let mut hash = Sha256::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| DOWNLOAD_FAILED)? {
        bytes += chunk.len() as u64;
        if bytes > artifact.bytes {
            return Err(VERIFY_FAILED.into());
        }
        hash.update(&chunk);
        file.write_all(&chunk).await.map_err(|_| INSTALL_FAILED)?;
    }
    if !verified(artifact, bytes, hash) {
        return Err(VERIFY_FAILED.into());
    }
    file.sync_all().await.map_err(|_| INSTALL_FAILED)?;
    Ok(())
}

async fn probe(executable: &Path) -> Result<(), String> {
    let mut command = Command::new(executable);
    configure_command(&mut command, executable);
    let status = timeout(
        Duration::from_secs(8),
        command
            .arg("--help")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .status(),
    )
    .await;
    if !status.is_ok_and(|result| result.is_ok_and(|status| status.success())) {
        return Err(RUNTIME_FAILED.into());
    }
    Ok(())
}

fn publish(staging: &TempDir, source: &Path, target: &Path) -> io::Result<()> {
    let discarded = staging.path().join("previous");
    match fs::rename(target, &discarded) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return fs::rename(source, target);
        }
        Err(error) => return Err(error),
    }
    if let Err(error) = fs::rename(source, target) {
        fs::rename(&discarded, target)?;
        return Err(error);
    }
    Ok(())
}

pub(super) async fn install(profile: &Path) -> Result<(PathBuf, PathBuf), String> {
    let runtime = runtime().ok_or(UNSUPPORTED)?;
    let (executable, model) = paths(profile);
    let target = profile.join(DIRECTORY);

    let staging = tempfile::Builder::new()
        .prefix(".whisper-install-")
        .tempdir_in(profile)
        .map_err(|_| INSTALL_FAILED)?;
    let payload = staging.path().join("runtime");
    fs::DirBuilder::new()
        .mode(0o700)
        .create(&payload)
        .map_err(|_| INSTALL_FAILED)?;
    let archive = staging.path().join("runtime.tar.gz");
    let client = reqwest::Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::limited(8))
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(45))
        .timeout(Duration::from_secs(900))
        .build()
        .map_err(|_| DOWNLOAD_FAILED)?;
    let staged_model = payload.join(MODEL_FILE);
    tokio::try_join!(
        download(&client, &runtime.archive, &archive),
        download(&client, &MODEL, &staged_model)
    )?;
    let extracted = payload.clone();
    tauri::async_runtime::spawn_blocking(move || {
        extract(File::open(archive)?, &extracted, runtime)
    })
    .await
    .map_err(|_| INSTALL_FAILED)?
    .map_err(|_| VERIFY_FAILED)?;
    probe(&payload.join(BINARY)).await?;
    publish(&staging, &payload, &target).map_err(|_| INSTALL_FAILED)?;
    Ok((executable, model))
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{Compression, write::GzEncoder};
    use std::io::Write;

    fn mock_archive(path: &Path, substitute_link: bool) {
        let file = File::create(path).unwrap();
        let mut tar = tar::Builder::new(GzEncoder::new(file, Compression::fast()));
        for (name, _) in files(&ARM64) {
            let mut header = tar::Header::new_gnu();
            let path = format!("{}{name}", ARM64.root);
            if substitute_link && name == BINARY {
                header.set_entry_type(tar::EntryType::Symlink);
                header.set_mode(0o777);
                tar.append_link(&mut header, path, "/tmp/outside").unwrap();
            } else {
                header.set_size(3);
                header.set_mode(0o7777);
                header.set_cksum();
                tar.append_data(&mut header, path, b"abc".as_slice())
                    .unwrap();
            }
        }
        let mut header = tar::Header::new_gnu();
        header.set_size(4);
        header.set_mode(0o7777);
        header.set_cksum();
        tar.append_data(&mut header, "unexpected", b"skip".as_slice())
            .unwrap();
        tar.into_inner().unwrap().finish().unwrap().flush().unwrap();
    }

    #[test]
    fn extraction_installs_only_runtime_files_with_fixed_names_and_modes() {
        let archive = TempDir::new().unwrap();
        let path = archive.path().join("test.tar.gz");
        mock_archive(&path, false);
        let runtime = TempDir::new().unwrap();
        extract(File::open(path).unwrap(), runtime.path(), &ARM64).unwrap();
        let binary = runtime.path().join(BINARY);
        assert_eq!(fs::read(&binary).unwrap(), b"abc");
        assert_eq!(
            binary.metadata().unwrap().permissions().mode() & 0o7777,
            0o700
        );
        assert!(runtime.path().join("libwhisper.so.1").is_file());
        assert!(!runtime.path().join("libwhisper.so.1.9.6").exists());
        assert!(!runtime.path().join("unexpected").exists());
    }

    #[test]
    fn extraction_rejects_a_link_in_place_of_an_expected_executable() {
        let archive = TempDir::new().unwrap();
        let path = archive.path().join("test.tar.gz");
        mock_archive(&path, true);
        let runtime = TempDir::new().unwrap();
        assert!(extract(File::open(path).unwrap(), runtime.path(), &ARM64).is_err());
        assert!(!runtime.path().join(BINARY).exists());
    }

    #[test]
    fn verification_requires_exact_size_and_sha256() {
        let artifact = Artifact {
            url: "",
            bytes: 3,
            sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        };
        assert!(verified(&artifact, 3, Sha256::new_with_prefix(b"abc")));
        assert!(!verified(&artifact, 2, Sha256::new_with_prefix(b"abc")));
        assert!(!verified(&artifact, 3, Sha256::new_with_prefix(b"def")));
    }

    #[test]
    fn managed_readiness_requires_a_complete_layout_and_model() {
        let Some(runtime) = runtime() else {
            return;
        };
        let profile = TempDir::new().unwrap();
        let directory = profile.path().join(DIRECTORY);
        fs::create_dir(&directory).unwrap();
        let (executable, model) = paths(profile.path());
        for (_, name) in files(runtime) {
            fs::write(directory.join(name), b"fixture").unwrap();
        }
        let model_file = File::create(&model).unwrap();
        assert!(!complete(profile.path(), &executable, &model));
        model_file.set_len(MODEL.bytes).unwrap();
        assert!(complete(profile.path(), &executable, &model));
        fs::remove_file(directory.join("libwhisper.so.1")).unwrap();
        assert!(!complete(profile.path(), &executable, &model));
    }
}
