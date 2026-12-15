use std::{str::Utf8Error, string::FromUtf8Error};

#[derive(Debug, thiserror::Error)]
pub enum XrayUrlError {
    #[error("required key is not found: {0}")]
    RequiredNotFound(String),

    #[error("invalid url format: {0}")]
    InvalidUrlFormat(String),

    #[error("invalid value for {key}: {value}")]
    InvalidValue { key: String, value: String },

    #[error("unsupported protocol: {0}")]
    UnsupportedProtocol(String),

    #[error("missing host")]
    MissingHost,

    #[error("missing port")]
    MissingPort,

    #[error("missing auth data: {0}")]
    MissingAuth(String),

    #[error("serde_json error: {0}")]
    SerdeJsonError(#[from] serde_json::Error),

    #[error("serde_plain error: {0}")]
    SerdePlainError(#[from] serde_plain::Error),

    #[error("base64 decode error: {0}")]
    Base64DecodeError(#[from] base64::DecodeError),

    #[error("utf-8 decode error: {0}")]
    FromUtf8Error(#[from] FromUtf8Error),

    #[error("utf-8 error: {0}")]
    Utf8Error(#[from] Utf8Error),

    #[error("unsupported transport: {0}")]
    UnsupportedTransport(String),

    #[error("feature not yet implemented: {0}")]
    NotImplemented(String),
}
