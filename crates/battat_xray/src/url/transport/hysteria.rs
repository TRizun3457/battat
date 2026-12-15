use std::{borrow::Cow, collections::HashMap};

use crate::{config::transport::HysteriaObject, url::error::XrayUrlError};

impl TryFrom<&HashMap<Cow<'_, str>, Cow<'_, str>>> for HysteriaObject {
    type Error = XrayUrlError;

    // TODO: port hopping
    fn try_from(value: &HashMap<Cow<'_, str>, Cow<'_, str>>) -> Result<Self, Self::Error> {
        let auth: String = value
            .get("password")
            .ok_or_else(|| XrayUrlError::MissingAuth("Hysteria password".to_string()))?
            .to_string();

        // TODO finalmask params
        Ok(Self {
            auth: Some(auth),
            ..Default::default()
        })
    }
}
