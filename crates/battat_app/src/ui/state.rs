use std::path::PathBuf;

use battat_ipc::client::IpcClient;

use crate::storage::{model::PersistentDataInternal, settings::ProxyMode};

#[derive(Debug, Clone, Default)]
pub enum XrayStatus {
    #[default]
    Checking,
    Downloading {
        progress: f32,
    },
    Installing,
    Ready,
    Failed(String),
}

#[derive(Debug, Clone)]
pub enum ImportStatus {
    Success(String),
    Partial {
        imported: usize,
        duplicates: usize,
        errors: Vec<String>,
    },
    Error(Vec<String>),
    EmptyClipboard,
}

#[derive(Debug, Default)]
pub struct BattatState {
    pub search_query: String,
    pub proxy_mode: ProxyMode,
    pub persistance: PersistentDataInternal,
    pub ipc_client: IpcClient,
    pub selected_server: Option<usize>,
    pub pending_delete: Option<usize>,
    pub connected_at: Option<u64>,
    pub is_synced: bool,
    pub sync_generation: u64,
    pub xray_status: XrayStatus,
    pub xray_path: Option<PathBuf>,
    pub last_error: Option<String>,
    pub import_status: Option<ImportStatus>,
}

impl BattatState {
    pub fn xray_ready(&self) -> bool {
        matches!(self.xray_status, XrayStatus::Ready)
    }
}
