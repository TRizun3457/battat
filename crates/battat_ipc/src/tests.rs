use std::{
    future::pending,
    io, process,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use interprocess::local_socket::{
    GenericNamespaced, ListenerOptions, ToNsName as _,
    tokio::Stream,
    traits::tokio::{Listener as _, Stream as _},
};
use tokio::{
    io::{AsyncReadExt as _, AsyncWriteExt as _, duplex},
    sync::{Barrier, mpsc::unbounded_channel},
    time::{sleep, timeout},
};
use tokio_util::sync::CancellationToken;

use crate::{
    client::IpcClient,
    core::{IpcCommand, IpcResponse, MAX_IPC_FRAME_SIZE},
    error::IpcError,
    server::{IpcServer, IpcServerConfig},
};

fn unique_name(prefix: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());

    format!("battat_ipc_{prefix}_{}_{nanos}", process::id())
}

async fn connect_raw(name: &str) -> Stream {
    timeout(Duration::from_secs(2), async {
        loop {
            match Stream::connect(
                name.to_ns_name::<GenericNamespaced>()
                    .expect("test IPC name should be valid"),
            )
            .await
            {
                Ok(connection) => break connection,
                Err(_) => sleep(Duration::from_millis(10)).await,
            }
        }
    })
    .await
    .expect("server should accept connections")
}

