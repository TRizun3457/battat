use std::{borrow::Cow, collections::HashMap};

use crate::{config::security::RealityObject, url::error::XrayUrlError};

impl TryFrom<&HashMap<Cow<'_, str>, Cow<'_, str>>> for RealityObject {
    type Error = XrayUrlError;

    fn try_from(value: &HashMap<Cow<'_, str>, Cow<'_, str>>) -> Result<Self, Self::Error> {
        let server_name = value.get("sni").map(ToString::to_string);
        let fingerprint = value.get("fp").map(ToString::to_string);
        let short_id = value.get("sid").map(ToString::to_string);
        let spider_x = value.get("spx").map(ToString::to_string);
        let password = value.get("pbk").map(ToString::to_string);

        Ok(Self {
            server_name,
            fingerprint,
            password,
            short_id,
            spider_x,
            ..Default::default()
        })
    }
}
