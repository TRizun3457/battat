use std::{borrow::Cow, collections::HashMap};

use crate::{config::transport::GrpcObject, url::error::XrayUrlError};

impl TryFrom<&HashMap<Cow<'_, str>, Cow<'_, str>>> for GrpcObject {
    type Error = XrayUrlError;

    fn try_from(value: &HashMap<Cow<'_, str>, Cow<'_, str>>) -> Result<Self, Self::Error> {
        let authority = value.get("authority").map(ToString::to_string);
        let service_name = value.get("serviceName").map(ToString::to_string);

        Ok(Self {
            authority,
            service_name,
            ..Default::default()
        })
    }
}
