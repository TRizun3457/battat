pub mod finalmask;

use std::{borrow::Cow, collections::HashMap};

use crate::{
    config::{
        StreamSettingsObject,
        finalmask::FinalMaskObject,
        security::{RealityObject, SecurityType, TlsObject},
        transport::{
            GrpcObject, HttpUpgradeObject, HysteriaObject, KcpObject, MasqueObject,
            TransportMethod, WebSocketObject, XhttpObject,
        },
    },
    url::error::XrayUrlError,
};

use url::Url;

impl TryFrom<&Url> for StreamSettingsObject {
    type Error = XrayUrlError;

    fn try_from(value: &Url) -> Result<Self, Self::Error> {
        let mut params: HashMap<Cow<'_, str>, Cow<'_, str>> = value.query_pairs().collect();

        let raw = Cow::from("raw");
        let transport: TransportMethod = serde_plain::from_str(
            params
                .get("type")
                .map(|s| {
                    if s == "tcp" {
                        "raw"
                    } else if s == "splithttp" {
                        "xhttp"
                    } else {
                        s
                    }
                })
                .unwrap_or(&raw),
        )?;

        let none = Cow::from("none");
        let security: SecurityType =
            serde_plain::from_str(params.get("security").unwrap_or(&none).as_ref())?;

        let finalmask = FinalMaskObject::try_from(&params)?;
        let finalmask = if finalmask == FinalMaskObject::default() {
            None
        } else {
            Some(finalmask)
        };

        let mut settings = Self {
            method: Some(transport),
            security: Some(security),
            finalmask,
            ..Default::default()
        };

        match transport {
            TransportMethod::Raw => {}
            TransportMethod::Xhttp => {
                settings.xhttp_settings = Some(XhttpObject::try_from(&params)?);
            }
            TransportMethod::Mkcp => {
                settings.kcp_settings = Some(KcpObject::try_from(&params)?);
            }
            TransportMethod::Grpc => {
                settings.grpc_settings = Some(GrpcObject::try_from(&params)?);
            }
            TransportMethod::Websocket => {
                settings.ws_settings = Some(WebSocketObject::try_from(&params)?);
            }
            TransportMethod::Httpupgrade => {
                settings.httpupgrade_settings = Some(HttpUpgradeObject::try_from(&params)?);
            }
            TransportMethod::Hysteria => {
                match value.username() {
                    "" => {
                        return Err(XrayUrlError::MissingAuth("Hysteria password".to_string()));
                    }
                    password => {
                        params.insert(Cow::from("password"), Cow::from(password));
                    }
                }

                settings.hysteria_settings = Some(HysteriaObject::try_from(&params)?);
            }
            TransportMethod::Masque => {
                settings.masque_settings = Some(MasqueObject::try_from(&params)?);
            }
        }

        match security {
            SecurityType::None => {}
            SecurityType::Reality => {
                settings.reality_settings = Some(RealityObject::try_from(&params)?);
            }
            SecurityType::Tls => {
                settings.tls_settings = Some(TlsObject::try_from(&params)?);
            }
        }

        Ok(settings)
    }
}
