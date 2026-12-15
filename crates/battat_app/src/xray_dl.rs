#![expect(
    clippy::absolute_paths,
    reason = "fully qualified paths make external types explicit"
)]

use std::{
    env::consts::{ARCH, OS},
    fmt::Write as _,
    fs,
    io::Read as _,
    path::{Path, PathBuf},
};

use directories::ProjectDirs;
use iced::{
    Task,
    futures::{SinkExt as _, Stream},
};
use sha2::{Digest as _, Sha256};
use tokio::io::AsyncWriteExt as _;

use crate::{error::AppError, ui::message::BattatMessage};

/// Pinned Xray-core release version used by Battat.
pub const XRAY_VERSION: &str = "v26.11.9";

const XRAY_RELEASE_BASE: &str = "https://github.com/XTLS/Xray-core/releases/download";
const VERSION_FILE: &str = "version";

#[derive(Debug, Clone)]
pub enum XrayEvent {
    Downloading { downloaded: u64, total: Option<u64> },
    Verifying,
    Extracting,
    Ready(PathBuf),
    Failed(String),
}

/// Returns the directory where Battat keeps the managed Xray installation.
pub fn xray_dir() -> Result<PathBuf, AppError> {
    let dirs = ProjectDirs::from("", "lapis", "battat").ok_or(AppError::ProjectDirsError)?;
    let dir = dirs.data_dir().join("xray");

    fs::create_dir_all(&dir)?;

    Ok(dir)
}

/// Returns the path to the managed Xray binary.
pub fn xray_binary_path() -> Result<PathBuf, AppError> {
    Ok(managed_binary_path(&xray_dir()?))
}

/// Creates an iced task that ensures Xray is installed, reporting download progress.
///
/// `configured` is an optional user-provided path that takes precedence over the
/// managed installation when it points to an existing file.
pub fn install_task(configured: Option<PathBuf>) -> Task<BattatMessage> {
    Task::run(install_stream(configured), BattatMessage::XrayEvent)
}

fn install_stream(configured: Option<PathBuf>) -> impl Stream<Item = XrayEvent> {
    iced::stream::channel::<XrayEvent>(
        32,
        |mut sender: iced::futures::channel::mpsc::Sender<XrayEvent>| async move {
            let mut progress_sender = sender.clone();

            let result = install(configured, move |event| {
                let _ = progress_sender.try_send(event);
            })
            .await;

            let event = match result {
                Ok(path) => XrayEvent::Ready(path),
                Err(err) => XrayEvent::Failed(err.to_string()),
            };

            let _ = sender.send(event).await;
        },
    )
}

async fn install(
    configured: Option<PathBuf>,
    report: impl FnMut(XrayEvent),
) -> Result<PathBuf, AppError> {
    let dir = xray_dir()?;
    let managed = managed_binary_path(&dir);

    if let Some(path) = configured {
        // A path equal to the managed one was written by older Battat versions,
        // so keep treating it as the auto-managed installation.
        if path == managed {
            return ensure_managed(&dir, &managed, report).await;
        }

        if !usable_binary(&path) {
            return Err(AppError::ConfiguredXrayNotFound(
                path.to_string_lossy().into_owned(),
            ));
        }

        ensure_executable(&path)?;

        return Ok(path);
    }

    ensure_managed(&dir, &managed, report).await
}

async fn ensure_managed(
    dir: &Path,
    managed: &Path,
    mut report: impl FnMut(XrayEvent),
) -> Result<PathBuf, AppError> {
    if managed_install_is_ready(dir, managed) {
        ensure_executable(managed)?;

        return Ok(managed.to_path_buf());
    }

    let asset = release_asset()?;
    let archive_name = format!("{asset}.zip");
    let archive_url = format!("{XRAY_RELEASE_BASE}/{XRAY_VERSION}/{archive_name}");

    let client = reqwest::Client::builder()
        .user_agent(concat!("battat/", env!("CARGO_PKG_VERSION")))
        .build()?;

    report(XrayEvent::Downloading {
        downloaded: 0,
        total: None,
    });

    let archive_path = dir.join(format!("{archive_name}.part"));
    download_archive(&client, &archive_url, &archive_path, &mut report).await?;

    report(XrayEvent::Verifying);
    let expected = fetch_expected_sha256(&client, &format!("{archive_url}.dgst")).await?;
    let actual = sha256_file(&archive_path).await?;

    if !expected.eq_ignore_ascii_case(&actual) {
        let _ = tokio::fs::remove_file(&archive_path).await;
        return Err(AppError::XrayChecksumMismatch { expected, actual });
    }

    report(XrayEvent::Extracting);
    extract_archive(&archive_path, dir).await?;
    let _ = tokio::fs::remove_file(&archive_path).await;

    if !usable_binary(managed) {
        return Err(AppError::XrayInstallError(
            "xray binary is missing after extraction".to_string(),
        ));
    }

    ensure_executable(managed)?;

    if let Err(err) = fs::write(dir.join(VERSION_FILE), XRAY_VERSION) {
        log::warn!("unable to write xray version file: {err}");
    }

    Ok(managed.to_path_buf())
}

