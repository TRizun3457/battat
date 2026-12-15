use std::time::Duration;

use battat_ipc::{
    client::IpcClient,
    core::{IPC_NAME, IpcCommand, IpcResponse},
};
use tokio::time::sleep;

use crate::error::AppError;

pub async fn wait_for_daemon() -> Result<IpcResponse, AppError> {
    let client = IpcClient::new(IPC_NAME.to_string());

    loop {
        match client.send(IpcCommand::Ping).await {
            Ok(IpcResponse::Error(error)) => {
                return Err(AppError::DaemonError(error));
            }
            Ok(response) => {
                return Ok(response);
            }
            Err(e) => {
                // TODO: display error
                log::info!("daemon not ready: {e}");
                sleep(Duration::from_secs(1)).await;
            }
        }
    }
}

pub async fn toggle_connection(
    connected_at: Option<u64>,
    xray_path: String,
    xray_conf: String,
    xray_location_asset: Option<String>,
) -> Result<IpcResponse, AppError> {
    let ipc_client = IpcClient::default();

    match connected_at {
        Some(_) => Ok(ipc_client.send(IpcCommand::Stop).await?),
        None => Ok(ipc_client
            .send(IpcCommand::Start {
                xray_path,
                xray_config_json: xray_conf,
                xray_location_asset,
            })
            .await?),
    }
}

pub async fn start_server(
    xray_path: String,
    xray_conf: String,
    xray_location_asset: Option<String>,
) -> Result<IpcResponse, AppError> {
    let ipc_client = IpcClient::default();

    Ok(ipc_client
        .send(IpcCommand::Start {
            xray_path,
            xray_config_json: xray_conf,
            xray_location_asset,
        })
        .await?)
}

pub async fn stop_daemon() -> Result<IpcResponse, AppError> {
    let ipc_client = IpcClient::default();

    Ok(ipc_client.send(IpcCommand::Stop).await?)
}
