use std::{
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use tokio::task::yield_now;

use crate::{
    client::IpcClient,
    core::{IpcCommand, IpcResponse},
    server::IpcServer,
};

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
    let name = "battat_ipc_test".to_string();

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

    yield_now().await;

    let client = IpcClient::new(name);
    let resp = client.send(IpcCommand::Ping).await.unwrap();

    assert_eq!(resp, *expected_state);

    server.stop();
    task.await.unwrap().unwrap();
}
