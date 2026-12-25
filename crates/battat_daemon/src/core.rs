use std::{
    fs::File,
    path::PathBuf,
    sync::{Arc, LazyLock},
};

use battat_ipc::{core::IPC_NAME, server::IpcServer};
use tokio::{process::Child, sync::Mutex};

pub static DAEMON_STATE: LazyLock<Mutex<DaemonState>> =
    LazyLock::new(|| Mutex::new(DaemonState::Idle));

pub static IPC_SERVER: LazyLock<Arc<IpcServer>> = LazyLock::new(|| {
    Arc::new(IpcServer::new(IPC_NAME.to_string()).expect("IPC server init should be successful"))
});

pub enum DaemonState {
    Idle,
    Running(Box<DaemonRunningData>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TempFileIdentity {
    #[cfg(unix)]
    pub dev: u64,
    #[cfg(unix)]
    pub ino: u64,
    #[cfg(windows)]
    pub volume_serial: u32,
    #[cfg(windows)]
    pub file_index: u64,
}

pub struct DaemonRunningData {
    pub process: Child,
    pub pid: u32,
    pub started_at: u64,
    // Xray serialized JSON SHA256 Base64 (urlsafe no pad)
    pub config_hash_b64: String,
    pub config_path: PathBuf,
    pub lock_file: File,
    pub config_identity: TempFileIdentity,
}
