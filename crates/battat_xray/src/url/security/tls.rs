use std::{borrow::Cow, collections::HashMap};

use crate::{config::security::TlsObject, url::error::XrayUrlError};

impl TryFrom<&HashMap<Cow<'_, str>, Cow<'_, str>>> for TlsObject {
    type Error = XrayUrlError;

    fn try_from(value: &HashMap<Cow<'_, str>, Cow<'_, str>>) -> Result<Self, Self::Error> {
        let server_name = value.get("sni").map(ToString::to_string);
        let fingerprint = value.get("fp").map(ToString::to_string);
        let alpn: Option<Vec<String>> = value
            .get("alpn")
            .map(|s| s.split(',').map(String::from).collect());
        let verify_peer_cert_by_name = value.get("vcn").map(ToString::to_string);
        let pinned_peer_cert_sha256 = value.get("pcs").map(ToString::to_string);

        Ok(Self {
            server_name,
            verify_peer_cert_by_name,
            alpn,
            fingerprint,
            pinned_peer_cert_sha256,
            ..Default::default()
        })
    }
}