async fn download_archive(
    client: &reqwest::Client,
    url: &str,
    path: &Path,
    report: &mut impl FnMut(XrayEvent),
) -> Result<(), AppError> {
    let mut response = client.get(url).send().await?.error_for_status()?;
    let total = response.content_length();
    let mut file = tokio::fs::File::create(path).await?;
    let mut downloaded = 0_u64;

    while let Some(chunk) = response.chunk().await? {
        file.write_all(&chunk).await?;
        downloaded += chunk.len() as u64;

        report(XrayEvent::Downloading { downloaded, total });
    }

    file.flush().await?;

    Ok(())
}

async fn fetch_expected_sha256(client: &reqwest::Client, url: &str) -> Result<String, AppError> {
    let digest = client
        .get(url)
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;

    digest
        .lines()
        .find_map(|line| line.strip_prefix("SHA2-256="))
        .map(|hash| hash.trim().to_ascii_lowercase())
        .ok_or(AppError::XrayChecksumParseError)
}

async fn sha256_file(path: &Path) -> Result<String, AppError> {
    let path = path.to_path_buf();

    tokio::task::spawn_blocking(move || -> Result<String, AppError> {
        let mut file = fs::File::open(path)?;
        let mut hasher = Sha256::new();
        let mut buffer = [0_u8; 16 * 1024];

        loop {
            let read = file.read(&mut buffer)?;

            if read == 0 {
                break;
            }

            hasher.update(&buffer[..read]);
        }

        Ok(to_hex(&hasher.finalize()))
    })
    .await
    .map_err(|err| AppError::XrayInstallError(format!("hashing task failed: {err}")))?
}

async fn extract_archive(archive: &Path, dir: &Path) -> Result<(), AppError> {
    let archive = archive.to_path_buf();
    let dir = dir.to_path_buf();

    tokio::task::spawn_blocking(move || -> Result<(), AppError> {
        let mut zip = zip::ZipArchive::new(fs::File::open(archive)?)?;

        for index in 0..zip.len() {
            let mut entry = zip.by_index(index)?;

            let Some(relative) = entry.enclosed_name() else {
                continue;
            };

            let target = dir.join(relative);

            if entry.is_dir() {
                fs::create_dir_all(target)?;
                continue;
            }

            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }

            let mut output = fs::File::create(target)?;
            std::io::copy(&mut entry, &mut output)?;
        }

        Ok(())
    })
    .await
    .map_err(|err| AppError::XrayInstallError(format!("extraction task failed: {err}")))?
}

fn installed_version(dir: &Path) -> Option<String> {
    fs::read_to_string(dir.join(VERSION_FILE))
        .ok()
        .map(|version| version.trim().to_string())
}

fn usable_binary(path: &Path) -> bool {
    fs::metadata(path)
        .map(|metadata| metadata.is_file() && metadata.len() > 0)
        .unwrap_or(false)
}

fn managed_install_is_ready(dir: &Path, binary: &Path) -> bool {
    if !usable_binary(binary) {
        return false;
    }

    if let Some(version) = installed_version(dir) {
        return version == XRAY_VERSION;
    }

    // The binary is already there, so adopt it instead of downloading again.
    // The sidecar is only an optimization for future launches.
    if let Err(err) = fs::write(dir.join(VERSION_FILE), XRAY_VERSION) {
        log::warn!("unable to write xray version file: {err}");
    }

    true
}

fn managed_binary_path(dir: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        dir.join("xray.exe")
    }

    #[cfg(not(windows))]
    {
        dir.join("xray")
    }
}

fn release_asset() -> Result<&'static str, AppError> {
    release_asset_for(OS, ARCH).ok_or_else(|| AppError::UnsupportedPlatform(format!("{OS}/{ARCH}")))
}

