use std::{future::Future, io, sync::Arc};

use interprocess::local_socket::{
    GenericNamespaced, ListenerOptions, ToNsName as _, tokio::Stream, traits::tokio::Listener as _,
};
use tokio::{
    io::{AsyncReadExt as _, AsyncWriteExt as _},
    task::JoinSet,
};
use tokio_util::sync::CancellationToken;

use crate::{
    core::{IpcCommand, IpcResponse, MAX_IPC_FRAME_SIZE},
    error::IpcError,
};

pub struct IpcServer {
    name: String,
    shutdown: CancellationToken,
}

impl IpcServer {
    pub fn new(name: String) -> Result<Self, IpcError> {
        Ok(Self {
            name,
            shutdown: CancellationToken::new(),
        })
    }

    pub fn shutdown_token(&self) -> CancellationToken {
        self.shutdown.clone()
    }

    pub fn stop(&self) {
        self.shutdown.cancel();
    }

    async fn handle_connection<C, F>(
        mut connection: Stream,
        conn_shutdown: CancellationToken,
        on_command: Arc<C>,
    ) -> io::Result<()>
    where
        C: (Fn(IpcCommand) -> F) + Sync + Send + 'static,
        F: Future<Output = IpcResponse> + Send + 'static,
    {
        loop {
            let len = tokio::select! {
                () = conn_shutdown.cancelled() => {
                    return Ok(());
                }
                res = connection.read_u32_le() => {
                    match res {
                        Ok(len) => len as usize,
                        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(()),
                        Err(e) => return Err(e),
                    }
                }
            };

            if len > MAX_IPC_FRAME_SIZE {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("IPC frame too large: {len} bytes"),
                ));
            }

            let mut req_buf = vec![0u8; len];
            connection.read_exact(&mut req_buf).await?;

            let command: IpcCommand = rmp_serde::from_slice(&req_buf)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;

            let response: IpcResponse = tokio::select! {
                () = conn_shutdown.cancelled() => {
                    return Ok(());
                }
                response = on_command(command) => response,
            };

            let resp_bytes = rmp_serde::to_vec_named(&response)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;

            if resp_bytes.len() > MAX_IPC_FRAME_SIZE {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("IPC response too large: {} bytes", resp_bytes.len()),
                ));
            }

            let resp_len = u32::try_from(resp_bytes.len())
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;

            connection.write_all(&resp_len.to_le_bytes()).await?;
            connection.write_all(&resp_bytes).await?;
            connection.flush().await?;
        }
    }

    pub async fn run<C, F, E>(self: Arc<Self>, on_command: C, on_error: E) -> Result<(), IpcError>
    where
        C: (Fn(IpcCommand) -> F) + Sync + Send + 'static,
        F: Future<Output = IpcResponse> + Send + 'static,
        E: (Fn(IpcError)) + Sync + Send + 'static,
    {
        let name_ref: &str = &self.name;

        let listener = ListenerOptions::new()
            .name(name_ref.to_ns_name::<GenericNamespaced>()?)
            .try_overwrite(true)
            .create_tokio()?;

        let mut clients: JoinSet<()> = JoinSet::new();

        let on_command = Arc::new(on_command);
        let on_error = Arc::new(on_error);

        loop {
            tokio::select! {
                () = self.shutdown.cancelled() => {
                    break;
                }
                conn = listener.accept() => {
                    let conn = match conn {
                        Ok(c) => c,
                        Err(e) => {
                            (on_error)(e.into());
                            continue;
                        }
                    };

                    let on_command = on_command.clone();
                    let on_error = on_error.clone();
                    let conn_shutdown = self.shutdown.clone();

                    clients.spawn(async move {
                        if let Err(e) = Self::handle_connection(conn, conn_shutdown, on_command).await {
                            (on_error)(e.into());
                        }
                    });
                }
            }
        }

        while let Some(res) = clients.join_next().await {
            if let Err(e) = res {
                (on_error)(io::Error::other(e).into());
            }
        }

        Ok(())
    }
}
