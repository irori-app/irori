//! Integration test verifying `irori --galaxy-service` real binary worker
//! startup, `Ready` handshake on an ephemeral port (`port: Some(0)`),
//! `AllowClient`, and clean `Stop` exit `0`.

#![cfg(feature = "store-gog")]

use std::process::Stdio;
use std::time::Duration;

use irori_gog_galaxy::{HELPER_FLAG, HostCommand, HostEvent, MAX_LINE_BYTES};
use irori_helper_ipc::ndjson::{read_ndjson, write_ndjson};
use tokio::io::BufReader;
use tokio::process::Command;

#[tokio::test]
async fn galaxy_service_binary_starts_and_stops_cleanly() {
    let exe = env!("CARGO_BIN_EXE_irori");
    let mut child = Command::new(exe)
        .arg(HELPER_FLAG)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .expect("spawn irori --galaxy-service");

    let mut stdin = child.stdin.take().expect("piped stdin");
    let stdout = child.stdout.take().expect("piped stdout");
    let mut reader = BufReader::new(stdout);

    write_ndjson(
        &mut stdin,
        &HostCommand::Start {
            access_token: "test-access".into(),
            refresh_token: "test-refresh".into(),
            user_id: "12345".into(),
            username: "irori-test".into(),
            port: Some(0),
        },
    )
    .await
    .expect("send Start");

    let ready: HostEvent = tokio::time::timeout(
        Duration::from_secs(10),
        read_ndjson(&mut reader, MAX_LINE_BYTES),
    )
    .await
    .expect("Ready timeout")
    .expect("read Ready")
    .expect("non-EOF Ready");

    match ready {
        HostEvent::Ready { port } => assert!(port > 0, "ephemeral port must be non-zero"),
        other => panic!("expected Ready event, got {other:?}"),
    }

    write_ndjson(
        &mut stdin,
        &HostCommand::AllowClient {
            client_id: "53652320436400298".into(),
        },
    )
    .await
    .expect("send AllowClient");

    write_ndjson(&mut stdin, &HostCommand::Stop)
        .await
        .expect("send Stop");

    let stopped: HostEvent = tokio::time::timeout(
        Duration::from_secs(5),
        read_ndjson(&mut reader, MAX_LINE_BYTES),
    )
    .await
    .expect("Stopped timeout")
    .expect("read Stopped")
    .expect("non-EOF Stopped");
    assert_eq!(stopped, HostEvent::Stopped);

    drop(stdin);
    let status = tokio::time::timeout(Duration::from_secs(5), child.wait())
        .await
        .expect("wait timeout")
        .expect("wait child");
    assert!(status.success(), "expected exit 0, got {status:?}");
}
