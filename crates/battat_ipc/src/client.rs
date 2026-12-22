use std::{io, time::Duration};

use interprocess::local_socket::{
    GenericNamespaced, ToNsName as _, tokio::Stream, traits::tokio::Stream as _,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt},
    time::timeout,
};

use crate::{
    core::{IPC_NAME, IpcCommand, IpcResponse, MAX_IPC_FRAME_SIZE},
    error::IpcError,
};

const IPC_OPERATION_TIMEOUT: Duration = Duration::from_secs(10);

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

async fn read_response<R: AsyncRead + Unpin>(conn: &mut R) -> Result<IpcResponse, IpcError> {
    let resp_len = usize::try_from(conn.read_u32_le().await?)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;

    if resp_len > MAX_IPC_FRAME_SIZE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("IPC response too large: {resp_len} bytes"),
        )
        .into());
    }

    let mut resp_buf = vec![0_u8; resp_len];
    conn.read_exact(&mut resp_buf).await?;

    let response: IpcResponse = rmp_serde::from_slice(&resp_buf)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;

    Ok(response)
}

impl IpcClient {
    pub fn new(name: String) -> Self {
        Self { name }
    }

    pub async fn send(&self, command: IpcCommand) -> Result<IpcResponse, IpcError> {
        timeout(IPC_OPERATION_TIMEOUT, self.send_inner(command))
            .await
            .map_err(|_| {
                IpcError::IoError(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "IPC operation timed out",
                ))
            })?
    }

    async fn send_inner(&self, command: IpcCommand) -> Result<IpcResponse, IpcError> {
        let mut conn =
            Stream::connect(self.name.as_str().to_ns_name::<GenericNamespaced>()?).await?;

        let req_bytes = rmp_serde::to_vec_named(&command)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;

        if req_bytes.len() > MAX_IPC_FRAME_SIZE {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("IPC request too large: {} bytes", req_bytes.len()),
            )
            .into());
        }

        let req_len = u32::try_from(req_bytes.len())
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;

        conn.write_all(&req_len.to_le_bytes()).await?;
        conn.write_all(&req_bytes).await?;
        conn.flush().await?;

        read_response(&mut conn).await
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::duplex;

    use super::*;

    #[tokio::test]
    async fn rejects_oversized_response_before_allocation() {
        let (mut writer, mut reader) = duplex(64);
        let oversized = u32::try_from(MAX_IPC_FRAME_SIZE + 1).expect("frame size fits u32");

        let task = tokio::spawn(async move {
            writer
                .write_all(&oversized.to_le_bytes())
                .await
                .expect("write frame length");
        });

        let err = read_response(&mut reader).await.unwrap_err();

        match err {
            IpcError::IoError(err) => assert_eq!(err.kind(), io::ErrorKind::InvalidData),
        }

        task.await.expect("writer task should finish");
    }

    #[tokio::test]
    async fn rejects_truncated_response() {
        let (mut writer, mut reader) = duplex(64);
        let frame_len = 10_u32;

        let task = tokio::spawn(async move {
            writer
                .write_all(&frame_len.to_le_bytes())
                .await
                .expect("write frame length");
            writer
                .write_all(&[1, 2, 3])
                .await
                .expect("write partial body");
            drop(writer);
        });

        let err = read_response(&mut reader).await.unwrap_err();

        match err {
            IpcError::IoError(err) => assert_eq!(err.kind(), io::ErrorKind::UnexpectedEof),
        }

        task.await.expect("writer task should finish");
    }

    #[tokio::test]
    async fn rejects_corrupted_response() {
        let (mut writer, mut reader) = duplex(64);
        let payload = [0xFF_u8; 8];
        let frame_len = u32::try_from(payload.len()).expect("payload length fits u32");

        let task = tokio::spawn(async move {
            writer
                .write_all(&frame_len.to_le_bytes())
                .await
                .expect("write frame length");
            writer
                .write_all(&payload)
                .await
                .expect("write corrupted payload");
        });

        let err = read_response(&mut reader).await.unwrap_err();

        match err {
            IpcError::IoError(err) => assert_eq!(err.kind(), io::ErrorKind::InvalidData),
        }

        task.await.expect("writer task should finish");
    }
}
