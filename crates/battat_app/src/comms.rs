use std::{future::Future, time::Duration};

use battat_ipc::{
    client::IpcClient,
    core::{IPC_NAME, IpcCommand, IpcResponse},
    error::IpcError,
};
use tokio::time::{Instant, sleep};

use crate::error::AppError;

const DAEMON_START_TIMEOUT: Duration = Duration::from_secs(30);
const DAEMON_RETRY_INTERVAL: Duration = Duration::from_secs(1);

async fn wait_for_daemon_with<F, Fut>(
    timeout_duration: Duration,
    retry_interval: Duration,
    mut ping: F,
) -> Result<IpcResponse, AppError>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<IpcResponse, IpcError>>,
{
    let started_at = Instant::now();
    let mut attempts = 0_u32;

    loop {
        attempts = attempts.saturating_add(1);

        match ping().await {
            Ok(IpcResponse::Error(error)) => return Err(AppError::DaemonError(error)),
            Ok(response) => return Ok(response),
            Err(err) => {
                let elapsed = started_at.elapsed();

                if elapsed >= timeout_duration {
                    return Err(AppError::DaemonError(format!(
                        "daemon did not become ready within {timeout_duration:?} after {attempts} attempt(s): {err}"
                    )));
                }

                log::info!("daemon not ready (attempt {attempts}, elapsed {elapsed:?}): {err}");

                let delay = retry_interval.min(timeout_duration.saturating_sub(elapsed));
                if !delay.is_zero() {
                    sleep(delay).await;
                }
            }
        }
    }
}

pub async fn wait_for_daemon() -> Result<IpcResponse, AppError> {
    let client = IpcClient::new(IPC_NAME.to_string());

    wait_for_daemon_with(DAEMON_START_TIMEOUT, DAEMON_RETRY_INTERVAL, || {
        client.send(IpcCommand::Ping)
    })
    .await
}

pub async fn ping_daemon() -> Result<IpcResponse, AppError> {
    let ipc_client = IpcClient::default();

    Ok(ipc_client.send(IpcCommand::Ping).await?)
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

#[cfg(test)]
mod tests {
    use std::io;

    use super::*;

    #[tokio::test]
    async fn wait_for_daemon_times_out_with_error() {
        let started_at = Instant::now();

        let result = wait_for_daemon_with(
            Duration::from_millis(80),
            Duration::from_millis(20),
            || async {
                Err(IpcError::IoError(io::Error::new(
                    io::ErrorKind::ConnectionRefused,
                    "daemon not running",
                )))
            },
        )
        .await;

        match result {
            Err(AppError::DaemonError(message)) => {
                assert!(message.contains("did not become ready"));
            }
            other => panic!("expected daemon timeout error, got {other:?}"),
        }

        assert!(started_at.elapsed() < Duration::from_secs(2));
    }
}
