use crate::{config::outbounds::ShadowsocksOutboundConfigurationObject, url::error::XrayUrlError};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64_URL_SAFE_NO_PAD};

use url::Url;

fn extract_modern(
    auth_b64: &str,
    host: &str,
    port: u16,
) -> Result<ShadowsocksOutboundConfigurationObject, XrayUrlError> {
    if auth_b64.is_empty() {
        return Err(XrayUrlError::InvalidUrlFormat(
            "Invalid Shadowsocks Modern body (empty)".to_string(),
        ));
    }

    let auth = String::from_utf8(B64_URL_SAFE_NO_PAD.decode(auth_b64)?)?;

    let (method, password) = auth.split_once(':').ok_or_else(|| {
        XrayUrlError::InvalidUrlFormat(
            "Invalid Shadowsocks Modern body (method:password delimiter not found)".to_string(),
        )
    })?;

    Ok(ShadowsocksOutboundConfigurationObject {
        address: Some(host.to_string()),
        port: Some(port),
        method: Some(method.to_string()),
        password: Some(password.to_string()),
        ..Default::default()
    })
}

fn extract_sip(body_b64: &str) -> Result<ShadowsocksOutboundConfigurationObject, XrayUrlError> {
    if body_b64.is_empty() {
        return Err(XrayUrlError::InvalidUrlFormat(
            "Invalid Shadowsocks SIP002 body (empty)".to_string(),
        ));
    }

    let body = String::from_utf8(B64_URL_SAFE_NO_PAD.decode(body_b64)?)?;

    let (auth, addr) = body.split_once('@').ok_or_else(|| {
        XrayUrlError::InvalidUrlFormat(
            "Invalid Shadowsocks SIP002 body (auth@addr delimiter not found)".to_string(),
        )
    })?;

    let (host, port) = addr.rsplit_once(':').ok_or_else(|| {
        XrayUrlError::InvalidUrlFormat(
            "Invalid Shadowsocks SIP002 body (host:port delimiter not found)".to_string(),
        )
    })?;

    let port: u16 = port.parse().map_err(|e| {
        XrayUrlError::InvalidUrlFormat(format!(
            "Invalid Shadowsocks SIP002 body (invalid port): {e:?}"
        ))
    })?;

    let (method, password) = auth.split_once(':').ok_or_else(|| {
        XrayUrlError::InvalidUrlFormat(
            "Invalid Shadowsocks SIP002 body (method:password delimiter not found)".to_string(),
        )
    })?;

    Ok(ShadowsocksOutboundConfigurationObject {
        address: Some(host.to_string()),
        port: Some(port),
        method: Some(method.to_string()),
        password: Some(password.to_string()),
        ..Default::default()
    })
}

impl TryFrom<&Url> for ShadowsocksOutboundConfigurationObject {
    type Error = XrayUrlError;

    fn try_from(value: &Url) -> Result<Self, Self::Error> {
        let host = value.host_str().ok_or(XrayUrlError::MissingHost)?;
        let port = value.port();

        if let Some(port) = port {
            extract_modern(value.username(), host, port)
        } else {
            extract_sip(value.username())
        }
    }
}
