pub mod hysteria;
pub mod masque;
pub mod shadowsocks;
pub mod vless;

use crate::{
    config::{
        OutboundObject, StreamSettingsObject,
        outbounds::{
            HysteriaOutboundConfigurationObject, MasqueOutboundConfigurationObject,
            OutboundProtocol, ShadowsocksOutboundConfigurationObject,
            VlessOutboundConfigurationObject,
        },
    },
    url::error::XrayUrlError,
};

use url::Url;

impl TryFrom<&Url> for OutboundObject {
    type Error = XrayUrlError;

    fn try_from(value: &Url) -> Result<Self, Self::Error> {
        let scheme = value.scheme();

        let (protocol, settings) = match scheme {
            "vless" => (
                OutboundProtocol::Vless,
                serde_json::to_value(VlessOutboundConfigurationObject::try_from(value)?)?,
            ),
            "hy" | "hy2" | "hysteria" | "hysteria2" => (
                OutboundProtocol::Hysteria,
                serde_json::to_value(HysteriaOutboundConfigurationObject::try_from(value)?)?,
            ),
            "ss" | "shadowsocks" => (
                OutboundProtocol::Shadowsocks,
                serde_json::to_value(ShadowsocksOutboundConfigurationObject::try_from(value)?)?,
            ),
            "masque" => (
                OutboundProtocol::Masque,
                serde_json::to_value(MasqueOutboundConfigurationObject::try_from(value)?)?,
            ),
            other => {
                return Err(XrayUrlError::UnsupportedProtocol(other.to_string()));
            }
        };

        let stream_settings = StreamSettingsObject::try_from(value)?;

        Ok(OutboundObject {
            protocol: Some(protocol),
            settings: Some(
                settings
                    .as_object()
                    .expect("settings should always be object")
                    .clone(),
            ),
            stream_settings: Some(stream_settings),
            ..Default::default()
        })
    }
}
