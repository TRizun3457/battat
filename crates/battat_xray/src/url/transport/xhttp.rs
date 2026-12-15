use std::{borrow::Cow, collections::HashMap};

use crate::{
    config::transport::{XhttpMode, XhttpObject},
    url::error::XrayUrlError,
};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64_URL_SAFE_NO_PAD};

impl TryFrom<&HashMap<Cow<'_, str>, Cow<'_, str>>> for XhttpObject {
    type Error = XrayUrlError;

    fn try_from(value: &HashMap<Cow<'_, str>, Cow<'_, str>>) -> Result<Self, Self::Error> {
        let root = Cow::from("/");
        let path: String = percent_encoding::percent_decode_str(value.get("path").unwrap_or(&root))
            .decode_utf8()?
            .to_string();

        let host: String = value
            .get("host")
            .ok_or_else(|| XrayUrlError::RequiredNotFound("host".to_string()))?
            .to_string();

        let auto = Cow::from("auto");
        let mode: XhttpMode = serde_plain::from_str(value.get("mode").unwrap_or(&auto))?;

        let mut extra = match value.get("extra") {
            Some(s) => {
                let decoded = B64_URL_SAFE_NO_PAD.decode(s.as_ref())?;
                serde_json::from_slice(&decoded)?
            }
            None => serde_json::Map::new(),
        };

        if let Some(sit) = value.get("sit").map(ToString::to_string) {
            extra.insert(
                "sessionIDTable".to_string(),
                serde_json::to_value(sit).expect("String is always convertible to Value"),
            );
        }
        if let Some(sil) = value.get("sil").map(ToString::to_string) {
            extra.insert(
                "sessionIDLength".to_string(),
                serde_json::to_value(sil).expect("String is always convertible to Value"),
            );
        }

        Ok(Self {
            host: Some(host),
            path: Some(path),
            mode: Some(mode),
            extra: Some(extra),
        })
    }
}
