#![expect(
    clippy::absolute_paths,
    reason = "using `Error` or custom names would make it less readable"
)]

use std::io;

use battat_ipc::error::IpcError;
use battat_xray::url::error::XrayUrlError;

use crate::adaptive::AdaptivePatchError;

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("unable to access project dirs")]
    ProjectDirsError,

    #[error("invalid xray config: {0}")]
    InvalidConfigError(&'static str),

    #[error("io error: {0}")]
    IoError(#[from] io::Error),

    #[error("serde toml deserialization error: {0}")]
    TomlDeError(#[from] toml::de::Error),

    #[error("serde toml serialization error: {0}")]
    TomlSerError(#[from] toml::ser::Error),

    #[error("url parse error: {0}")]
    UrlParseError(#[from] url::ParseError),

    #[error("xray url error: {0}")]
    XrayUrlError(#[from] XrayUrlError),

    #[error("serde_json error: {0}")]
    SerdeJsonError(#[from] serde_json::Error),

    #[error("serde_plain error: {0}")]
    SerdePlainError(#[from] serde_plain::Error),

    #[error("daemon error: {0}")]
    DaemonError(String),

    #[error("invalid state: {0}")]
    InvalidStateError(&'static str),

    #[error("path contains non-unicode characters")]
    NonUnicodePathError,

    #[error("ipc error: {0}")]
    IpcError(#[from] IpcError),

    #[error("http error: {0}")]
    HttpError(#[from] reqwest::Error),

    #[error("zip extraction error: {0}")]
    ZipError(#[from] zip::result::ZipError),

    #[error("xray checksum mismatch (expected {expected}, got {actual})")]
    XrayChecksumMismatch { expected: String, actual: String },

    #[error("unable to parse xray checksum file")]
    XrayChecksumParseError,

    #[error("xray installation error: {0}")]
    XrayInstallError(String),

    #[error("unsupported platform: {0}")]
    UnsupportedPlatform(String),

    #[error("configured xray binary not found or unusable: {0}")]
    ConfiguredXrayNotFound(String),

    #[error("configured geodata file not found: {0}")]
    ConfiguredGeodataNotFound(String),

    #[error("import error: {0}")]
    ImportError(String),

    #[error("crypto error: {0}")]
    CryptoError(String),

    #[error("server store error: {0}")]
    ServerStoreError(String),

    #[error("random generation error: {0}")]
    RandomError(String),

    #[error("adaptive profile error: {0}")]
    AdaptiveProfileError(#[from] AdaptivePatchError),

    #[error("config file is corrupted: {0}")]
    CorruptConfigError(String),
}
