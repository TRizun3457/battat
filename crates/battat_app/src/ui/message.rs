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
    DeleteSelectedServerStopped(Result<IpcResponse, String>),
    DaemonReady(Result<IpcResponse, String>),
    XrayEvent(XrayEvent),
    RetryXrayDownload,
    ImportClipboard,
    ClipboardContents(Option<String>),
    DismissImportStatus,
}
