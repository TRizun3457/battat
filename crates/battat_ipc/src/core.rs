pub const IPC_NAME: &str = "battat_daemon";
pub const MAX_IPC_FRAME_SIZE: usize = 16 * 1024 * 1024;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub enum IpcCommand {
    Ping,
    Start {
        xray_path: String,
        xray_config_json: String,
        #[serde(default)]
        xray_location_asset: Option<String>,
    },
    Stop,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(tag = "type", content = "content", rename_all = "kebab-case")]
pub enum IpcResponse {
    Stopped,
    Error(String),
    Running {
        started_at: u64,
        pid: u32,
        config_hash_b64: String,
    },
}
