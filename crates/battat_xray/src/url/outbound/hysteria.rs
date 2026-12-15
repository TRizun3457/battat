use crate::{config::outbounds::HysteriaOutboundConfigurationObject, url::error::XrayUrlError};

use url::Url;

impl TryFrom<&Url> for HysteriaOutboundConfigurationObject {
    type Error = XrayUrlError;

    // TODO: port hopping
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
