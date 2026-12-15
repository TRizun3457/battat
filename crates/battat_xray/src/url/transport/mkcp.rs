use std::{borrow::Cow, collections::HashMap};

use crate::{config::transport::KcpObject, url::error::XrayUrlError};

impl TryFrom<&HashMap<Cow<'_, str>, Cow<'_, str>>> for KcpObject {
    type Error = XrayUrlError;

    fn try_from(value: &HashMap<Cow<'_, str>, Cow<'_, str>>) -> Result<Self, Self::Error> {
        let mtu: Option<u16> = value
            .get("mtu")
            .map(|v| {
                v.parse().map_err(|_| XrayUrlError::InvalidValue {
                    key: "mtu".to_string(),
                    value: v.to_string(),
                })
            })
            .transpose()?;

        let tti: Option<u8> = value
            .get("tti")
            .map(|v| {
                v.parse().map_err(|_| XrayUrlError::InvalidValue {
                    key: "tti".to_string(),
                    value: v.to_string(),
                })
            })
            .transpose()?;

        Ok(Self {
            mtu,
            tti,
            ..Default::default()
        })
    }
}
