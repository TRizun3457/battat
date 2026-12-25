pub mod error;

use std::time::Duration;

use crate::{
    core::IPC_SERVER,
    error::DaemonError,
    handlers::{cleanup_stale_temp_files, on_command, on_error, shutdown_daemon},
    instance::InstanceLock,
};

use tokio::{signal, time::timeout};

pub mod core;
mod handlers;
mod instance;

const SERVER_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);

#[tokio::main]
async fn main() -> Result<(), DaemonError> {
    pretty_env_logger::formatted_builder()
        .filter_level(log::LevelFilter::Info)
        .parse_default_env()
        .init();

    let Some(instance_lock) = InstanceLock::acquire()? else {
        log::warn!("another battat daemon instance is already running; exiting");
        return Ok(());
    };

    cleanup_stale_temp_files();

    let mut server_task = tokio::spawn(IPC_SERVER.clone().run(on_command, on_error));

    log::info!("daemon started");

    let (mut result, server_finished): (Result<(), DaemonError>, bool) = tokio::select! {
        server_result = &mut server_task => {
            let result = match server_result {
                Ok(inner) => inner.map_err(DaemonError::from),
                Err(err) => Err(err.into()),
            };
            (result, true)
        }
        _ = signal::ctrl_c() => (Ok(()), false),
    };

    IPC_SERVER.stop();

    if !server_finished {
        if let Ok(joined) = timeout(SERVER_SHUTDOWN_TIMEOUT, &mut server_task).await {
            let server_result: Result<(), DaemonError> = match joined {
                Ok(inner) => inner.map_err(DaemonError::from),
                Err(err) => Err(err.into()),
            };

            if let Err(err) = server_result
                && matches!(result, Ok(()))
            {
                result = Err(err);
            }
        } else {
            log::warn!("ipc server did not stop within {SERVER_SHUTDOWN_TIMEOUT:?}; aborting");
            server_task.abort();
            let _ = server_task.await;
        }
    }

    shutdown_daemon().await;

    drop(instance_lock);

    result
}
