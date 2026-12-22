use std::{
    env::temp_dir,
    fs::{self, File, OpenOptions, TryLockError},
    io::{self, ErrorKind, Write as _},
    mem,
    path::{Path, PathBuf},
    process::{self, Command as StdCommand, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};

use crate::{
    core::{
        DAEMON_STATE, DaemonRunningData,
        DaemonState::{self, Running},
    },
    error::DaemonError,
};

use battat_ipc::{
    core::{IpcCommand, IpcResponse},
    error::IpcError,
};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64_URL_SAFE_NO_PAD};
use sha2::{Digest as _, Sha256};
use tokio::process::Command as ProcessCommand;

const TEMP_CONFIG_PREFIX: &str = "battat-daemon-xray-";

fn command_summary(cmd: &IpcCommand) -> String {
    match cmd {
        IpcCommand::Ping => "Ping".to_string(),
        IpcCommand::Stop => "Stop".to_string(),
        IpcCommand::Start {
            xray_config_json,
            xray_location_asset,
            ..
        } => format!(
            "Start (config_bytes={}, has_location_asset={})",
            xray_config_json.len(),
            xray_location_asset.is_some()
        ),
    }
}

pub async fn on_command(cmd: IpcCommand) -> IpcResponse {
    log::info!("ipc command: {}", command_summary(&cmd));

    let mut state = DAEMON_STATE.lock().await;

    match cmd {
        IpcCommand::Ping => state.status(),
        IpcCommand::Start {
            xray_path,
            xray_config_json,
            xray_location_asset,
        } => {
            state
                .start(
                    &xray_path,
                    &xray_config_json,
                    xray_location_asset.as_deref(),
                )
                .await
        }
        IpcCommand::Stop => state.stop().await,
    }
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "ipc server uses `e.into()` to convert error, creating new instance; this is intended bevaviour"
)]
pub fn on_error(err: IpcError) {
    log::error!("ipc error: {err}");
}

#[cfg(unix)]
fn restrict_file_permissions(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;

    fs::set_permissions(path, fs::Permissions::from_mode(0o600))
}

#[cfg(windows)]
fn current_user_sid() -> io::Result<String> {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    use std::os::windows::process::CommandExt as _;

    let output = StdCommand::new("whoami")
        .args(["/user", "/fo", "csv", "/nh"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()?;

    if !output.status.success() {
        return Err(io::Error::other(
            "unable to resolve current Windows user SID",
        ));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let line = stdout.lines().next().unwrap_or_default().trim();
    let sid = line
        .rsplit(',')
        .next()
        .map(|value| value.trim().trim_matches('"'))
        .filter(|value| value.starts_with("S-"))
        .ok_or_else(|| io::Error::other("unable to parse current Windows user SID"))?;

    Ok(sid.to_string())
}

#[cfg(windows)]
fn restrict_file_permissions(path: &Path) -> io::Result<()> {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    use std::os::windows::process::CommandExt as _;

    let sid = current_user_sid()?;
    let status = StdCommand::new("icacls")
        .arg(path)
        .arg("/inheritance:r")
        .arg("/grant:r")
        .arg(format!("*{sid}:(F)"))
        .arg("*S-1-5-18:(F)")
        .arg("*S-1-5-32-544:(F)")
        .arg("/Q")
        .creation_flags(CREATE_NO_WINDOW)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;

    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "icacls failed with status {status}"
        )))
    }
}

fn create_private_file(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);

    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;

        options.mode(0o600);
    }

    let file = options.open(path)?;

    if let Err(err) = restrict_file_permissions(path) {
        drop(file);
        let _ = fs::remove_file(path);
        return Err(err);
    }

    Ok(file)
}

fn remove_temp_file(path: &Path) {
    match fs::remove_file(path) {
        Ok(()) => {}
        Err(err) if err.kind() == ErrorKind::NotFound => {}
        Err(err) => log::warn!("unable to remove temporary xray file: {err}"),
    }
}

struct TempArtifacts {
    config_path: PathBuf,
    lock_path: PathBuf,
    armed: bool,
}

