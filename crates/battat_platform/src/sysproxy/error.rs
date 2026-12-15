use std::{convert::Infallible, io, num::ParseIntError, string::FromUtf8Error};

use crate::sysproxy::common::ManualProxyEntry;

#[derive(Debug, thiserror::Error)]
pub enum SysproxyError {
    #[cfg(target_os = "windows")]
    #[error("winproxy error")]
    WinproxyError(#[from] winproxy::Error),

    #[cfg(target_os = "linux")]
    #[error("gsettings error: {0}")]
    GsettingsError(String),

    #[error(
        "child process exited with non-success exit code: {}",
        .0.map_or("unknown".to_string(), |code| code.to_string())
    )]
    ExitCodeError(Option<i32>),

    #[error("invalid manual proxy entry: {0}")]
    InvalidProxyEntry(ManualProxyEntry),

    #[error("feature not yet implemented: {0}")]
    NotImplemented(String),

    #[error("unsupported os: {0}")]
    UnsupportedOS(String),

    #[error("io error")]
    IoError(#[from] io::Error),

    #[error("int parse error")]
    IntParseError(#[from] ParseIntError),

    #[error("utf-8 parsing error")]
    FromUtf8Error(#[from] FromUtf8Error),

    #[error("this error should be impossible")]
    Infallible(#[from] Infallible),
}
