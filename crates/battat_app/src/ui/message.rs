use battat_ipc::core::IpcResponse;

use crate::{storage::settings::ProxyMode, xray_dl::XrayEvent};

#[derive(Debug, Clone)]
pub enum BattatMessage {
    // for test purposes
    Dummy,
    Tick,
    SetProxyMode(ProxyMode),
    ToggleConnection,
    SwitchServer(usize),
    DeleteSelectedServer,
    DeleteSelectedServerStopped {
        generation: u64,
        result: Result<IpcResponse, String>,
    },
    DaemonReady {
        generation: u64,
        result: Result<IpcResponse, String>,
    },
    DaemonStatus {
        generation: u64,
        result: Result<IpcResponse, String>,
    },
    ReconcileDaemon,
    XrayEvent(XrayEvent),
    RetryXrayDownload,
    ImportClipboard,
    ClipboardContents(Option<String>),
    DismissImportStatus,
}
