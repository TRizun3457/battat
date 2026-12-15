use crate::{config::outbounds::MasqueOutboundConfigurationObject, url::error::XrayUrlError};

use url::Url;

impl TryFrom<&Url> for MasqueOutboundConfigurationObject {
    type Error = XrayUrlError;

    fn try_from(value: &Url) -> Result<Self, Self::Error> {
        let host = value.host_str().ok_or(XrayUrlError::MissingHost)?;
        let port = value.port().ok_or(XrayUrlError::MissingPort)?;

        Ok(Self {
            address: Some(host.to_string()),
            port: Some(port),
            ..Default::default()
        })
    }
}
