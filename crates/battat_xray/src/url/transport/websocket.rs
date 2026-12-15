use std::{borrow::Cow, collections::HashMap};

use crate::{config::transport::WebSocketObject, url::error::XrayUrlError};

impl TryFrom<&HashMap<Cow<'_, str>, Cow<'_, str>>> for WebSocketObject {
    type Error = XrayUrlError;

    fn try_from(value: &HashMap<Cow<'_, str>, Cow<'_, str>>) -> Result<Self, Self::Error> {
        let root = Cow::from("/");
        let path: String = percent_encoding::percent_decode_str(value.get("path").unwrap_or(&root))
            .decode_utf8()?
            .to_string();

        let host: Option<String> = value.get("host").map(ToString::to_string);

        // TODO: add headers support
        Ok(Self {
            path: Some(path),
            host,
            ..Default::default()
        })
    }
}
