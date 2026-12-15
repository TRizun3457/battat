use std::io;

use interprocess::local_socket::{
    GenericNamespaced, ToNsName as _, tokio::Stream, traits::tokio::Stream as _,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::{
    core::{IPC_NAME, IpcCommand, IpcResponse},
    error::IpcError,
};

#[derive(Debug)]
pub struct IpcClient {
    name: String,
}

impl Default for IpcClient {
    fn default() -> Self {
        Self {
            name: IPC_NAME.to_string(),
        }
    }
}

impl IpcClient {
    pub fn new(name: String) -> Self {
        Self { name }
    }

    pub async fn send(&self, command: IpcCommand) -> Result<IpcResponse, IpcError> {
        let mut conn =
            Stream::connect(self.name.as_str().to_ns_name::<GenericNamespaced>()?).await?;

        let req_bytes = rmp_serde::to_vec_named(&command)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        let req_len = u32::try_from(req_bytes.len())
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;

        conn.write_all(&req_len.to_le_bytes()).await?;
        conn.write_all(&req_bytes).await?;
        conn.flush().await?;

        let resp_len = conn.read_u32_le().await? as usize;
        let mut resp_buf = vec![0u8; resp_len];
        conn.read_exact(&mut resp_buf).await?;

        let response: IpcResponse = rmp_serde::from_slice(&resp_buf)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;

        Ok(response)
    }
}
