use std::io;

use battat_ipc::error::IpcError;
use tokio::task::JoinError;

#[derive(Debug, thiserror::Error)]
pub enum DaemonError {
    #[error("ipc error: {0}")]
    IpcError(#[from] IpcError),

    #[error("tokio join error: {0}")]
    JoinError(#[from] JoinError),

    #[error("serde json error: {0}")]
    JsonError(#[from] serde_json::Error),

    #[error("io error: {0}")]
    IoError(#[from] io::Error),

    #[error("process id error: {0}")]
    ProcessIdError(&'static str),

    #[error("state error: {0}")]
    StateError(&'static str),
}
