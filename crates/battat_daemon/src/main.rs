pub mod error;

use crate::{
    core::IPC_SERVER,
    error::DaemonError,
    handlers::{cleanup_stale_temp_files, on_command, on_error, shutdown_daemon},
};

use tokio::signal;

pub mod core;
mod handlers;

#[tokio::main]
async fn main() -> Result<(), DaemonError> {
    pretty_env_logger::formatted_builder()
        .filter_level(log::LevelFilter::Info)
        .parse_default_env()
        .init();

    cleanup_stale_temp_files();

    let server_task = tokio::spawn(IPC_SERVER.clone().run(on_command, on_error));

    log::info!("daemon started");

    let result: Result<(), DaemonError> = tokio::select! {
        v = server_task => match v {
            Ok(result) => result.map_err(DaemonError::from),
            Err(err) => Err(err.into()),
        },
        _ = signal::ctrl_c() => Ok(()),
    };

    shutdown_daemon().await;

    result
}
