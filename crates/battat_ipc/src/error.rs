use std::io;

#[derive(Debug, thiserror::Error)]
pub enum IpcError {
    #[error("io error: {0}")]
    IoError(#[from] io::Error),
}
