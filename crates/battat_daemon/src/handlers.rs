use std::{
    env::temp_dir,
    fs::File,
    io::Write,
    time::{SystemTime, UNIX_EPOCH},
};

use crate::{
    core::{
        DAEMON_STATE, DaemonRunningData,
        DaemonState::{self, Running},
    },
    error::DaemonError,
};

use battat_ipc::{
    core::{IpcCommand, IpcResponse},
    error::IpcError,
};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64_URL_SAFE_NO_PAD};
use sha2::{Digest as _, Sha256};
use tokio::process::Command;

pub async fn on_command(cmd: IpcCommand) -> IpcResponse {
    let mut state = DAEMON_STATE.lock().await;

    log::info!("{cmd:?}");

    match cmd {
        IpcCommand::Ping => state.status(),
        IpcCommand::Start {
            xray_path,
            xray_config_json,
            xray_location_asset,
        } => {
            state
                .start(
                    &xray_path,
                    &xray_config_json,
                    xray_location_asset.as_deref(),
                )
                .await
        }
        IpcCommand::Stop => state.stop().await,
    }
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "ipc server uses `e.into()` to convert error, creating new instance; this is intended bevaviour"
)]
pub fn on_error(err: IpcError) {
    log::error!("Error: {err}");
}

impl DaemonState {
    fn status(&self) -> IpcResponse {
        match self {
            DaemonState::Idle => IpcResponse::Stopped,
            DaemonState::Running(data) => IpcResponse::Running {
                started_at: data.started_at,
                pid: data.pid,
                config_hash_b64: data.config_hash_b64.clone(),
            },
        }
    }

    async fn stop(&mut self) -> IpcResponse {
        match self {
            DaemonState::Idle => IpcResponse::Stopped,
            DaemonState::Running(_) => {
                if let Err(err) = self.stop_checked().await {
                    return IpcResponse::Error(err.to_string());
                }

                self.status()
            }
        }
    }

    async fn start(
        &mut self,
        xray_path: &str,
        xray_config: &str,
        xray_location_asset: Option<&str>,
    ) -> IpcResponse {
        if let Running { .. } = self
            && let Err(err) = self.stop_checked().await
        {
            return IpcResponse::Error(err.to_string());
        }

        if let Err(err) = self.start_checked(xray_path, xray_config, xray_location_asset) {
            return IpcResponse::Error(err.to_string());
        }

        self.status()
    }

    fn start_checked(
        &mut self,
        xray_path: &str,
        xray_config: &str,
        xray_location_asset: Option<&str>,
    ) -> Result<(), DaemonError> {
        let ser_bytes = xray_config.as_bytes();

        let config_hash = Sha256::digest(ser_bytes);
        let config_hash_b64 = B64_URL_SAFE_NO_PAD.encode(config_hash);

        let config_path = temp_dir().join(format!("battat-daemon-xray-{config_hash_b64}.json"));

        {
            let mut file = File::create(&config_path)?;
            file.write_all(ser_bytes)?;
            file.flush()?;
        }

        let mut command = Command::new(xray_path);

        command
            .arg("run")
            .arg("-c")
            .arg(&config_path)
            .kill_on_drop(true);

        if let Some(asset_path) = xray_location_asset {
            // Exact name used by Xray-core (`platform.AssetLocation`).
            command.env("xray.location.asset", asset_path);
        }

        let process = command.spawn()?;

        let pid = process
            .id()
            .ok_or(DaemonError::ProcessIdError("unable to get process id"))?;

        let started_at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("time can't go backwards")
            .as_secs();

        *self = DaemonState::Running(Box::new(DaemonRunningData {
            process,
            pid,
            started_at,
            config_hash_b64,
            config_path,
        }));

        Ok(())
    }

    async fn stop_checked(&mut self) -> Result<(), DaemonError> {
        match self {
            DaemonState::Idle => Err(DaemonError::StateError("trying to stop idle daemon")),
            DaemonState::Running(data) => {
                data.process.kill().await?;
                *self = DaemonState::Idle;
                Ok(())
            }
        }
    }
}