impl TempArtifacts {
    fn new(config_path: PathBuf, lock_path: PathBuf) -> Self {
        Self {
            config_path,
            lock_path,
            armed: true,
        }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for TempArtifacts {
    fn drop(&mut self) {
        if self.armed {
            remove_temp_file(&self.config_path);
            remove_temp_file(&self.lock_path);
        }
    }
}

fn temp_paths(attempt: u32) -> (PathBuf, PathBuf) {
    let pid = process::id();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    let stem = format!("{TEMP_CONFIG_PREFIX}{pid}-{nanos}-{attempt}");
    let dir = temp_dir();

    (
        dir.join(format!("{stem}.json")),
        dir.join(format!("{stem}.lock")),
    )
}

fn lock_error_to_io(err: TryLockError) -> io::Error {
    match err {
        TryLockError::WouldBlock => io::Error::new(
            ErrorKind::WouldBlock,
            "temporary config lock is already held",
        ),
        TryLockError::Error(err) => err,
    }
}

fn cleanup_stale_temp_files_in(dir: &Path) {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) => {
            log::warn!("unable to scan temporary directory for stale xray files: {err}");
            return;
        }
    };

    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };

        if !name.starts_with(TEMP_CONFIG_PREFIX)
            || !path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("lock"))
        {
            continue;
        }

        let Ok(lock_file) = OpenOptions::new().read(true).write(true).open(&path) else {
            continue;
        };

        match lock_file.try_lock() {
            Ok(()) => {
                let config_path = path.with_extension("json");
                drop(lock_file);
                remove_temp_file(&config_path);
                remove_temp_file(&path);
            }
            Err(TryLockError::WouldBlock) => {
                // The lock is held by a running daemon instance; leave its files intact.
            }
            Err(TryLockError::Error(err)) => {
                log::warn!("unable to inspect stale xray config lock: {err}");
            }
        }
    }
}

pub fn cleanup_stale_temp_files() {
    cleanup_stale_temp_files_in(&temp_dir());
}

pub async fn shutdown_daemon() {
    let mut state = DAEMON_STATE.lock().await;

    if !matches!(&*state, DaemonState::Idle)
        && let Err(err) = state.stop_checked().await
    {
        log::error!("unable to stop xray during daemon shutdown: {err}");
    }
}

impl DaemonState {
    fn status(&self) -> IpcResponse {
        match self {
            DaemonState::Idle => IpcResponse::Stopped,
            DaemonState::Running(data) => IpcResponse::Running {
                started_at: data.started_at,
                pid: data.pid,
                config_hash_b64: data.config_hash_b64.clone(),
            },
        }
    }

    async fn stop(&mut self) -> IpcResponse {
        match self {
            DaemonState::Idle => IpcResponse::Stopped,
            DaemonState::Running(_) => {
                if let Err(err) = self.stop_checked().await {
                    return IpcResponse::Error(err.to_string());
                }

                self.status()
            }
        }
    }

    async fn start(
        &mut self,
        xray_path: &str,
        xray_config: &str,
        xray_location_asset: Option<&str>,
    ) -> IpcResponse {
        if let Running { .. } = self
            && let Err(err) = self.stop_checked().await
        {
            return IpcResponse::Error(err.to_string());
        }

        if let Err(err) = self.start_checked(xray_path, xray_config, xray_location_asset) {
            return IpcResponse::Error(err.to_string());
        }

        self.status()
    }

    fn start_checked(
        &mut self,
        xray_path: &str,
        xray_config: &str,
        xray_location_asset: Option<&str>,
    ) -> Result<(), DaemonError> {
        let ser_bytes = xray_config.as_bytes();

        let config_hash = Sha256::digest(ser_bytes);
        let config_hash_b64 = B64_URL_SAFE_NO_PAD.encode(config_hash);

        for attempt in 0..32 {
            let (config_path, lock_path) = temp_paths(attempt);
            let mut cleanup = TempArtifacts::new(config_path.clone(), lock_path.clone());

            let lock_file = match create_private_file(&lock_path) {
                Ok(file) => file,
                Err(err) if err.kind() == ErrorKind::AlreadyExists => continue,
                Err(err) => return Err(err.into()),
            };

            lock_file.try_lock().map_err(lock_error_to_io)?;

            {
                let mut config_file = create_private_file(&config_path)?;
                config_file.write_all(ser_bytes)?;
                config_file.flush()?;
            }

            let mut command = ProcessCommand::new(xray_path);

            command
                .arg("run")
                .arg("-c")
                .arg(&config_path)
                .kill_on_drop(true);

            if let Some(asset_path) = xray_location_asset {
                // Exact name used by Xray-core (`platform.AssetLocation`).
                command.env("xray.location.asset", asset_path);
            }

            let process = command.spawn()?;

            let Some(pid) = process.id() else {
                let mut process = process;
                let _ = process.start_kill();
                return Err(DaemonError::ProcessIdError("unable to get process id"));
            };

            let started_at = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |duration| duration.as_secs());

            *self = DaemonState::Running(Box::new(DaemonRunningData {
                process,
                pid,
                started_at,
                config_hash_b64,
                config_path,
                lock_file,
            }));
            cleanup.disarm();

            return Ok(());
        }

