//! Contract tests: every protocol message both ways, authentication, version,
//! large payloads, disconnect/reconnect and malformed input.

mod support;

use std::time::Duration;

use core_host::{
    ApplyReport, AudioMap, BackupInfo, BridgeServer, Envelope, ErrorPayload, ScopeMode,
    ScopeSelection, SequenceInfo, AUDIO_MAP, BACKUP_CREATE, CAPTIONS_APPLY, CUT_APPLY, ERROR,
    HELLO, PROGRESS, RESTORE, SCOPE_GET, SEQUENCE_GET,
};
use serde_json::{json, Value};
use support::{audio_map, backup, caption_plan, decode, report, scope, sequence, MockHost};

async fn start() -> (tempfile::TempDir, BridgeServer) {
    let dir = tempfile::tempdir().expect("temp dir");
    let server = BridgeServer::start(dir.path().join("bridge.json"))
        .await
        .expect("start server");
    (dir, server)
}

async fn wait_connected(server: &BridgeServer) {
    for _ in 0..100 {
        if server.is_connected().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("host did not connect");
}

async fn wait_disconnected(server: &BridgeServer) {
    for _ in 0..200 {
        if !server.is_connected().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("host did not disconnect");
}

async fn exchange(
    server: &BridgeServer,
    host: &mut MockHost,
    message_type: &str,
    payload: Value,
    response_payload: Value,
) -> (Envelope, Envelope) {
    let request_future = server.request(message_type, payload);
    let host_future = async {
        let request = host.recv().await;
        assert_eq!(request.message_type, message_type);
        assert!(request.id.is_some());
        let id = request.id.clone().expect("request id");
        host.send(&Envelope::response(id, message_type, response_payload))
            .await;
        request
    };
    let (response, request) = tokio::join!(request_future, host_future);
    (request, response.expect("response"))
}

async fn expect_error(host: &mut MockHost) -> ErrorPayload {
    let envelope = host.recv().await;
    assert_eq!(envelope.message_type, ERROR);
    decode(&envelope)
}

#[tokio::test(flavor = "multi_thread")]
async fn every_message_round_trips_both_ways() {
    let (_dir, server) = start().await;
    let mut host = MockHost::connect(server.local_addr().port()).await;
    host.handshake(server.local_addr().port(), server.token())
        .await;
    wait_connected(&server).await;
    assert_eq!(
        server.connected_host().await.expect("hello").host,
        "Mock Premiere"
    );

    let (request, response) = exchange(
        &server,
        &mut host,
        SEQUENCE_GET,
        json!({}),
        json!(sequence()),
    )
    .await;
    assert_eq!(request.payload, json!({}));
    let info: SequenceInfo = decode(&response);
    assert_eq!(info.name, "Podcast episode 12");
    assert_eq!(info.tracks.len(), 2);

    let (request, response) = exchange(
        &server,
        &mut host,
        SCOPE_GET,
        json!({ "mode": "inout" }),
        json!(scope(ScopeMode::InOut)),
    )
    .await;
    assert_eq!(request.payload["mode"], "inout");
    let selection: ScopeSelection = decode(&response);
    assert_eq!(selection.mode, ScopeMode::InOut);
    assert_eq!(selection.ranges.len(), 1);

    let (_request, response) = exchange(
        &server,
        &mut host,
        AUDIO_MAP,
        json!({ "trackIds": ["A1"] }),
        json!(audio_map()),
    )
    .await;
    let map: AudioMap = decode(&response);
    assert_eq!(map.clips.len(), 1);
    assert_eq!(map.clips[0].timeline_start_ms, 1_000);

    let (_request, response) = exchange(
        &server,
        &mut host,
        BACKUP_CREATE,
        json!({}),
        json!(backup()),
    )
    .await;
    let info: BackupInfo = decode(&response);
    assert_eq!(info.backup_id, "backup-7");

    let (_request, response) = exchange(
        &server,
        &mut host,
        RESTORE,
        json!({ "backupId": "backup-7" }),
        json!({}),
    )
    .await;
    assert!(response.payload.is_object());

    let plan = caption_plan(3);
    let (_request, response) = exchange(
        &server,
        &mut host,
        CAPTIONS_APPLY,
        json!({ "plan": plan }),
        json!(report(3)),
    )
    .await;
    let applied: ApplyReport = decode(&response);
    assert_eq!(applied.applied, 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn large_cut_and_caption_payloads_round_trip() {
    let (_dir, server) = start().await;
    let mut host = MockHost::connect(server.local_addr().port()).await;
    host.handshake(server.local_addr().port(), server.token())
        .await;
    wait_connected(&server).await;

    let ranges: Vec<Value> = (0..3_000)
        .map(|index| json!({ "startMs": index * 100, "endMs": index * 100 + 50 }))
        .collect();
    let (_request, response) = exchange(
        &server,
        &mut host,
        CUT_APPLY,
        json!({ "backupId": "backup-7", "ranges": ranges }),
        json!(report(3_000)),
    )
    .await;
    let applied: ApplyReport = decode(&response);
    assert_eq!(applied.applied, 3_000);

    let plan = caption_plan(1_500);
    let (_request, response) = exchange(
        &server,
        &mut host,
        CAPTIONS_APPLY,
        json!({ "plan": plan }),
        json!(report(1_500)),
    )
    .await;
    let applied: ApplyReport = decode(&response);
    assert_eq!(applied.applied, 1_500);
}

#[tokio::test(flavor = "multi_thread")]
async fn progress_and_error_events_reach_the_app() {
    let (_dir, server) = start().await;
    let mut host = MockHost::connect(server.local_addr().port()).await;
    host.handshake(server.local_addr().port(), server.token())
        .await;
    wait_connected(&server).await;
    let mut events = server.events();

    host.send(&Envelope::event(
        PROGRESS,
        json!({ "stage": "cutting", "percent": 42, "message": "Batch 2 of 5" }),
    ))
    .await;
    let event = tokio::time::timeout(Duration::from_secs(2), events.recv())
        .await
        .expect("event timeout")
        .expect("event");
    assert_eq!(event.message_type, PROGRESS);
    assert_eq!(event.payload["percent"], 42);

    host.send(&Envelope::event(
        ERROR,
        json!({ "code": "host_locked", "message": "The track is locked" }),
    ))
    .await;
    let event = tokio::time::timeout(Duration::from_secs(2), events.recv())
        .await
        .expect("event timeout")
        .expect("event");
    let error: ErrorPayload = decode(&event);
    assert_eq!(error.code, "host_locked");
}

#[tokio::test(flavor = "multi_thread")]
async fn unknown_major_version_is_refused() {
    let (_dir, server) = start().await;
    let mut host = MockHost::connect(server.local_addr().port()).await;
    let mut envelope = Envelope::request(
        "one",
        HELLO,
        serde_json::to_value(support::hello(server.token())).expect("hello"),
    );
    envelope.protocol_version = "2.0".to_string();
    host.send(&envelope).await;
    let error = expect_error(&mut host).await;
    assert_eq!(error.code, "unsupported_protocol_version");
}

#[tokio::test(flavor = "multi_thread")]
async fn wrong_and_missing_tokens_are_refused() {
    let (_dir, server) = start().await;

    let mut host = MockHost::connect(server.local_addr().port()).await;
    host.send(&Envelope::request(
        "one",
        HELLO,
        json!({
            "token": "wrong",
            "host": "Mock Premiere",
            "hostVersion": "26.5.2",
            "bridgeVersion": "0.1.0"
        }),
    ))
    .await;
    assert_eq!(expect_error(&mut host).await.code, "unauthorized");

    let mut host = MockHost::connect(server.local_addr().port()).await;
    host.send(&Envelope::request(
        "two",
        HELLO,
        json!({ "host": "Mock", "hostVersion": "1", "bridgeVersion": "1", "component": "cep" }),
    ))
    .await;
    assert_eq!(expect_error(&mut host).await.code, "unauthorized");
}

#[tokio::test(flavor = "multi_thread")]
async fn malformed_first_message_is_refused() {
    let (_dir, server) = start().await;
    let mut host = MockHost::connect(server.local_addr().port()).await;
    host.send_raw("this is not JSON").await;
    assert_eq!(expect_error(&mut host).await.code, "malformed_json");
}

#[tokio::test(flavor = "multi_thread")]
async fn second_client_receives_busy() {
    let (_dir, server) = start().await;
    let mut first = MockHost::connect(server.local_addr().port()).await;
    first
        .handshake(server.local_addr().port(), server.token())
        .await;
    wait_connected(&server).await;

    let mut second = MockHost::connect(server.local_addr().port()).await;
    second
        .handshake(server.local_addr().port(), server.token())
        .await;
    assert_eq!(expect_error(&mut second).await.code, "busy");
}

#[tokio::test(flavor = "multi_thread")]
async fn disconnect_then_reconnect_works() {
    let (_dir, server) = start().await;
    let mut host = MockHost::connect(server.local_addr().port()).await;
    host.handshake(server.local_addr().port(), server.token())
        .await;
    wait_connected(&server).await;
    drop(host);
    wait_disconnected(&server).await;

    let mut host = MockHost::connect(server.local_addr().port()).await;
    host.handshake(server.local_addr().port(), server.token())
        .await;
    wait_connected(&server).await;
    let (_request, response) = exchange(
        &server,
        &mut host,
        SEQUENCE_GET,
        json!({}),
        json!(sequence()),
    )
    .await;
    let info: SequenceInfo = decode(&response);
    assert_eq!(info.id, "seq-1");
}

#[tokio::test(flavor = "multi_thread")]
async fn unauthenticated_request_is_rejected() {
    let (_dir, server) = start().await;
    let error = server.request(SEQUENCE_GET, json!({})).await.unwrap_err();
    assert!(error.to_string().contains("no bridge client"));
}

#[tokio::test(flavor = "multi_thread")]
async fn duplicate_hello_after_handshake_is_refused_as_request() {
    let (_dir, server) = start().await;
    let mut host = MockHost::connect(server.local_addr().port()).await;
    host.handshake(server.local_addr().port(), server.token())
        .await;
    wait_connected(&server).await;

    host.send(&Envelope::request(
        "late-hello",
        SEQUENCE_GET,
        json!({ "askedBy": "host" }),
    ))
    .await;
    let event = host.recv().await;
    assert_eq!(event.message_type, ERROR);
    let error: ErrorPayload = decode(&event);
    assert_eq!(error.code, "unsupported_request");
}

#[tokio::test(flavor = "multi_thread")]
async fn bridge_file_has_port_token_and_restrictive_permissions() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("bridge.json");
    let server = BridgeServer::start(&path).await.expect("start");
    let text = std::fs::read_to_string(&path).expect("bridge file");
    let document: Value = serde_json::from_str(&text).expect("json");
    assert_eq!(
        document["port"].as_u64(),
        Some(u64::from(server.local_addr().port()))
    );
    assert_eq!(document["token"].as_str(), Some(server.token()));
    assert_eq!(server.token().len(), 64);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path)
            .expect("metadata")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    drop(server);
    assert!(!path.exists(), "bridge file is removed on shutdown");
}

#[tokio::test(flavor = "multi_thread")]
async fn bridge_file_rewrites_stale_content_at_a_unicode_space_path() {
    let dir = tempfile::tempdir().expect("temp dir");
    let folder = dir.path().join("देवनागरी फ़ोल्डर");
    let path = folder.join("bridge file.json");
    std::fs::create_dir_all(&folder).expect("folder");
    std::fs::write(&path, "{\"port\":1,\"token\":\"stale\"}").expect("stale file");
    let server = BridgeServer::start(&path).await.expect("start");
    assert!(server.local_addr().ip().is_loopback());
    let text = std::fs::read_to_string(&path).expect("bridge file");
    let document: Value = serde_json::from_str(&text).expect("json");
    assert_eq!(
        document["port"].as_u64(),
        Some(u64::from(server.local_addr().port()))
    );
    assert_eq!(document["token"].as_str(), Some(server.token()));
    assert_ne!(document["token"].as_str(), Some("stale"));
    drop(server);
    assert!(!path.exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn protocol_metadata_is_v1() {
    assert_eq!(core_host::protocol_version(), "1.1");
    assert_eq!(core_host::protocol_major(), 1);
    assert!(core_host::MESSAGE_TYPES.contains(&SEQUENCE_GET));
    assert_eq!(core_host::version_major("26.5.2"), Some(26));
    assert_eq!(core_host::version_major("not-a-version"), None);
}
