pub mod error;

use crate::{
    core::IPC_SERVER,
    error::DaemonError,
    handlers::{on_command, on_error},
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

    let server_task = tokio::spawn(IPC_SERVER.clone().run(on_command, on_error));

    log::info!("daemon started");

    tokio::select! {
        v = server_task => v.unwrap().unwrap(),
        _ = signal::ctrl_c() => {}
    };

    Ok(())
}
