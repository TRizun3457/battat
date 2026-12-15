pub mod error;
pub mod outbound;
pub mod security;
pub mod stream;
pub mod transport;

#[cfg(test)]
mod tests;

use crate::{
    config::{OutboundObject, XrayConfig},
    url::error::XrayUrlError,
};

use url::Url;

impl TryFrom<Url> for XrayConfig {
    type Error = XrayUrlError;

    fn try_from(value: Url) -> Result<Self, Self::Error> {
        Ok(Self {
            outbounds: Some(vec![OutboundObject::try_from(&value)?]),
            ..Default::default()
        })
    }
}