        Err(DaemonError::IoError(io::Error::new(
            ErrorKind::AlreadyExists,
            "unable to allocate unique temporary xray config path",
        )))
    }

    async fn stop_checked(&mut self) -> Result<(), DaemonError> {
        if matches!(self, DaemonState::Idle) {
            return Err(DaemonError::StateError("trying to stop idle daemon"));
        }

        let old_state = mem::replace(self, DaemonState::Idle);
        let DaemonState::Running(data) = old_state else {
            return Err(DaemonError::StateError("trying to stop idle daemon"));
        };

        let DaemonRunningData {
            mut process,
            config_path,
            lock_file,
            ..
        } = *data;
        let kill_result = process.kill().await;
        drop(process);
        let lock_path = config_path.with_extension("lock");
        drop(lock_file);

        remove_temp_file(&config_path);
        remove_temp_file(&lock_path);

        kill_result?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt as _;

    use super::*;

    fn unique_test_dir() -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.as_nanos());
        let dir = temp_dir().join(format!("battat-daemon-test-{}-{nanos}", process::id()));
        fs::create_dir_all(&dir).expect("create test temp dir");
        dir
    }

    #[test]
    fn command_summary_does_not_include_config_or_path() {
        let summary = command_summary(&IpcCommand::Start {
            xray_path: "secret-path".to_string(),
            xray_config_json: r#"{"uuid":"super-secret-uuid","password":"super-secret-password"}"#
                .to_string(),
            xray_location_asset: None,
        });

        assert!(summary.starts_with("Start"));
        assert!(!summary.contains("super-secret"));
        assert!(!summary.contains("secret-path"));
    }

    #[test]
    fn cleanup_removes_stale_files_and_keeps_active_lock() {
        let dir = unique_test_dir();
        let stale_lock = dir.join("battat-daemon-xray-1-1-0.lock");
        let stale_config = dir.join("battat-daemon-xray-1-1-0.json");
        let active_lock = dir.join("battat-daemon-xray-2-2-0.lock");
        let active_config = dir.join("battat-daemon-xray-2-2-0.json");
        let unrelated = dir.join("config.toml");

        fs::write(&stale_lock, b"").expect("write stale lock");
        fs::write(&stale_config, b"secret").expect("write stale config");
        fs::write(&unrelated, b"settings").expect("write unrelated file");

        let active_file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(&active_lock)
            .expect("create active lock");
        active_file.try_lock().expect("lock active file");
        fs::write(&active_config, b"active secret").expect("write active config");

        cleanup_stale_temp_files_in(&dir);

        assert!(!stale_lock.exists());
        assert!(!stale_config.exists());
        assert!(active_lock.exists());
        assert!(active_config.exists());
        assert!(unrelated.exists());

        drop(active_file);
        cleanup_stale_temp_files_in(&dir);
        assert!(!active_lock.exists());
        assert!(!active_config.exists());
        assert!(unrelated.exists());

        fs::remove_dir_all(&dir).expect("remove test temp dir");
    }

    #[test]
    fn failed_start_removes_temporary_files() {
        let before: Vec<_> = fs::read_dir(temp_dir())
            .expect("read temp dir")
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name();
                name.to_str()
                    .filter(|name| name.starts_with(TEMP_CONFIG_PREFIX))
                    .map(str::to_string)
            })
            .collect();

        let mut state = DaemonState::Idle;
        let result = state.start_checked(
            "battat-definitely-missing-xray-binary",
            r#"{"secret":"value"}"#,
            None,
        );

        assert!(result.is_err());

        let after: Vec<_> = fs::read_dir(temp_dir())
            .expect("read temp dir")
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name();
                name.to_str()
                    .filter(|name| name.starts_with(TEMP_CONFIG_PREFIX))
                    .map(str::to_string)
                    .filter(|name| !before.contains(name))
            })
            .collect();

        assert!(
            after.is_empty(),
            "temporary files were left behind: {after:?}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn private_temp_file_has_owner_only_permissions() {
        let dir = unique_test_dir();
        let path = dir.join("private.json");

        let mut file = create_private_file(&path).expect("create private file");
        file.write_all(b"secret").expect("write secret");
        drop(file);

        let mode = fs::metadata(&path)
            .expect("read metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);

        fs::remove_dir_all(&dir).expect("remove test temp dir");
    }
}
