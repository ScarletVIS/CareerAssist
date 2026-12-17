//! Bootstrap uv from a pinned PyPI wheel without a Python interpreter or shell.
use super::STORAGE;
use sha2::{Digest, Sha256};
use std::{
    env,
    ffi::OsString,
    fs,
    io::{self, Cursor},
    path::Path,
    time::Duration,
};

const DOWNLOAD: &str = "Не удалось скачать uv. Проверьте доступ к PyPI и повторите установку. / Could not download uv. Check access to PyPI and retry.";
const VERIFY: &str = "Проверка пакета uv не пройдена. Повторите установку. / The uv package failed verification. Retry the installation.";
const UNSUPPORTED: &str =
    "Для этой системы используйте установку вручную. / Use manual installation on this platform.";

struct Wheel<'a> {
    url: &'static str,
    size: usize,
    sha256: &'a str,
}

// Source: https://pypi.org/pypi/uv/0.13.16/json (urls[].digests.sha256).
fn wheel(os: &str, arch: &str) -> Option<Wheel<'static>> {
    Some(match (os, arch) {
        ("linux", "x86_64") => Wheel {
            url: "https://files.pythonhosted.org/packages/3a/71/c0aa8794ab445f8581776920d3981e12dea1e4fb0ee08820fd293c9cf8b7/uv-0.13.16-py3-none-manylinux2014_x86_64.manylinux_2_17_x86_64.whl",
            size: 18_304_162,
            sha256: "b2d4c03b032f94ccf6bce685225c963b0843ca66593e1644342ff7d66cab6dfb",
        },
        ("linux", "aarch64") => Wheel {
            url: "https://files.pythonhosted.org/packages/18/a6/ef0246d546024bd61958a1fb3587f8fd67a7676ac77e18200914db766287/uv-0.13.16-py3-none-manylinux2014_aarch64.manylinux_2_17_aarch64.musllinux_1_1_aarch64.whl",
            size: 18_605_967,
            sha256: "5d126a0896efaf5f30ad2dac999ec3347ddd1d37c0b77cbd85119c0d66ca03ce",
        },
        ("macos", "x86_64") => Wheel {
            url: "https://files.pythonhosted.org/packages/49/5b/a306d79df5d71ad60e98464255b51a0dc0fe99fca3b2a40bb5c758179086/uv-0.13.16-py3-none-macosx_10_12_x86_64.whl",
            size: 18_256_545,
            sha256: "517a6c0900fb0f828d21becc3cff23418ebc18d70a6827f1e25ad731bf0e24e2",
        },
        ("macos", "aarch64") => Wheel {
            url: "https://files.pythonhosted.org/packages/df/23/922ee60ec482d06335111c9ec0818f538cc3c8ceccebd9e810a804c9443d/uv-0.13.16-py3-none-macosx_11_0_arm64.whl",
            size: 15_227_434,
            sha256: "12c4a629186e0bea6695a0f963e1ca37c151d904f51294e57382ee7adf52f208",
        },
        ("windows", "x86_64") => Wheel {
            url: "https://files.pythonhosted.org/packages/d9/5d/6318671be11b124618ba8df4369b846d0d30d64546cb684e2c0e7b4cc9a2/uv-0.13.16-py3-none-win_amd64.whl",
            size: 16_222_010,
            sha256: "d0215260a0df8454a670ecd50b3b39296fcf1afbc798f313914bd131f4f23cff",
        },
        ("windows", "aarch64") => Wheel {
            url: "https://files.pythonhosted.org/packages/a4/73/5005ee1a9bcf821c724a6e06d89a786f4b474a9258fba3c9e1b4058afd11/uv-0.13.16-py3-none-win_arm64.whl",
            size: 16_448_763,
            sha256: "bc351142d256afd48ab538d17d6b1a5c77ecb5af9a0526d0392119d0d09dbe2e",
        },
        _ => return None,
    })
}

fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn extract(wheel: &Wheel<'_>, bytes: &[u8], dir: &Path) -> Result<OsString, &'static str> {
    if bytes.len() != wheel.size || digest(bytes) != wheel.sha256 {
        return Err(VERIFY);
    }
    let binary = if cfg!(windows) { "uv.exe" } else { "uv" };
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| VERIFY)?;
    let mut entry = zip
        .by_name(&format!("uv-0.13.16.data/scripts/{binary}"))
        .map_err(|_| VERIFY)?;
    let path = dir.join(binary);
    let mut file = fs::File::create_new(&path).map_err(|_| STORAGE)?;
    if io::copy(&mut entry, &mut file).map_err(|_| STORAGE)? != entry.size() {
        return Err(VERIFY);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(0o700))
            .map_err(|_| STORAGE)?;
    }
    Ok(path.into_os_string())
}

pub(super) async fn download(dir: &Path) -> Result<OsString, &'static str> {
    let wheel = wheel(env::consts::OS, env::consts::ARCH).ok_or(UNSUPPORTED)?;
    let mut response = reqwest::Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(45))
        .timeout(Duration::from_secs(600))
        .build()
        .map_err(|_| DOWNLOAD)?
        .get(wheel.url)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|_| DOWNLOAD)?;
    let mut bytes = Vec::with_capacity(wheel.size);
    while let Some(chunk) = response.chunk().await.map_err(|_| DOWNLOAD)? {
        if chunk.len() > wheel.size - bytes.len() {
            return Err(VERIFY);
        }
        bytes.extend_from_slice(&chunk);
    }
    let dir = dir.to_owned();
    tokio::task::spawn_blocking(move || extract(&wheel, &bytes, &dir))
        .await
        .map_err(|_| VERIFY)?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::{ZipWriter, write::SimpleFileOptions};

    #[test]
    fn bootstrap_is_pinned_for_desktop_platforms() {
        for os in ["linux", "windows", "macos"] {
            for arch in ["x86_64", "aarch64"] {
                let wheel = wheel(os, arch).unwrap();
                assert!(
                    wheel
                        .url
                        .starts_with("https://files.pythonhosted.org/packages/")
                );
                assert!(wheel.url.contains("/uv-0.13.16-py3-none-"));
                assert_eq!(wheel.sha256.len(), 64);
                assert!(wheel.sha256.bytes().all(|byte| byte.is_ascii_hexdigit()));
            }
        }
        assert!(wheel("linux", "unknown").is_none());
    }

    #[test]
    fn only_extract_the_expected_executable_after_verification() {
        let root = tempfile::tempdir().unwrap();
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        let filename = format!("uv{}", env::consts::EXE_SUFFIX);
        for name in [
            format!("uv-0.13.16.data/scripts/{filename}"),
            "other".into(),
        ] {
            zip.start_file(name, SimpleFileOptions::default()).unwrap();
            zip.write_all(b"fixture").unwrap();
        }
        let mut bytes = zip.finish().unwrap().into_inner();
        let mut fixture = wheel("linux", "x86_64").unwrap();
        fixture.size = bytes.len();
        let digest = digest(&bytes);
        let fixture = Wheel {
            sha256: &digest,
            ..fixture
        };
        assert_eq!(
            extract(&fixture, &bytes[..bytes.len() - 1], root.path()),
            Err(VERIFY)
        );
        // A change in the ZIP timestamp leaves a readable archive.
        bytes[10] ^= 1;
        assert_eq!(extract(&fixture, &bytes, root.path()), Err(VERIFY));
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 0);
        bytes[10] ^= 1;
        let bin = extract(&fixture, &bytes, root.path()).unwrap();
        assert_eq!(Path::new(&bin), root.path().join(filename));
        assert_eq!(fs::read(bin).unwrap(), b"fixture");
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 1);
    }
}
