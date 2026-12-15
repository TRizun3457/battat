use std::str::FromStr;

use battat_xray::config::XrayConfig;
use url::Url;

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64_URL_SAFE_NO_PAD};
use sha2::{Digest as _, Sha256};

use crate::{
    error::AppError, preprocess::preprocess_xray_config, storage::settings::BattatSettings,
};

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct PersistentDataToml {
    pub servers: Vec<ServerToml>,
    pub settings: BattatSettings,
}

#[derive(Debug, Clone, Default)]
pub struct PersistentDataInternal {
    pub servers: Vec<ServerInternal>,
    pub settings: BattatSettings,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ServerToml {
    pub name: String,
    pub description: String,
    pub connection_config: ConnectionConfigToml,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(tag = "type", content = "content", rename_all = "kebab-case")]
pub enum ConnectionConfigToml {
    Url(String),
    Json(String),
}

#[derive(Debug, Clone)]
pub struct ServerInternal {
    pub name: String,
    pub description: String,
    pub ser_conn_config: ConnectionConfigToml,

    pub deser_conn_config: XrayConfig,
    pub serialized_json: String,

    pub json_hash: String,

    pub protocol_stack: String,
}

impl TryFrom<PersistentDataToml> for PersistentDataInternal {
    type Error = AppError;

    fn try_from(value: PersistentDataToml) -> Result<Self, Self::Error> {
        let mut data = Self {
            servers: value
                .servers
                .into_iter()
                .map(ServerInternal::try_from)
                .collect::<Result<Vec<ServerInternal>, AppError>>()?,

            settings: value.settings,
        };

        let Self { servers, settings } = &mut data;

        servers
            .iter_mut()
            .try_for_each(|server| server.finalize(settings))?;

        Ok(data)
    }
}

impl ServerInternal {
    fn finalize(&mut self, settings: &BattatSettings) -> Result<(), AppError> {
        preprocess_xray_config(&mut self.deser_conn_config, settings)?;

        self.serialized_json = serde_json::to_string(&self.deser_conn_config)?;
        self.json_hash =
            B64_URL_SAFE_NO_PAD.encode(Sha256::digest(self.serialized_json.as_bytes()));

        Ok(())
    }
}

impl PersistentDataInternal {
    pub fn server_index_by_hash(&self, hash: &str) -> Option<usize> {
        self.servers
            .iter()
            .position(|server| server.json_hash == hash)
    }

    /// Resolves the persisted selection to a server index.
    ///
    /// Falls back to the first server when the saved hash no longer exists, so
    /// a non-empty list always has a valid selection.
    pub fn selected_server_index(&self) -> Option<usize> {
        self.settings
            .selected_server_hash
            .as_deref()
            .and_then(|hash| self.server_index_by_hash(hash))
            .or_else(|| (!self.servers.is_empty()).then_some(0))
    }

    /// Adds a server parsed from a URL or JSON config.
    ///
    /// Returns `false` when an equivalent server already exists.
    pub fn import_server(&mut self, server: ServerToml) -> Result<bool, AppError> {
        let mut server = ServerInternal::try_from(server)?;

        if server.name.trim().is_empty() {
            server.name = server
                .protocol_stack
                .split(" / ")
                .next()
                .unwrap_or("SERVER")
                .to_string();
        }

        server.finalize(&self.settings)?;

        if self
            .servers
            .iter()
            .any(|existing| existing.json_hash == server.json_hash)
        {
            return Ok(false);
        }

        self.servers.push(server);

        Ok(true)
    }
}

impl TryFrom<PersistentDataInternal> for PersistentDataToml {
    type Error = AppError;

    fn try_from(value: PersistentDataInternal) -> Result<Self, Self::Error> {
        Ok(Self {
            servers: value
                .servers
                .into_iter()
                .map(ServerToml::try_from)
                .collect::<Result<Vec<ServerToml>, AppError>>()?,
            settings: value.settings,
        })
    }
}

impl TryFrom<ServerToml> for ServerInternal {
    type Error = AppError;

    fn try_from(value: ServerToml) -> Result<Self, Self::Error> {
        let connection_config = match &value.connection_config {
            ConnectionConfigToml::Url(url) => XrayConfig::try_from(Url::from_str(url)?)?,
            ConnectionConfigToml::Json(json) => serde_json::from_str(json)?,
        };

        let serialized_json = serde_json::to_string(&connection_config)?;

        let json_hash = B64_URL_SAFE_NO_PAD.encode(Sha256::digest(serialized_json.as_bytes()));

        let Some(outbounds) = &connection_config.outbounds else {
            return Err(AppError::InvalidConfigError("outbounds is None"));
        };

        let Some(outbound) = outbounds.first() else {
            return Err(AppError::InvalidConfigError("outbounds is empty list"));
        };

        let Some(protocol) = &outbound.protocol else {
            return Err(AppError::InvalidConfigError("outbound has no protocol"));
        };

        let Some(stream_settings) = &outbound.stream_settings else {
            return Err(AppError::InvalidConfigError(
                "outbound has no stream settings",
            ));
        };

        let Some(transport_method) = stream_settings.method else {
            return Err(AppError::InvalidConfigError(
                "outbound stream settings has no transport",
            ));
        };

        let Some(security_type) = stream_settings.security else {
            return Err(AppError::InvalidConfigError(
                "outbound stream settings has no security type",
            ));
        };

        let protocol_stack = format!(
            "{} / {} / {}",
            serde_plain::to_string(&protocol)?.to_ascii_uppercase(),
            serde_plain::to_string(&transport_method)?.to_ascii_uppercase(),
            serde_plain::to_string(&security_type)?.to_ascii_uppercase()
        );

        Ok(Self {
            name: value.name,
            description: value.description,
            ser_conn_config: value.connection_config,
            deser_conn_config: connection_config,
            serialized_json,
            json_hash,
            protocol_stack,
        })
    }
}

impl TryFrom<ServerInternal> for ServerToml {
    type Error = AppError;

    fn try_from(value: ServerInternal) -> Result<Self, Self::Error> {
        Ok(Self {
            name: value.name,
            description: value.description,
            connection_config: value.ser_conn_config,
        })
    }
}
