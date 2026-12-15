use std::{borrow::Cow, collections::HashMap};

use crate::{
    config::outbounds::{VlessFlow, VlessOutboundConfigurationObject},
    url::error::XrayUrlError,
};

use url::Url;

impl TryFrom<&Url> for VlessOutboundConfigurationObject {
    type Error = XrayUrlError;

    fn try_from(value: &Url) -> Result<Self, Self::Error> {
        let host = value.host_str().ok_or(XrayUrlError::MissingHost)?;
        let port = value.port().ok_or(XrayUrlError::MissingPort)?;

        let uuid = value.username();
        if uuid.is_empty() {
            return Err(XrayUrlError::MissingAuth("VLESS UUID".to_string()));
        }

        let params: HashMap<Cow<'_, str>, Cow<'_, str>> = value.query_pairs().collect();

        let none = Cow::from("none");
        let encryption = params.get("encryption").unwrap_or(&none);
        let flow: VlessFlow = serde_plain::from_str(params.get("flow").unwrap_or(&Cow::from("")))?;

        Ok(Self {
            address: Some(host.to_string()),
            port: Some(port),
            id: Some(uuid.to_string()),
            encryption: Some(encryption.to_string()),
            flow: Some(flow),
            ..Default::default()
        })
    }
}