fn release_asset_for(os: &str, arch: &str) -> Option<&'static str> {
    Some(match (os, arch) {
        ("linux", "x86_64") => "Xray-linux-64",
        ("linux", "x86") => "Xray-linux-32",
        ("linux", "aarch64") => "Xray-linux-arm64-v8a",
        ("linux", "arm") => "Xray-linux-arm32-v7a",
        ("linux", "riscv64") => "Xray-linux-riscv64",
        ("linux", "s390x") => "Xray-linux-s390x",
        ("macos", "x86_64") => "Xray-macos-64",
        ("macos", "aarch64") => "Xray-macos-arm64-v8a",
        ("windows", "x86_64") => "Xray-windows-64",
        ("windows", "x86") => "Xray-windows-32",
        ("windows", "aarch64") => "Xray-windows-arm64-v8a",
        ("freebsd", "x86_64") => "Xray-freebsd-64",
        ("freebsd", "x86") => "Xray-freebsd-32",
        ("freebsd", "aarch64") => "Xray-freebsd-arm64-v8a",
        ("freebsd", "arm") => "Xray-freebsd-arm32-v7a",
        ("openbsd", "x86_64") => "Xray-openbsd-64",
        ("openbsd", "x86") => "Xray-openbsd-32",
        ("openbsd", "aarch64") => "Xray-openbsd-arm64-v8a",
        ("openbsd", "arm") => "Xray-openbsd-arm32-v7a",
        _ => return None,
    })
}

fn to_hex(bytes: &[u8]) -> String {
    let mut output = String::with_capacity(bytes.len() * 2);

    for byte in bytes {
        let _ = write!(output, "{byte:02x}");
    }

    output
}

#[cfg(unix)]
fn ensure_executable(path: &Path) -> Result<(), AppError> {
    use std::os::unix::fs::PermissionsExt as _;

    let mut permissions = fs::metadata(path)?.permissions();

    if permissions.mode() & 0o111 == 0 {
        permissions.set_mode(0o755);
        fs::set_permissions(path, permissions)?;
    }

    Ok(())
}

#[cfg(not(unix))]
fn ensure_executable(_path: &Path) -> Result<(), AppError> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_common_platforms() {
        assert_eq!(release_asset_for("linux", "x86_64"), Some("Xray-linux-64"));
        assert_eq!(
            release_asset_for("macos", "aarch64"),
            Some("Xray-macos-arm64-v8a")
        );
        assert_eq!(
            release_asset_for("windows", "x86_64"),
            Some("Xray-windows-64")
        );
        assert_eq!(release_asset_for("plan9", "x86_64"), None);
    }

    #[test]
    fn hex_encoding_is_lowercase() {
        assert_eq!(to_hex(&[0x00, 0xab, 0xff]), "00abff");
    }

    fn test_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("battat-xray-{name}-{}", std::process::id()));

        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("test dir should be created");

        dir
    }

    #[test]
    fn missing_binary_is_not_ready() {
        let dir = test_dir("missing");

        assert!(!managed_install_is_ready(&dir, &dir.join("xray")));

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn existing_binary_without_version_is_adopted() {
        let dir = test_dir("no-version");
        let binary = dir.join("xray");
        fs::write(&binary, b"binary").expect("binary should be written");

        assert!(managed_install_is_ready(&dir, &binary));
        assert_eq!(
            fs::read_to_string(dir.join(VERSION_FILE)).expect("version should be written"),
            XRAY_VERSION
        );

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn matching_version_is_ready() {
        let dir = test_dir("matching");
        let binary = dir.join("xray");
        fs::write(&binary, b"binary").expect("binary should be written");
        fs::write(dir.join(VERSION_FILE), XRAY_VERSION).expect("version should be written");

        assert!(managed_install_is_ready(&dir, &binary));

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn different_version_requires_install() {
        let dir = test_dir("different");
        let binary = dir.join("xray");
        fs::write(&binary, b"binary").expect("binary should be written");
        fs::write(dir.join(VERSION_FILE), "v0.0.0").expect("version should be written");

        assert!(!managed_install_is_ready(&dir, &binary));

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn empty_binary_is_not_ready() {
        let dir = test_dir("empty");
        let binary = dir.join("xray");
        fs::write(&binary, b"").expect("binary should be written");
        fs::write(dir.join(VERSION_FILE), XRAY_VERSION).expect("version should be written");

        assert!(!managed_install_is_ready(&dir, &binary));

        let _ = fs::remove_dir_all(dir);
    }
}