async fn wait_for_ping(client: &IpcClient) -> IpcResponse {
    timeout(Duration::from_secs(2), async {
        loop {
            if let Ok(response) = client.send(IpcCommand::Ping).await {
                break response;
            }
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("server should become reachable")
}

fn test_config() -> IpcServerConfig {
    IpcServerConfig {
        request_timeout: Duration::from_secs(1),
        write_timeout: Duration::from_secs(1),
        command_timeout: Duration::from_secs(1),
        max_connections: 4,
        shutdown_grace: Duration::from_millis(200),
    }
}

fn assert_connection_closed(result: io::Result<usize>) {
    match result {
        Ok(0) => {}
        Err(err)
            if matches!(
                err.kind(),
                io::ErrorKind::ConnectionReset
                    | io::ErrorKind::BrokenPipe
                    | io::ErrorKind::UnexpectedEof
            ) => {}
        Ok(count) => panic!("expected closed connection, read {count} bytes"),
        Err(err) => panic!("expected closed connection, got {err}"),
    }
}

#[tokio::test]
async fn roundtrip() {
    let state = Arc::new(IpcResponse::Running {
        started_at: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs(),
        pid: 1231,
        config_hash_b64: "{}".to_string(),
    });

    let expected_state = state.clone();
    let name = unique_name("roundtrip");

    let server = Arc::new(IpcServer::new(name.clone()).unwrap());

    let task = tokio::spawn(server.clone().run(
        move |cmd| {
            let state = state.clone();
            async move {
                match cmd {
                    IpcCommand::Ping => <IpcResponse as Clone>::clone(&*state),
                    _ => IpcResponse::Error("unknown error".to_string()),
                }
            }
        },
        |err| panic!("Error: {err}"),
    ));

    let client = IpcClient::new(name);
    let resp = wait_for_ping(&client).await;

    assert_eq!(resp, *expected_state);

    server.stop();
    task.await.unwrap().unwrap();
}

#[tokio::test]
async fn partial_request_times_out_and_server_stays_available() {
    let name = unique_name("partial_timeout");
    let mut config = test_config();
    config.request_timeout = Duration::from_millis(80);

    let server = Arc::new(IpcServer::with_config(name.clone(), config));
    let task = tokio::spawn(
        server
            .clone()
            .run(|_command| async { IpcResponse::Stopped }, |_error| {}),
    );

    let mut connection = connect_raw(&name).await;
    connection
        .write_all(&16_u32.to_le_bytes())
        .await
        .expect("write length");
    connection
        .write_all(&[1, 2, 3])
        .await
        .expect("write partial body");
    connection.flush().await.expect("flush partial request");

    let mut byte = [0_u8; 1];
    let read_result = timeout(Duration::from_secs(1), connection.read(&mut byte))
        .await
        .expect("server should close a timed-out connection");
    assert_connection_closed(read_result);

    let client = IpcClient::new(name.clone());
    let response = timeout(Duration::from_secs(2), client.send(IpcCommand::Ping))
        .await
        .expect("valid client should not hang")
        .expect("valid client should succeed after timeout");
    assert_eq!(response, IpcResponse::Stopped);

    server.stop();
    timeout(Duration::from_secs(1), task)
        .await
        .expect("server shutdown timed out")
        .expect("server task join")
        .expect("server should stop cleanly");
}

#[tokio::test]
async fn idle_client_times_out_and_server_stays_available() {
    let name = unique_name("idle_timeout");
    let mut config = test_config();
    config.request_timeout = Duration::from_millis(80);

    let server = Arc::new(IpcServer::with_config(name.clone(), config));
    let task = tokio::spawn(
        server
            .clone()
            .run(|_command| async { IpcResponse::Stopped }, |_error| {}),
    );

    let mut connection = connect_raw(&name).await;
    let mut byte = [0_u8; 1];
    let read_result = timeout(Duration::from_secs(1), connection.read(&mut byte))
        .await
        .expect("server should close an idle connection");
    assert_connection_closed(read_result);

    let client = IpcClient::new(name.clone());
    let response = timeout(Duration::from_secs(2), client.send(IpcCommand::Ping))
        .await
        .expect("valid client should not hang")
        .expect("valid client should succeed after idle timeout");
    assert_eq!(response, IpcResponse::Stopped);

    server.stop();
    timeout(Duration::from_secs(1), task)
        .await
        .expect("server shutdown timed out")
        .expect("server task join")
        .expect("server should stop cleanly");
}

#[tokio::test]
async fn incomplete_header_times_out_and_server_stays_available() {
    let name = unique_name("incomplete_header");
    let mut config = test_config();
    config.request_timeout = Duration::from_millis(80);

    let server = Arc::new(IpcServer::with_config(name.clone(), config));
    let task = tokio::spawn(
        server
            .clone()
            .run(|_command| async { IpcResponse::Stopped }, |_error| {}),
    );

    let mut connection = connect_raw(&name).await;
    connection
        .write_all(&[0x10, 0x00])
        .await
        .expect("write partial header");
    connection.flush().await.expect("flush partial header");

    let mut byte = [0_u8; 1];
    let read_result = timeout(Duration::from_secs(1), connection.read(&mut byte))
        .await
        .expect("server should close a connection with an incomplete header");
    assert_connection_closed(read_result);

    let client = IpcClient::new(name.clone());
    let response = timeout(Duration::from_secs(2), client.send(IpcCommand::Ping))
        .await
        .expect("valid client should not hang")
        .expect("valid client should succeed after header timeout");
    assert_eq!(response, IpcResponse::Stopped);

    server.stop();
    timeout(Duration::from_secs(1), task)
        .await
        .expect("server shutdown timed out")
        .expect("server task join")
        .expect("server should stop cleanly");
}

#[tokio::test]
async fn multiple_simultaneous_clients_are_served() {
    const CLIENTS: usize = 8;

    let name = unique_name("multi_client");
    let mut config = test_config();
    config.max_connections = CLIENTS + 1;
    config.request_timeout = Duration::from_secs(2);
    config.command_timeout = Duration::from_secs(2);

    let server = Arc::new(IpcServer::with_config(name.clone(), config));
    let task = tokio::spawn(
        server
            .clone()
            .run(|_command| async { IpcResponse::Stopped }, |_error| {}),
    );
    let probe = IpcClient::new(name.clone());
    assert_eq!(wait_for_ping(&probe).await, IpcResponse::Stopped);

    let mut clients = Vec::with_capacity(CLIENTS);
    for _ in 0..CLIENTS {
        let name = name.clone();
        clients.push(tokio::spawn(async move {
            let client = IpcClient::new(name);
            timeout(Duration::from_secs(2), client.send(IpcCommand::Ping))
                .await
                .expect("client should not hang")
                .expect("client should succeed")
        }));
    }

    for client in clients {
        let response = client.await.expect("client task join");
        assert_eq!(response, IpcResponse::Stopped);
    }

    server.stop();
    timeout(Duration::from_secs(1), task)
        .await
        .expect("server shutdown timed out")
        .expect("server task join")
        .expect("server should stop cleanly");
}

#[tokio::test]
async fn response_write_to_closed_peer_fails_without_stopping_server() {
    let name = unique_name("write_failure");
    let (error_tx, mut error_rx) = unbounded_channel();
    let server = Arc::new(IpcServer::with_config(name.clone(), test_config()));
    let task = tokio::spawn(server.clone().run(
        |_command| async { IpcResponse::Stopped },
        move |error| {
            let _ = error_tx.send(error.to_string());
        },
    ));

    let mut connection = connect_raw(&name).await;
    let request = rmp_serde::to_vec_named(&IpcCommand::Ping).expect("serialize request");
    connection
        .write_all(
            &u32::try_from(request.len())
                .expect("request length should fit u32")
                .to_le_bytes(),
        )
        .await
        .expect("write request length");
    connection.write_all(&request).await.expect("write request");
    connection.flush().await.expect("flush request");
    drop(connection);

    let _error = timeout(Duration::from_secs(2), error_rx.recv())
        .await
        .expect("server should report failed response write promptly");

    // The same server continues serving new connections after a failed write
    // to another client.
    let client = IpcClient::new(name);
    let response = timeout(Duration::from_secs(2), client.send(IpcCommand::Ping))
        .await
        .expect("client should not hang")
        .expect("client should succeed");
    assert_eq!(response, IpcResponse::Stopped);

    server.stop();
    timeout(Duration::from_secs(1), task)
        .await
        .expect("server shutdown timed out")
        .expect("server task join")
        .expect("server should stop cleanly");
}

#[tokio::test]
async fn shutdown_cancels_pending_command_within_bounded_time() {
    let name = unique_name("shutdown_command");
    let mut config = test_config();
    config.request_timeout = Duration::from_secs(30);
    config.command_timeout = Duration::from_secs(30);
    config.shutdown_grace = Duration::from_millis(200);

    let command_started = Arc::new(AtomicBool::new(false));
    let command_started_flag = command_started.clone();
    let server = Arc::new(IpcServer::with_config(name.clone(), config));
    let task = tokio::spawn(server.clone().run(
        move |_command| {
            let command_started = command_started_flag.clone();
            async move {
                command_started.store(true, Ordering::SeqCst);
                pending::<IpcResponse>().await
            }
        },
        |_error| {},
    ));

    let mut connection = connect_raw(&name).await;
    let request = rmp_serde::to_vec_named(&IpcCommand::Ping).expect("serialize ping");
    let request_len = u32::try_from(request.len()).expect("request length fits u32");
    connection
        .write_all(&request_len.to_le_bytes())
        .await
        .expect("write request length");
    connection.write_all(&request).await.expect("write request");
    connection.flush().await.expect("flush request");

    timeout(Duration::from_secs(1), async {
        while !command_started.load(Ordering::SeqCst) {
            sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("command should start");

    server.stop();
    timeout(Duration::from_secs(1), task)
        .await
        .expect("shutdown should cancel a pending command promptly")
        .expect("server task join")
        .expect("server should stop cleanly");
}

#[tokio::test]
async fn command_timeout_closes_connection() {
    let name = unique_name("command_timeout");
    let mut config = test_config();
    config.command_timeout = Duration::from_millis(80);

    let server = Arc::new(IpcServer::with_config(name.clone(), config));
    let task = tokio::spawn(server.clone().run(
        |_command| async {
            sleep(Duration::from_secs(5)).await;
            IpcResponse::Stopped
        },
        |_error| {},
    ));

    let client = IpcClient::new(name.clone());
    let result = timeout(Duration::from_secs(1), client.send(IpcCommand::Ping))
        .await
        .expect("server should close a timed-out command connection");
    match result {
        Err(_) => {}
        Ok(response) => panic!("timed-out command unexpectedly returned: {response:?}"),
    }

    server.stop();
    timeout(Duration::from_secs(1), task)
        .await
        .expect("server shutdown timed out")
        .expect("server task join")
        .expect("server should stop cleanly");
}

#[tokio::test]
async fn response_write_timeout_is_bounded_and_shutdown_is_cancellable() {
    let (mut writer, _reader) = duplex(1);
    let shutdown = CancellationToken::new();

    let result = timeout(
        Duration::from_secs(1),
        IpcServer::write_response(
            &mut writer,
            b"response that cannot fit in the stalled peer buffer",
            &shutdown,
            Duration::from_millis(80),
        ),
    )
    .await
    .expect("response write timeout should be enforced promptly");
    match result {
        Err(err) => {
            assert_eq!(err.kind(), io::ErrorKind::TimedOut);
            assert!(err.to_string().contains("response write timed out"));
        }
        Ok(_) => panic!("stalled response write should time out"),
    }

    shutdown.cancel();
    let cancelled = IpcServer::write_response(
        &mut writer,
        b"response after shutdown",
        &shutdown,
        Duration::from_secs(1),
    )
    .await
    .expect("cancelled write should not fail with an I/O error");
    assert!(!cancelled);
}

#[tokio::test]
async fn shutdown_cancels_stalled_partial_requests() {
    let name = unique_name("shutdown_partial");
    let mut config = test_config();
    config.request_timeout = Duration::from_secs(30);
    config.shutdown_grace = Duration::from_millis(200);

    let server = Arc::new(IpcServer::with_config(name.clone(), config));
    let task = tokio::spawn(
        server
            .clone()
            .run(|_command| async { IpcResponse::Stopped }, |_error| {}),
    );

    let _header_stalled = connect_raw(&name).await;
    let mut body_stalled = connect_raw(&name).await;
    body_stalled
        .write_all(&32_u32.to_le_bytes())
        .await
        .expect("write length");
    body_stalled
        .write_all(&[7, 8])
        .await
        .expect("write partial body");
    body_stalled.flush().await.expect("flush partial body");

    sleep(Duration::from_millis(50)).await;

    server.stop();
    timeout(Duration::from_secs(1), task)
        .await
        .expect("server shutdown should not wait for stalled clients")
        .expect("server task join")
        .expect("server should stop cleanly");
}

#[tokio::test]
async fn invalid_frames_are_rejected_and_server_stays_available() {
    let name = unique_name("invalid_frames");
    let server = Arc::new(IpcServer::with_config(name.clone(), test_config()));
    let task = tokio::spawn(server.clone().run(
        |command| async move {
            match command {
                IpcCommand::Ping => IpcResponse::Stopped,
                _ => IpcResponse::Error("unexpected".to_string()),
            }
        },
        |_error| {},
    ));

    let mut corrupted_frame = 4_u32.to_le_bytes().to_vec();
    corrupted_frame.extend_from_slice(&[0xFF, 0xFF, 0xFF, 0xFF]);
    let oversized =
        u32::try_from(MAX_IPC_FRAME_SIZE + 1).expect("oversized frame length should fit u32");

    let frames = [
        0_u32.to_le_bytes().to_vec(),
        oversized.to_le_bytes().to_vec(),
        corrupted_frame,
    ];

    for frame in frames {
        let mut connection = connect_raw(&name).await;
        let _ = connection.write_all(&frame).await;
        let _ = connection.flush().await;

        let mut byte = [0_u8; 1];
        let read_result = timeout(Duration::from_secs(1), connection.read(&mut byte))
            .await
            .expect("server should close connection for invalid frame");
        assert_connection_closed(read_result);
    }

    let client = IpcClient::new(name.clone());
    let response = timeout(Duration::from_secs(2), client.send(IpcCommand::Ping))
        .await
        .expect("client should not hang")
        .expect("server should remain available");
    assert_eq!(response, IpcResponse::Stopped);

    server.stop();
    timeout(Duration::from_secs(1), task)
        .await
        .expect("server shutdown timed out")
        .expect("server task join")
        .expect("server should stop cleanly");
}

#[tokio::test]
async fn concurrent_connection_limit_rejects_excess_clients() {
    let name = unique_name("connection_limit");
    let mut config = test_config();
    config.request_timeout = Duration::from_secs(5);
    config.max_connections = 1;

    let server = Arc::new(IpcServer::with_config(name.clone(), config));
    let task = tokio::spawn(
        server
            .clone()
            .run(|_command| async { IpcResponse::Stopped }, |_error| {}),
    );

    let stalled = connect_raw(&name).await;
    sleep(Duration::from_millis(50)).await;

    let client = IpcClient::new(name.clone());
    let excess = timeout(Duration::from_secs(1), client.send(IpcCommand::Ping))
        .await
        .expect("excess client should be rejected promptly");
    match excess {
        Err(_) => {}
        Ok(response) => panic!("excess client unexpectedly succeeded: {response:?}"),
    }

    drop(stalled);
    let response = wait_for_ping(&client).await;
    assert_eq!(response, IpcResponse::Stopped);

    server.stop();
    timeout(Duration::from_secs(1), task)
        .await
        .expect("server shutdown timed out")
        .expect("server task join")
        .expect("server should stop cleanly");
}

#[tokio::test]
async fn live_listener_cannot_be_displaced_and_stale_name_is_reclaimed_after_exit() {
    let name = unique_name("exclusive");
    let first = Arc::new(IpcServer::new(name.clone()).unwrap());
    let first_task = tokio::spawn(
        first
            .clone()
            .run(|_command| async { IpcResponse::Stopped }, |_error| {}),
    );

    let client = IpcClient::new(name.clone());
    assert_eq!(wait_for_ping(&client).await, IpcResponse::Stopped);

    let second = Arc::new(IpcServer::new(name.clone()).unwrap());
    let second_task = tokio::spawn(
        second
            .clone()
            .run(|_command| async { IpcResponse::Stopped }, |_error| {}),
    );

    let second_result = timeout(Duration::from_secs(2), second_task)
        .await
        .expect("second listener should fail promptly")
        .expect("second listener task join");
    match second_result {
        Err(IpcError::IoError(err)) => assert_eq!(err.kind(), io::ErrorKind::AddrInUse),
        Ok(()) => panic!("second listener should not displace a live endpoint"),
    }

    assert_eq!(
        client
            .send(IpcCommand::Ping)
            .await
            .expect("first listener should remain reachable"),
        IpcResponse::Stopped
    );

    first.stop();
    timeout(Duration::from_secs(1), first_task)
        .await
        .expect("first server shutdown timed out")
        .expect("first server task join")
        .expect("first server should stop cleanly");

    let third = Arc::new(IpcServer::new(name.clone()).unwrap());
    let third_task = tokio::spawn(
        third
            .clone()
            .run(|_command| async { IpcResponse::Stopped }, |_error| {}),
    );
    let reachable = timeout(Duration::from_secs(2), async {
        loop {
            if third_task.is_finished() {
                break false;
            }
            if let Ok(response) = client.send(IpcCommand::Ping).await {
                assert_eq!(response, IpcResponse::Stopped);
                break true;
            }
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    if !matches!(reachable, Ok(true)) {
        if third_task.is_finished() {
            let result = third_task.await.expect("third server task join");
            panic!("third server exited before becoming reachable: {result:?}");
        }
        panic!("third server did not become reachable");
    }

    third.stop();
    timeout(Duration::from_secs(1), third_task)
        .await
        .expect("third server shutdown timed out")
        .expect("third server task join")
        .expect("third server should stop cleanly");
}

#[tokio::test]
async fn concurrent_endpoint_recovery_never_displaces_winners_listener() {
    const SERVERS: usize = 8;

    let name = unique_name("concurrent_recovery");
    let ns_name = name
        .as_str()
        .to_ns_name::<GenericNamespaced>()
        .expect("test IPC name should be valid");
    let mut abandoned = ListenerOptions::new()
        .name(ns_name)
        .reclaim_name(true)
        .try_overwrite(false)
        .create_tokio()
        .expect("create listener to abandon");
    abandoned.do_not_reclaim_name_on_drop();
    drop(abandoned);

    let barrier = Arc::new(Barrier::new(SERVERS));
    let mut servers = Vec::with_capacity(SERVERS);
    let mut tasks = Vec::with_capacity(SERVERS);
    for _ in 0..SERVERS {
        let server = Arc::new(IpcServer::with_config(name.clone(), test_config()));
        let task_server = Arc::clone(&server);
        let barrier = Arc::clone(&barrier);
        servers.push(server);
        tasks.push(tokio::spawn(async move {
            barrier.wait().await;
            task_server
                .run(|_command| async { IpcResponse::Stopped }, |_error| {})
                .await
        }));
    }

    let client = IpcClient::new(name.clone());
    assert_eq!(wait_for_ping(&client).await, IpcResponse::Stopped);
    timeout(Duration::from_secs(5), async {
        while tasks.iter().filter(|task| task.is_finished()).count() < SERVERS - 1 {
            sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("losing listeners should fail promptly");

    let mut winner = None;
    for task in tasks {
        if task.is_finished() {
            match task.await.expect("listener task join") {
                Err(IpcError::IoError(err)) => {
                    assert_eq!(err.kind(), io::ErrorKind::AddrInUse);
                }
                Ok(()) => panic!("non-winning server should not exit cleanly"),
            }
        } else {
            assert!(
                winner.is_none(),
                "only one daemon may own the endpoint after concurrent stale recovery"
            );
            winner = Some(task);
        }
    }
    assert!(winner.is_some(), "one daemon should own the endpoint");

    assert_eq!(
        client
            .send(IpcCommand::Ping)
            .await
            .expect("winner listener should remain reachable"),
        IpcResponse::Stopped
    );

    for server in &servers {
        server.stop();
    }
    timeout(Duration::from_secs(1), winner.expect("winner task"))
        .await
        .expect("winner shutdown timed out")
        .expect("winner task join")
        .expect("winner should stop cleanly");
}
