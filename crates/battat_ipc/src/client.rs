use std::{future::Future, io, time::Duration};

use interprocess::local_socket::{
    GenericNamespaced, ToNsName as _, tokio::Stream, traits::tokio::Stream as _,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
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

fn timeout_error(operation: &str) -> IpcError {
    IpcError::IoError(io::Error::new(
        io::ErrorKind::TimedOut,
        format!("IPC {operation} timed out"),
    ))
}

async fn run_with_timeout<T, F>(operation: &str, limit: Duration, future: F) -> Result<T, IpcError>
where
    F: Future<Output = Result<T, IpcError>>,
{
    timeout(limit, future)
        .await
        .map_err(|_| timeout_error(operation))?
}

async fn connect_endpoint_with<F, Fut>(limit: Duration, connect: F) -> Result<Stream, IpcError>
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = Result<Stream, io::Error>>,
{
    run_with_timeout("connect", limit, async {
        connect().await.map_err(IpcError::from)
    })
    .await
}

async fn connect_endpoint(name: &str, limit: Duration) -> Result<Stream, IpcError> {
    let ns_name = name.to_ns_name::<GenericNamespaced>()?;
    connect_endpoint_with(limit, || Stream::connect(ns_name)).await
}

async fn read_response<R: AsyncRead + Unpin>(conn: &mut R) -> Result<IpcResponse, IpcError> {
    let resp_len = usize::try_from(conn.read_u32_le().await?)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;

    if resp_len == 0 {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "empty IPC response frame").into());
    }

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

async fn read_response_with_timeout<R: AsyncRead + Unpin>(
    conn: &mut R,
    limit: Duration,
) -> Result<IpcResponse, IpcError> {
    run_with_timeout("response", limit, read_response(conn)).await
}

async fn write_request<W: AsyncWrite + Unpin>(
    conn: &mut W,
    req_bytes: &[u8],
) -> Result<(), IpcError> {
    if req_bytes.is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "empty IPC request frame").into());
    }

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
    conn.write_all(req_bytes).await?;
    conn.flush().await?;

    Ok(())
}

impl IpcClient {
    pub fn new(name: String) -> Self {
        Self { name }
    }

    pub async fn send(&self, command: IpcCommand) -> Result<IpcResponse, IpcError> {
        run_with_timeout("operation", IPC_OPERATION_TIMEOUT, self.send_inner(command)).await
    }

    async fn send_inner(&self, command: IpcCommand) -> Result<IpcResponse, IpcError> {
        let mut conn = connect_endpoint(&self.name, IPC_OPERATION_TIMEOUT).await?;

        let req_bytes = rmp_serde::to_vec_named(&command)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        write_request(&mut conn, &req_bytes).await?;

        read_response_with_timeout(&mut conn, IPC_OPERATION_TIMEOUT).await
    }
}

#[cfg(test)]
mod tests {
    use std::future::pending;

    use tokio::io::{duplex, sink};

    use super::*;

    #[tokio::test]
    async fn rejects_empty_response_frame() {
        let (mut writer, mut reader) = duplex(64);
        writer
            .write_all(&0_u32.to_le_bytes())
            .await
            .expect("write empty response length");

        let err = read_response(&mut reader).await.unwrap_err();

        match err {
            IpcError::IoError(err) => {
                assert_eq!(err.kind(), io::ErrorKind::InvalidData);
                assert!(err.to_string().contains("empty IPC response frame"));
            }
        }
    }

    #[tokio::test]
    async fn connect_timeout_is_reported() {
        let err = connect_endpoint_with(Duration::from_millis(50), || {
            pending::<Result<Stream, io::Error>>()
        })
        .await
        .unwrap_err();

        match err {
            IpcError::IoError(err) => {
                assert_eq!(err.kind(), io::ErrorKind::TimedOut);
                assert!(err.to_string().contains("IPC connect timed out"));
            }
        }
    }

    #[tokio::test]
    async fn response_timeout_is_reported() {
        let (_writer, mut reader) = duplex(64);

        let err = read_response_with_timeout(&mut reader, Duration::from_millis(50))
            .await
            .unwrap_err();

        match err {
            IpcError::IoError(err) => {
                assert_eq!(err.kind(), io::ErrorKind::TimedOut);
                assert!(err.to_string().contains("IPC response timed out"));
            }
        }
    }

    #[tokio::test]
    async fn rejects_oversized_request_before_writing() {
        let mut sink = sink();
        let payload = vec![0_u8; MAX_IPC_FRAME_SIZE + 1];

        let err = write_request(&mut sink, &payload).await.unwrap_err();

        match err {
            IpcError::IoError(err) => {
                assert_eq!(err.kind(), io::ErrorKind::InvalidData);
                assert!(err.to_string().contains("IPC request too large"));
            }
        }
    }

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
