//! Protocol v1.1 contract tests: component roles, routing, refusal codes,
//! v1.0 compatibility, timeouts and tick-string batch payloads.

mod support;

use std::time::{Duration, Instant};

use core_host::{
    AudioRenderRequest, BatchCounts, BatchReport, BridgeComponent, BridgeServer, ClipsReadRequest,
    ClipsReadResponse, CutBatchRequest, CutOperation, Envelope, ErrorPayload, HostCapabilities,
    MarkersApplyRequest, RestoreBatchRequest, RestorePrepareRequest, RestorePrepareResponse,
    SequenceUsageRequest, SequenceUsageResponse, Tick, TickRange, TrackConfig, TrackExpectation,
    TrackKind, TrackMode, TrackRef, TransitionInfo, TransitionReAdd, TransitionsApplyRequest,
    TransitionsReadRequest, TransitionsReadResponse, UxpCloneItem, UxpCutBatchRequest,
    UxpCutTransaction, UxpMoveItem, UxpRemoveItem, UxpSetEndItem, UxpSetInItem, UxpSetOutItem,
    AUDIO_RENDER, CLIPS_READ, CUT_BATCH, ERROR, HELLO, MARKERS_APPLY, RESTORE_BATCH,
    RESTORE_PREPARE, SCOPE_GET, SEQUENCE_GET, SEQUENCE_USAGE, TRANSITIONS_APPLY, TRANSITIONS_READ,
    UXP_CUT_BATCH,
};
use serde_json::{json, Value};
use support::{decode, sequence, MockHost};

async fn start() -> (tempfile::TempDir, BridgeServer) {
    let dir = tempfile::tempdir().expect("temp dir");
    let server = BridgeServer::start(dir.path().join("bridge.json"))
        .await
        .expect("start server");
    (dir, server)
}

async fn wait_components(server: &BridgeServer, expected: &[BridgeComponent]) {
    for _ in 0..200 {
        if server.connected_components().await == expected {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!(
        "components did not connect: {:?}",
        server.connected_components().await
    );
}

async fn wait_connected(server: &BridgeServer) {
    for _ in 0..200 {
        if server.is_connected().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("host did not connect");
}

async fn expect_error(host: &mut MockHost) -> ErrorPayload {
    let envelope = host.recv().await;
    assert_eq!(envelope.message_type, ERROR);
    decode(&envelope)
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
        let id = request.id.clone().expect("request id");
        host.send(&Envelope::response(id, message_type, response_payload))
            .await;
        request
    };
    let (response, request) = tokio::join!(request_future, host_future);
    (request, response.expect("response"))
}

#[tokio::test(flavor = "multi_thread")]
async fn cep_and_uxp_roles_route_requests_and_duplicates_are_refused() {
    let (_dir, server) = start().await;
    let mut cep = MockHost::connect(server.local_addr().port()).await;
    cep.handshake_as(server.local_addr().port(), server.token(), "cep")
        .await;
    wait_components(&server, &[BridgeComponent::Cep]).await;

    let mut uxp = MockHost::connect(server.local_addr().port()).await;
    uxp.handshake_as(server.local_addr().port(), server.token(), "uxp")
        .await;
    wait_components(&server, &[BridgeComponent::Cep, BridgeComponent::Uxp]).await;
    assert!(server.is_connected().await);
    assert!(server.connected_host().await.is_some());

    // CEP request goes only to the CEP client.
    let (_req, response) = exchange(
        &server,
        &mut cep,
        SEQUENCE_GET,
        json!({}),
        json!(sequence()),
    )
    .await;
    let info: core_host::SequenceInfo = decode(&response);
    assert_eq!(info.name, "Podcast episode 12");
    assert!(
        uxp.recv_timeout().await.is_none(),
        "UXP must not see CEP requests"
    );

    // UXP request goes only to the UXP client.
    let clips_response = ClipsReadResponse {
        request_id: "r1".to_string(),
        batch_index: 0,
        clips: Vec::new(),
        markers: Vec::new(),
        transitions: Vec::new(),
        applied: 0,
        counts: BatchCounts::default(),
        elapsed_ms: 3,
    };
    let request_future = server.call_to::<ClipsReadResponse>(
        BridgeComponent::Uxp,
        CLIPS_READ,
        json!({
            "requestId": "r1",
            "batchIndex": 0,
            "sequenceId": "seq-1",
            "sequenceName": "Podcast episode 12",
            "tracks": []
        }),
    );
    let host_future = async {
        let request = uxp.recv().await;
        assert_eq!(request.message_type, CLIPS_READ);
        let id = request.id.clone().expect("id");
        uxp.send(&Envelope::response(id, CLIPS_READ, json!(clips_response)))
            .await;
    };
    let (parsed, ()) = tokio::join!(request_future, host_future);
    assert_eq!(parsed.expect("clips read").applied, 0);
    assert!(
        cep.recv_timeout().await.is_none(),
        "CEP must not see UXP requests"
    );

    // Second CEP client is refused.
    let mut second_cep = MockHost::connect(server.local_addr().port()).await;
    second_cep
        .handshake_as(server.local_addr().port(), server.token(), "cep")
        .await;
    assert_eq!(expect_error(&mut second_cep).await.code, "busy");
    // Second UXP client is refused.
    let mut second_uxp = MockHost::connect(server.local_addr().port()).await;
    second_uxp
        .handshake_as(server.local_addr().port(), server.token(), "uxp")
        .await;
    assert_eq!(expect_error(&mut second_uxp).await.code, "busy");
    wait_components(&server, &[BridgeComponent::Cep, BridgeComponent::Uxp]).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn invalid_or_missing_component_and_wrong_tokens_are_refused() {
    let (_dir, server) = start().await;
    let port = server.local_addr().port();
    let token = server.token().to_string();

    // Valid v1.1 token but missing component.
    let mut missing = MockHost::connect(port).await;
    missing
        .send(&Envelope::request(
            "h1",
            HELLO,
            json!({
                "token": token,
                "host": "Mock Premiere",
                "hostVersion": "26.5.2",
                "bridgeVersion": "0.1.0"
            }),
        ))
        .await;
    assert_eq!(expect_error(&mut missing).await.code, "invalid_component");

    // Unknown component.
    let mut unknown = MockHost::connect(port).await;
    unknown
        .send(&Envelope::request(
            "h2",
            HELLO,
            json!({
                "token": token,
                "host": "Mock Premiere",
                "hostVersion": "26.5.2",
                "bridgeVersion": "0.1.0",
                "component": "panel"
            }),
        ))
        .await;
    assert_eq!(expect_error(&mut unknown).await.code, "invalid_component");

    // Wrong token on each component.
    for component in ["cep", "uxp"] {
        let mut wrong = MockHost::connect(port).await;
        wrong
            .send(&Envelope::request(
                "h3",
                HELLO,
                json!({
                    "token": "wrong",
                    "host": "Mock Premiere",
                    "hostVersion": "26.5.2",
                    "bridgeVersion": "0.1.0",
                    "component": component
                }),
            ))
            .await;
        assert_eq!(expect_error(&mut wrong).await.code, "unauthorized");
    }
    let state = server.connected_components().await;
    assert_ne!(server.rejected_unauthorized(), 0);
    assert!(server.rejected_unauthorized_for(BridgeComponent::Cep) >= 1);
    assert!(server.rejected_unauthorized_for(BridgeComponent::Uxp) >= 1);
    assert!(state.is_empty());
    assert!(!server.is_connected().await);
}

#[tokio::test(flavor = "multi_thread")]
async fn v10_hello_without_component_is_still_answered() {
    let (_dir, server) = start().await;
    let mut host = MockHost::connect(server.local_addr().port()).await;
    let mut hello = Envelope::request(
        "legacy-hello",
        HELLO,
        json!({
            "token": server.token(),
            "host": "Legacy Premiere",
            "hostVersion": "26.5.2",
            "bridgeVersion": "1.0.0"
        }),
    );
    hello.protocol_version = "1.0".to_string();
    host.send(&hello).await;
    wait_connected(&server).await;
    assert_eq!(
        server.connected_components().await,
        vec![BridgeComponent::Cep]
    );
    let (request, response) = exchange(
        &server,
        &mut host,
        SEQUENCE_GET,
        json!({}),
        json!(sequence()),
    )
    .await;
    assert_eq!(request.protocol_version, "1.1");
    let info: core_host::SequenceInfo = decode(&response);
    assert_eq!(info.id, "seq-1");

    // A v1.0 hello still needs a token.
    let mut bad = MockHost::connect(server.local_addr().port()).await;
    bad.send(&Envelope::request(
        "bad",
        HELLO,
        json!({ "token": "nope", "host": "Old", "hostVersion": "1", "bridgeVersion": "1" }),
    ))
    .await;
    assert_eq!(expect_error(&mut bad).await.code, "unauthorized");
}

#[tokio::test(flavor = "multi_thread")]
async fn request_timeout_stops_waiting_and_late_response_is_ignored() {
    let (_dir, server) = start().await;
    server.set_request_timeout(Duration::from_millis(80));
    let mut host = MockHost::connect(server.local_addr().port()).await;
    host.handshake(server.local_addr().port(), server.token())
        .await;
    wait_connected(&server).await;

    let started = Instant::now();
    let future = server.request(SEQUENCE_GET, json!({}));
    let host_future = async {
        let request = host.recv().await;
        // Hold the response past the timeout.
        tokio::time::sleep(Duration::from_millis(140)).await;
        let id = request.id.clone().expect("id");
        host.send(&Envelope::response(id, SEQUENCE_GET, json!(sequence())))
            .await;
        // The late response is refused as an unsolicited request.
        let late_reply = host.recv().await;
        assert_eq!(late_reply.message_type, ERROR);
        let error: ErrorPayload = decode(&late_reply);
        assert_eq!(error.code, "unsupported_request");
    };
    let (result, ()) = tokio::join!(future, host_future);
    assert!(matches!(result, Err(core_host::Error::Timeout)));
    assert!(started.elapsed() >= Duration::from_millis(75));
    assert!(started.elapsed() < Duration::from_secs(2));

    // The connection still answers a follow-up request.
    let (_request, response) = exchange(
        &server,
        &mut host,
        SEQUENCE_GET,
        json!({}),
        json!(sequence()),
    )
    .await;
    assert_eq!(decode::<core_host::SequenceInfo>(&response).id, "seq-1");
}

#[tokio::test(flavor = "multi_thread")]
async fn call_with_timeout_overrides_one_call_and_keeps_server_timeout() {
    let (_dir, server) = start().await;
    server.set_request_timeout(Duration::from_secs(2));
    let mut host = MockHost::connect(server.local_addr().port()).await;
    host.handshake(server.local_addr().port(), server.token())
        .await;
    wait_connected(&server).await;

    let started = Instant::now();
    let future = server.call_with_timeout::<core_host::SequenceInfo>(
        SEQUENCE_GET,
        json!({}),
        Duration::from_millis(80),
    );
    let host_future = async {
        let request = host.recv().await;
        // Hold the response past the short preflight timeout.
        tokio::time::sleep(Duration::from_millis(140)).await;
        let id = request.id.clone().expect("id");
        host.send(&Envelope::response(id, SEQUENCE_GET, json!(sequence())))
            .await;
        // The late response is refused as an unsolicited request.
        let late_reply = host.recv().await;
        assert_eq!(late_reply.message_type, ERROR);
        let error: ErrorPayload = decode(&late_reply);
        assert_eq!(error.code, "unsupported_request");
    };
    let (result, ()) = tokio::join!(future, host_future);
    assert!(matches!(result, Err(core_host::Error::Timeout)));
    assert!(started.elapsed() >= Duration::from_millis(75));
    assert!(started.elapsed() < Duration::from_secs(2));
    assert_eq!(server.request_timeout(), Duration::from_secs(2));

    // A later request can still wait longer than the short per-call timeout.
    let slow_request = server.request(SEQUENCE_GET, json!({}));
    let slow_host = async {
        let request = host.recv().await;
        tokio::time::sleep(Duration::from_millis(120)).await;
        let id = request.id.clone().expect("id");
        host.send(&Envelope::response(id, SEQUENCE_GET, json!(sequence())))
            .await;
    };
    let (response, ()) = tokio::join!(slow_request, slow_host);
    let response = response.expect("server timeout remains longer than 80 ms");
    assert_eq!(decode::<core_host::SequenceInfo>(&response).id, "seq-1");
}

#[tokio::test(flavor = "multi_thread")]
async fn v11_batch_messages_round_trip_with_tick_strings() {
    let (_dir, server) = start().await;
    let mut cep = MockHost::connect(server.local_addr().port()).await;
    cep.handshake_as(server.local_addr().port(), server.token(), "cep")
        .await;
    wait_components(&server, &[BridgeComponent::Cep]).await;
    let mut uxp = MockHost::connect(server.local_addr().port()).await;
    uxp.handshake_as(server.local_addr().port(), server.token(), "uxp")
        .await;
    wait_components(&server, &[BridgeComponent::Cep, BridgeComponent::Uxp]).await;

    // Cut batch with tick strings and signed delta strings (no floats).
    let cut_request = CutBatchRequest {
        request_id: "plan-1".to_string(),
        batch_index: 2,
        batch_count: 4,
        sequence_id: "seq-1".to_string(),
        sequence_name: "Podcast episode 12".to_string(),
        operations: vec![
            CutOperation::Razor {
                track: TrackRef {
                    kind: TrackKind::Video,
                    index: 0,
                },
                at: Tick(10_160_640_000),
            },
            CutOperation::Remove {
                track: TrackRef {
                    kind: TrackKind::Audio,
                    index: 0,
                },
                start: Tick(10_160_640_000),
                end: Tick(20_321_280_000),
            },
            CutOperation::Move {
                track: TrackRef {
                    kind: TrackKind::Audio,
                    index: 0,
                },
                from_start: Tick(20_321_280_000),
                from_end: Tick(30_481_920_000),
                from_in_point: Tick(1_016_064_000),
                delta: -10_160_640_000,
            },
        ],
        expected_before: vec![TrackExpectation {
            track: TrackRef {
                kind: TrackKind::Video,
                index: 0,
            },
            clip_count: 1,
            first_start: Some(Tick(0)),
            last_end: Some(Tick(30_481_920_000)),
        }],
        extract_ranges: Vec::new(),
        track_outputs: Vec::new(),
        disable_output_tracks: None,
        transition_remove: Vec::new(),
        transition_add: Vec::new(),
        last_batch: false,
    };
    let batch_response = BatchReport {
        request_id: "plan-1".to_string(),
        batch_index: 2,
        applied: 3,
        counts: BatchCounts {
            razors: 1,
            removes: 1,
            moves: 1,
            ..BatchCounts::default()
        },
        elapsed_ms: 12,
        transitions: Vec::new(),
    };
    let (request, response) = exchange(
        &server,
        &mut cep,
        CUT_BATCH,
        json!(cut_request),
        json!(batch_response),
    )
    .await;
    assert_eq!(request.payload["requestId"], "plan-1");
    assert_eq!(request.payload["batchIndex"], 2);
    assert_eq!(request.payload["batchCount"], 4);
    assert_eq!(request.payload["operations"][0]["op"], "razor");
    assert_eq!(request.payload["operations"][0]["at"], "10160640000");
    assert_eq!(request.payload["operations"][2]["delta"], "-10160640000");
    assert!(request.payload["operations"][2]["fromInPoint"].is_string());
    assert_eq!(request.payload["expectedBefore"][0]["clipCount"], 1);
    assert_eq!(request.payload["expectedBefore"][0]["firstStart"], "0");
    assert_eq!(
        request.payload["expectedBefore"][0]["lastEnd"],
        "30481920000"
    );
    let decoded: BatchReport = decode(&response);
    assert_eq!(decoded.counts.moves, 1);
    assert_eq!(decoded.elapsed_ms, 12);

    // Transitions apply.
    let transitions_request = TransitionsApplyRequest {
        request_id: "plan-1-t".to_string(),
        batch_index: 0,
        sequence_id: "seq-1".to_string(),
        sequence_name: "Podcast episode 12".to_string(),
        remove: vec![TransitionInfo {
            track: TrackRef {
                kind: TrackKind::Video,
                index: 0,
            },
            name: "Cross Dissolve".to_string(),
            start: Tick(100),
            end: Tick(200),
        }],
        add: vec![TransitionReAdd {
            track: TrackRef {
                kind: TrackKind::Video,
                index: 0,
            },
            name: "Cross Dissolve".to_string(),
            start: Tick(50),
            end: Tick(150),
            target_start: Tick(150),
        }],
    };
    let transition_response = BatchReport {
        request_id: "plan-1-t".to_string(),
        batch_index: 0,
        applied: 1,
        counts: BatchCounts {
            transitions_removed: 1,
            transitions_added: 1,
            ..BatchCounts::default()
        },
        elapsed_ms: 20,
        transitions: vec![TransitionInfo {
            track: TrackRef {
                kind: TrackKind::Video,
                index: 0,
            },
            name: "Cross Dissolve".to_string(),
            start: Tick(50),
            end: Tick(150),
        }],
    };
    let (request, response) = exchange(
        &server,
        &mut cep,
        TRANSITIONS_APPLY,
        json!(transitions_request),
        json!(transition_response),
    )
    .await;
    assert_eq!(request.payload["add"][0]["targetStart"], "150");
    let decoded: BatchReport = decode(&response);
    assert_eq!(decoded.transitions.len(), 1);

    // Markers apply on UXP.
    let markers_request = MarkersApplyRequest {
        request_id: "plan-1-m".to_string(),
        batch_index: 0,
        sequence_id: "seq-1".to_string(),
        sequence_name: "Podcast episode 12".to_string(),
        moves: vec![core_host::MarkerMove {
            name: "Mid".to_string(),
            comments: "c".to_string(),
            from: Tick(600),
            to: Tick(400),
        }],
        deletes: vec![core_host::MarkerDelete {
            name: "Intro".to_string(),
            comments: "c".to_string(),
            from: Tick(120),
        }],
        adds: Vec::new(),
        last_batch: true,
    };
    let markers_response = BatchReport {
        request_id: "plan-1-m".to_string(),
        batch_index: 0,
        applied: 2,
        counts: BatchCounts {
            markers_moved: 1,
            markers_deleted: 1,
            ..BatchCounts::default()
        },
        elapsed_ms: 8,
        transitions: Vec::new(),
    };
    let request_future =
        server.request_to(BridgeComponent::Uxp, MARKERS_APPLY, json!(markers_request));
    let host_future = async {
        let request = uxp.recv().await;
        assert_eq!(request.message_type, MARKERS_APPLY);
        assert_eq!(request.payload["moves"][0]["from"], "600");
        let id = request.id.clone().expect("id");
        uxp.send(&Envelope::response(
            id,
            MARKERS_APPLY,
            json!(markers_response),
        ))
        .await;
    };
    let (response, ()) = tokio::join!(request_future, host_future);
    let decoded: BatchReport = decode(&response.expect("markers"));
    assert_eq!(decoded.counts.markers_moved, 1);

    // Clips read on UXP.
    let clips_request = ClipsReadRequest {
        request_id: "plan-1-r".to_string(),
        batch_index: 0,
        sequence_id: "seq-1".to_string(),
        sequence_name: "Podcast episode 12".to_string(),
        tracks: vec![
            TrackRef {
                kind: TrackKind::Video,
                index: 0,
            },
            TrackRef {
                kind: TrackKind::Audio,
                index: 0,
            },
        ],
    };
    let clips_response = ClipsReadResponse {
        request_id: "plan-1-r".to_string(),
        batch_index: 0,
        clips: Vec::new(),
        markers: vec![core_host::MarkerInfo {
            name: "Mid".to_string(),
            comments: "c".to_string(),
            start: Tick(400),
        }],
        transitions: Vec::new(),
        applied: 0,
        counts: BatchCounts::default(),
        elapsed_ms: 5,
    };
    let request_future =
        server.call_to::<ClipsReadResponse>(BridgeComponent::Uxp, CLIPS_READ, json!(clips_request));
    let host_future = async {
        let request = uxp.recv().await;
        assert_eq!(request.message_type, CLIPS_READ);
        let id = request.id.clone().expect("id");
        uxp.send(&Envelope::response(id, CLIPS_READ, json!(clips_response)))
            .await;
    };
    let (parsed, ()) = tokio::join!(request_future, host_future);
    assert_eq!(parsed.expect("clips").markers[0].start, Tick(400));

    // Restore prepare on CEP and restore batch on UXP.
    let prepare_request = RestorePrepareRequest {
        request_id: "restore-1".to_string(),
        batch_index: 0,
        sequence_id: "seq-1".to_string(),
        sequence_name: "Podcast episode 12".to_string(),
        backup_name: "Podcast episode 12 backup".to_string(),
        tracks: vec![TrackRef {
            kind: TrackKind::Video,
            index: 0,
        }],
        last_batch: true,
        preserve_unsupported: false,
    };
    let prepare_response = RestorePrepareResponse {
        request_id: "restore-1".to_string(),
        batch_index: 0,
        applied: 1,
        counts: BatchCounts {
            cleared: 1,
            ..BatchCounts::default()
        },
        clips: Vec::new(),
        transitions: Vec::new(),
        markers: Vec::new(),
        tracks: Vec::new(),
        locked: Vec::new(),
        elapsed_ms: 4,
    };
    let (_request, response) = exchange(
        &server,
        &mut cep,
        RESTORE_PREPARE,
        json!(prepare_request),
        json!(prepare_response),
    )
    .await;
    assert_eq!(decode::<RestorePrepareResponse>(&response).applied, 1);

    let restore_request = RestoreBatchRequest {
        request_id: "restore-1".to_string(),
        batch_index: 0,
        batch_count: 1,
        sequence_id: "seq-1".to_string(),
        working_name: "Podcast episode 12".to_string(),
        backup_name: "Podcast episode 12 backup".to_string(),
        tracks: vec![TrackRef {
            kind: TrackKind::Video,
            index: 0,
        }],
        locked: Vec::new(),
        last_batch: true,
    };
    let restore_response = BatchReport {
        request_id: "restore-1".to_string(),
        batch_index: 0,
        applied: 1,
        counts: BatchCounts {
            cloned: 1,
            ..BatchCounts::default()
        },
        elapsed_ms: 7,
        transitions: Vec::new(),
    };
    let request_future =
        server.call_to::<BatchReport>(BridgeComponent::Uxp, RESTORE_BATCH, json!(restore_request));
    let host_future = async {
        let request = uxp.recv().await;
        assert_eq!(request.message_type, RESTORE_BATCH);
        let id = request.id.clone().expect("id");
        uxp.send(&Envelope::response(
            id,
            RESTORE_BATCH,
            json!(restore_response),
        ))
        .await;
    };
    let (parsed, ()) = tokio::join!(request_future, host_future);
    assert_eq!(parsed.expect("restore").counts.cloned, 1);

    // Route B swap phase on CEP.
    let swap_request = core_host::RestoreSwapRequest {
        request_id: "restore-b".to_string(),
        phase: "repoint".to_string(),
        sequence_id: "seq-1".to_string(),
        sequence_name: "Podcast episode 12".to_string(),
        backup_name: "Podcast episode 12 backup".to_string(),
        backup_sequence_id: Some("seq-backup".to_string()),
        sequence_bin_path: Some("Outer/Inner".to_string()),
        player_seconds: Some(1.5),
    };
    let swap_response = core_host::RestoreSwapResponse {
        request_id: "restore-b".to_string(),
        phase: "repoint".to_string(),
        old_sequence_id: "seq-1".to_string(),
        old_sequence_present: true,
        backup_sequence_id: "seq-backup".to_string(),
        backup_present: true,
        references_checked: 2,
        references_repointed: 2,
        ..core_host::RestoreSwapResponse::default()
    };
    let (sent, response) = exchange(
        &server,
        &mut cep,
        core_host::RESTORE_SWAP,
        json!(swap_request),
        json!(swap_response),
    )
    .await;
    assert_eq!(sent.payload["backupSequenceId"], "seq-backup");
    assert_eq!(sent.payload["sequenceBinPath"], "Outer/Inner");
    assert_eq!(sent.payload["playerSeconds"], 1.5);
    let parsed: core_host::RestoreSwapResponse = decode(&response);
    assert_eq!(parsed.references_repointed, 2);
    assert_eq!(parsed.backup_sequence_id, "seq-backup");

    // Audio render on CEP.
    let render_request = AudioRenderRequest {
        request_id: "render-1".to_string(),
        batch_index: 0,
        sequence_id: "seq-1".to_string(),
        sequence_name: "Podcast episode 12".to_string(),
        start: Tick(0),
        end: Tick(10_160_640_000),
        output_path: "out.wav".to_string(),
    };
    let render_response = core_host::AudioRenderResponse {
        request_id: "render-1".to_string(),
        batch_index: 0,
        applied: 1,
        counts: BatchCounts::default(),
        path: "out.wav".to_string(),
        elapsed_ms: 9,
    };
    let (request, response) = exchange(
        &server,
        &mut cep,
        AUDIO_RENDER,
        json!(render_request),
        json!(render_response),
    )
    .await;
    assert_eq!(request.payload["end"], "10160640000");
    assert_eq!(
        decode::<core_host::AudioRenderResponse>(&response).path,
        "out.wav"
    );
}

#[test]
fn restore_request_carries_bin_path_and_cut_time_baseline() {
    let track = TrackRef {
        kind: TrackKind::Video,
        index: 0,
    };
    let clip = core_host::ClipInfo {
        track,
        name: "take.mov".to_string(),
        start: Tick(0),
        end: Tick(1_000),
        in_point: Tick(0),
        out_point: Tick(1_000),
        speed: "1".to_string(),
        enabled: true,
        project_item: Some("take.mov".to_string()),
    };
    let baseline = core_host::RestoreBaseline {
        clips: vec![clip],
        markers: vec![core_host::MarkerInfo {
            name: "start".to_string(),
            comments: String::new(),
            start: Tick(10),
        }],
        transitions: vec![TransitionInfo {
            track,
            name: "Cross Dissolve".to_string(),
            start: Tick(20),
            end: Tick(30),
        }],
    };
    let request = core_host::RestoreRequest {
        sequence_id: "seq-1".to_string(),
        sequence_name: "Episode".to_string(),
        backup_name: "Episode SvaraFlow backup".to_string(),
        backup_sequence_id: Some("backup-1".to_string()),
        sequence_bin_path: Some("Outer/Inner".to_string()),
        restore_baseline: Some(baseline),
    };
    let value = serde_json::to_value(&request).expect("restore request json");
    assert_eq!(value["sequenceBinPath"], "Outer/Inner");
    assert_eq!(value["restoreBaseline"]["clips"][0]["name"], "take.mov");
    assert_eq!(value["restoreBaseline"]["markers"][0]["name"], "start");
    assert_eq!(
        value["restoreBaseline"]["transitions"][0]["name"],
        "Cross Dissolve"
    );
    let decoded: core_host::RestoreRequest =
        serde_json::from_value(value).expect("restore request decode");
    assert_eq!(decoded, request);

    // Older records without the new optional fields still decode.
    let legacy: core_host::RestoreRequest = serde_json::from_value(json!({
        "sequenceId": "seq-1",
        "sequenceName": "Episode",
        "backupName": "Episode SvaraFlow backup"
    }))
    .expect("legacy restore request");
    assert!(legacy.sequence_bin_path.is_none());
    assert!(legacy.restore_baseline.is_none());

    let backup = core_host::BackupInfo {
        backup_id: "backup-1".to_string(),
        backup_sequence_id: Some("backup-seq-1".to_string()),
        sequence_name: "Episode".to_string(),
        sequence_bin_path: Some("Outer/Inner".to_string()),
        clone_ms: None,
        move_ms: None,
        save_ms: None,
        elapsed_ms: None,
    };
    let backup_value = serde_json::to_value(&backup).expect("backup json");
    assert_eq!(backup_value["sequenceBinPath"], "Outer/Inner");
}

#[test]
fn hello_capabilities_round_trip_optional() {
    use core_host::HostCapabilities;
    let caps = HostCapabilities {
        qe: true,
        razor: true,
        add_transition: true,
        host_render: true,
    };
    let hello = core_host::Hello {
        token: "t".to_string(),
        host: "Premiere Pro".to_string(),
        host_version: "26.5.2".to_string(),
        bridge_version: "0.1.0".to_string(),
        component: Some(BridgeComponent::Cep),
        capabilities: Some(caps),
    };
    let value = serde_json::to_value(&hello).expect("hello");
    assert_eq!(value["capabilities"]["qe"], true);
    assert_eq!(value["capabilities"]["hostRender"], true);
    let decoded: core_host::Hello = serde_json::from_value(value).expect("decode");
    assert_eq!(decoded.capabilities, Some(caps));
    // A legacy hello without capabilities still decodes.
    let legacy: core_host::Hello = serde_json::from_value(json!({
        "token": "t", "host": "Old", "hostVersion": "1", "bridgeVersion": "1"
    }))
    .expect("legacy");
    assert!(legacy.capabilities.is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn cep_capabilities_are_reported_and_uxp_does_not_override_them() {
    let (_dir, server) = start().await;
    let port = server.local_addr().port();
    let token = server.token().to_string();
    let caps = HostCapabilities {
        qe: true,
        razor: true,
        add_transition: false,
        host_render: true,
    };
    let mut cep = MockHost::connect(port).await;
    cep.send(&Envelope::request(
        "hello-cep",
        HELLO,
        json!({
            "token": token,
            "host": "Premiere Pro",
            "hostVersion": "26.5.2",
            "bridgeVersion": "0.1.0",
            "component": "cep",
            "capabilities": caps
        }),
    ))
    .await;
    wait_components(&server, &[BridgeComponent::Cep]).await;
    assert_eq!(
        server
            .connected_info(BridgeComponent::Cep)
            .await
            .and_then(|info| info.capabilities),
        Some(caps)
    );

    // A later UXP hello has no capabilities and must not hide CEP's report.
    let mut uxp = MockHost::connect(port).await;
    uxp.handshake_as(port, &token, "uxp").await;
    wait_components(&server, &[BridgeComponent::Cep, BridgeComponent::Uxp]).await;
    assert_eq!(server.connected_capabilities().await, Some(caps));
    let uxp_info = server
        .connected_info(BridgeComponent::Uxp)
        .await
        .expect("uxp info");
    assert!(uxp_info.capabilities.is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn transitions_read_and_sequence_usage_round_trip_on_cep() {
    let (_dir, server) = start().await;
    let mut cep = MockHost::connect(server.local_addr().port()).await;
    cep.handshake_as(server.local_addr().port(), server.token(), "cep")
        .await;
    wait_components(&server, &[BridgeComponent::Cep]).await;
    let request = TransitionsReadRequest {
        request_id: "tr-1".to_string(),
        sequence_id: "seq-1".to_string(),
        sequence_name: "Podcast episode 12".to_string(),
    };
    let response = TransitionsReadResponse {
        request_id: "tr-1".to_string(),
        transitions: vec![TransitionInfo {
            track: TrackRef {
                kind: TrackKind::Video,
                index: 0,
            },
            name: "Cross Dissolve".to_string(),
            start: Tick(100),
            end: Tick(120),
        }],
        elapsed_ms: 3,
    };
    let (sent, received) = exchange(
        &server,
        &mut cep,
        TRANSITIONS_READ,
        json!(request),
        json!(response),
    )
    .await;
    assert_eq!(sent.message_type, TRANSITIONS_READ);
    assert_eq!(sent.payload["sequenceId"], "seq-1");
    let parsed: TransitionsReadResponse = decode(&received);
    assert_eq!(parsed.transitions.len(), 1);
    assert_eq!(parsed.transitions[0].end, Tick(120));

    let usage_request = SequenceUsageRequest {
        request_id: "usage-1".to_string(),
        sequence_id: "seq-1".to_string(),
        sequence_name: "Podcast episode 12".to_string(),
    };
    let usage_response = SequenceUsageResponse {
        request_id: "usage-1".to_string(),
        containing_count: 2,
        scanned_count: 5,
        capped: true,
        elapsed_ms: 7,
    };
    let request_future = server.call_to::<SequenceUsageResponse>(
        BridgeComponent::Cep,
        SEQUENCE_USAGE,
        json!(usage_request),
    );
    let host_future = async {
        let request = cep.recv().await;
        assert_eq!(request.message_type, SEQUENCE_USAGE);
        let id = request.id.clone().expect("id");
        cep.send(&Envelope::response(
            id,
            SEQUENCE_USAGE,
            json!(usage_response),
        ))
        .await;
    };
    let (parsed, ()) = tokio::join!(request_future, host_future);
    let parsed = parsed.expect("usage");
    assert_eq!(parsed.containing_count, 2);
    assert!(parsed.capped);
}

#[test]
fn tick_serializes_as_decimal_string_and_refuses_numbers() {
    let tick = Tick(254_016_000_000);
    assert_eq!(
        serde_json::to_string(&tick).expect("json"),
        "\"254016000000\""
    );
    assert_eq!(
        serde_json::from_str::<Tick>("\"254016000000\"").expect("parse"),
        tick
    );
    assert!(serde_json::from_str::<Tick>("254016000000").is_err());
    assert!(serde_json::from_str::<Tick>("\"12.5\"").is_err());
    assert!(serde_json::from_str::<Tick>("\"abc\"").is_err());
    let range = TickRange {
        start: Tick(1),
        end: Tick(2),
    };
    let encoded = serde_json::to_string(&range).expect("range");
    assert_eq!(encoded, "{\"start\":\"1\",\"end\":\"2\"}");
}

#[test]
fn track_config_wire_shape_uses_lowercase_modes() {
    let config = TrackConfig {
        track: TrackRef {
            kind: TrackKind::Audio,
            index: 0,
        },
        name: "Dialogue".to_string(),
        locked: false,
        mode: TrackMode::Analyse,
    };
    let value = serde_json::to_value(&config).expect("config");
    assert_eq!(value["mode"], "analyse");
    assert_eq!(value["track"]["kind"], "audio");
    assert_eq!(value["track"]["index"], 0);
    let _ = SCOPE_GET;
}

#[test]
fn extract_cut_batch_wire_round_trips_ranges_and_track_outputs() {
    let request = CutBatchRequest {
        request_id: "extract-1".to_string(),
        batch_index: 0,
        batch_count: 2,
        sequence_id: "seq-1".to_string(),
        sequence_name: "Podcast episode 12".to_string(),
        operations: Vec::new(),
        extract_ranges: vec![
            TickRange {
                start: Tick(1_000),
                end: Tick(2_000),
            },
            TickRange {
                start: Tick(500),
                end: Tick(800),
            },
        ],
        track_outputs: vec![
            core_host::TrackMuteState {
                track: TrackRef {
                    kind: TrackKind::Video,
                    index: 0,
                },
                muted: true,
            },
            core_host::TrackMuteState {
                track: TrackRef {
                    kind: TrackKind::Audio,
                    index: 1,
                },
                muted: false,
            },
        ],
        disable_output_tracks: Some(vec![TrackRef {
            kind: TrackKind::Audio,
            index: 1,
        }]),
        expected_before: vec![TrackExpectation {
            track: TrackRef {
                kind: TrackKind::Video,
                index: 0,
            },
            clip_count: 1,
            first_start: Some(Tick(0)),
            last_end: Some(Tick(2_000)),
        }],
        transition_remove: Vec::new(),
        transition_add: Vec::new(),
        last_batch: false,
    };
    let value = serde_json::to_value(&request).expect("request json");
    assert_eq!(value["operations"], serde_json::json!([]));
    assert_eq!(value["extractRanges"][0]["start"], "1000");
    assert_eq!(value["extractRanges"][1]["end"], "800");
    assert_eq!(value["trackOutputs"][0]["muted"], true);
    assert_eq!(value["trackOutputs"][1]["track"]["kind"], "audio");
    assert_eq!(value["disableOutputTracks"][0]["kind"], "audio");
    assert_eq!(value["disableOutputTracks"][0]["index"], 1);
    let decoded: CutBatchRequest = serde_json::from_value(value).expect("decode");
    assert_eq!(decoded, request);
    // Legacy requests without the extract fields still decode.
    let legacy: CutBatchRequest = serde_json::from_value(serde_json::json!({
        "requestId": "legacy",
        "batchIndex": 0,
        "batchCount": 1,
        "sequenceId": "seq-1",
        "sequenceName": "Episode",
        "operations": [],
        "expectedBefore": [],
        "lastBatch": true
    }))
    .expect("legacy cut batch");
    assert!(legacy.extract_ranges.is_empty());
    assert!(legacy.track_outputs.is_empty());
    assert!(legacy.disable_output_tracks.is_none());
}

#[test]
fn extract_cut_batch_distinguishes_absent_empty_and_explicit_disable_output_tracks() {
    let base = serde_json::json!({
        "requestId": "extract-2",
        "batchIndex": 0,
        "batchCount": 1,
        "sequenceId": "seq-1",
        "sequenceName": "Episode",
        "operations": [],
        "extractRanges": [],
        "trackOutputs": [],
        "expectedBefore": [],
        "lastBatch": true
    });
    let absent: CutBatchRequest = serde_json::from_value(base.clone()).expect("absent");
    assert!(absent.disable_output_tracks.is_none());
    assert!(serde_json::to_value(&absent)
        .unwrap()
        .get("disableOutputTracks")
        .is_none());

    let mut empty_value = base.clone();
    empty_value["disableOutputTracks"] = serde_json::json!([]);
    let empty: CutBatchRequest = serde_json::from_value(empty_value).expect("empty");
    assert_eq!(empty.disable_output_tracks, Some(Vec::new()));
    assert_eq!(
        serde_json::to_value(&empty).unwrap()["disableOutputTracks"],
        serde_json::json!([])
    );

    let mut explicit_value = base;
    explicit_value["disableOutputTracks"] = serde_json::json!([
        {"kind": "video", "index": 0},
        {"kind": "audio", "index": 2}
    ]);
    let explicit: CutBatchRequest = serde_json::from_value(explicit_value).expect("explicit");
    assert_eq!(
        explicit.disable_output_tracks,
        Some(vec![
            TrackRef {
                kind: TrackKind::Video,
                index: 0
            },
            TrackRef {
                kind: TrackKind::Audio,
                index: 2
            }
        ])
    );
}

#[test]
fn sequence_info_serializes_track_output_states_and_mute_states() {
    let mut info = sequence();
    info.tracks[0].muted = true;
    info.video_tracks.push(core_host::VideoTrack {
        id: "V1".to_string(),
        name: "Main".to_string(),
        locked: false,
        muted: true,
    });
    let value = serde_json::to_value(&info).expect("sequence");
    assert_eq!(value["tracks"][0]["muted"], true);
    assert_eq!(value["tracks"][1]["muted"], false);
    assert_eq!(value["videoTracks"][0]["muted"], true);
    let decoded: core_host::SequenceInfo = serde_json::from_value(value).expect("decode");
    assert_eq!(decoded, info);
    let states = info.mute_states();
    assert_eq!(states.len(), 3);
    assert_eq!(
        states[0],
        core_host::TrackMuteState {
            track: TrackRef {
                kind: TrackKind::Video,
                index: 0
            },
            muted: true
        }
    );
    assert_eq!(
        states[1],
        core_host::TrackMuteState {
            track: TrackRef {
                kind: TrackKind::Audio,
                index: 0
            },
            muted: true
        }
    );
    assert!(core_host::mute_states_match(&states, &states));
    let mut changed = states.clone();
    changed[2].muted = true;
    assert!(!core_host::mute_states_match(&states, &changed));
}

#[tokio::test(flavor = "multi_thread")]
async fn outputs_restore_round_trips_original_track_output_states_on_cep() {
    let (_dir, server) = start().await;
    let mut cep = MockHost::connect(server.local_addr().port()).await;
    cep.handshake_as(server.local_addr().port(), server.token(), "cep")
        .await;
    wait_components(&server, &[BridgeComponent::Cep]).await;
    let tracks = vec![
        core_host::TrackMuteState {
            track: TrackRef {
                kind: TrackKind::Video,
                index: 0,
            },
            muted: true,
        },
        core_host::TrackMuteState {
            track: TrackRef {
                kind: TrackKind::Audio,
                index: 1,
            },
            muted: false,
        },
    ];
    let request = core_host::OutputsRestoreRequest {
        request_id: "outputs-1".to_string(),
        sequence_id: "seq-1".to_string(),
        sequence_name: "Podcast episode 12".to_string(),
        tracks: tracks.clone(),
    };
    let response = core_host::OutputsRestoreResponse {
        request_id: "outputs-1".to_string(),
        sequence_id: "seq-1".to_string(),
        tracks: tracks.clone(),
        changed: 1,
        elapsed_ms: 4,
    };
    let request_future = server.call_to::<core_host::OutputsRestoreResponse>(
        BridgeComponent::Cep,
        core_host::OUTPUTS_RESTORE,
        json!(request),
    );
    let host_future = async {
        let sent = cep.recv().await;
        assert_eq!(sent.message_type, core_host::OUTPUTS_RESTORE);
        assert_eq!(sent.payload["tracks"][0]["muted"], true);
        let id = sent.id.clone().expect("id");
        cep.send(&Envelope::response(
            id,
            core_host::OUTPUTS_RESTORE,
            json!(response),
        ))
        .await;
    };
    let (parsed, ()) = tokio::join!(request_future, host_future);
    let parsed = parsed.expect("outputs restore");
    assert_eq!(parsed.changed, 1);
    assert!(core_host::mute_states_match(&tracks, &parsed.tracks));
    assert!(core_host::MESSAGE_TYPES.contains(&core_host::OUTPUTS_RESTORE));
}

#[tokio::test(flavor = "multi_thread")]
async fn locks_restore_round_trips_original_track_states_on_cep() {
    let (_dir, server) = start().await;
    let mut cep = MockHost::connect(server.local_addr().port()).await;
    cep.handshake_as(server.local_addr().port(), server.token(), "cep")
        .await;
    wait_components(&server, &[BridgeComponent::Cep]).await;
    let tracks = vec![
        core_host::TrackLockState {
            track: TrackRef {
                kind: TrackKind::Video,
                index: 0,
            },
            locked: false,
        },
        core_host::TrackLockState {
            track: TrackRef {
                kind: TrackKind::Audio,
                index: 1,
            },
            locked: true,
        },
    ];
    let request = core_host::LocksRestoreRequest {
        request_id: "locks-1".to_string(),
        sequence_id: "seq-1".to_string(),
        sequence_name: "Podcast episode 12".to_string(),
        tracks: tracks.clone(),
    };
    let response = core_host::LocksRestoreResponse {
        request_id: "locks-1".to_string(),
        sequence_id: "seq-1".to_string(),
        tracks: tracks.clone(),
        changed: 1,
        elapsed_ms: 4,
    };
    let request_future = server.call_to::<core_host::LocksRestoreResponse>(
        BridgeComponent::Cep,
        core_host::LOCKS_RESTORE,
        json!(request),
    );
    let host_future = async {
        let sent = cep.recv().await;
        assert_eq!(sent.message_type, core_host::LOCKS_RESTORE);
        assert_eq!(sent.payload["tracks"][1]["locked"], true);
        let id = sent.id.clone().expect("id");
        cep.send(&Envelope::response(
            id,
            core_host::LOCKS_RESTORE,
            json!(response),
        ))
        .await;
    };
    let (parsed, ()) = tokio::join!(request_future, host_future);
    let parsed = parsed.expect("locks restore");
    assert_eq!(parsed.changed, 1);
    assert!(core_host::lock_states_match(&tracks, &parsed.tracks));
}

#[test]
fn uxp_cut_batch_wire_round_trips_all_transactions_with_tick_strings() {
    let track = TrackRef {
        kind: TrackKind::Audio,
        index: 1,
    };
    let transactions = vec![
        (
            UxpCutTransaction::Clone {
                track,
                items: vec![UxpCloneItem {
                    source_start: Tick(100),
                    scratch_start: Tick(9_000),
                }],
            },
            vec!["sourceStart", "scratchStart"],
            "clone",
        ),
        (
            UxpCutTransaction::RemoveOriginals {
                track,
                items: vec![UxpRemoveItem {
                    start: Tick(100),
                    end: Tick(200),
                }],
            },
            vec!["start", "end"],
            "removeOriginals",
        ),
        (
            UxpCutTransaction::SetEnd {
                track,
                items: vec![UxpSetEndItem {
                    clip_start: Tick(100),
                    end: Tick(200),
                }],
            },
            vec!["clipStart", "end"],
            "setEnd",
        ),
        (
            UxpCutTransaction::SetOut {
                track,
                items: vec![UxpSetOutItem {
                    clip_start: Tick(100),
                    out_point: Tick(250),
                }],
            },
            vec!["clipStart", "outPoint"],
            "setOut",
        ),
        (
            UxpCutTransaction::SetIn {
                track,
                items: vec![UxpSetInItem {
                    clip_start: Tick(100),
                    in_point: Tick(20),
                }],
            },
            vec!["clipStart", "inPoint"],
            "setIn",
        ),
        (
            UxpCutTransaction::Move {
                track,
                items: vec![UxpMoveItem {
                    clip_start: Tick(100),
                    delta: -10_160_640_000,
                }],
            },
            vec!["clipStart", "delta"],
            "move",
        ),
    ];
    for (transaction, tick_fields, phase) in transactions {
        let request = UxpCutBatchRequest {
            request_id: "plan-uxp".to_string(),
            batch_index: 3,
            batch_count: 9,
            sequence_id: "seq-1".to_string(),
            sequence_name: "Podcast episode 12".to_string(),
            expected_before: vec![TrackExpectation {
                track,
                clip_count: 2,
                first_start: Some(Tick(0)),
                last_end: Some(Tick(1000)),
            }],
            last_batch: false,
            transaction,
        };
        let value = serde_json::to_value(&request).expect("uxp request json");
        assert_eq!(value["transaction"]["phase"], phase);
        for field in &tick_fields {
            assert!(
                value["transaction"]["items"][0][*field].is_string(),
                "{phase} field {field} must be a decimal tick string"
            );
        }
        assert_eq!(value["expectedBefore"][0]["clipCount"], 2);
        assert_eq!(value["expectedBefore"][0]["firstStart"], "0");
        assert_eq!(value["expectedBefore"][0]["lastEnd"], "1000");
        assert_no_floats(&value);
        let back: UxpCutBatchRequest =
            serde_json::from_value(value).expect("uxp request round trip");
        assert_eq!(back, request);
    }
    let move_value = serde_json::to_value(UxpCutTransaction::Move {
        track,
        items: vec![UxpMoveItem {
            clip_start: Tick(100),
            delta: -10_160_640_000,
        }],
    })
    .expect("move json");
    assert_eq!(move_value["items"][0]["delta"], "-10160640000");
    assert_eq!(move_value["items"][0]["clipStart"], "100");
}

#[tokio::test(flavor = "multi_thread")]
async fn fallback_reads_and_markers_route_to_cep_when_uxp_is_absent() {
    let (_dir, server) = start().await;
    assert_eq!(server.request_timeout(), Duration::from_secs(60));
    let mut cep = MockHost::connect(server.local_addr().port()).await;
    cep.handshake_as(server.local_addr().port(), server.token(), "cep")
        .await;
    wait_components(&server, &[BridgeComponent::Cep]).await;

    let clips_payload = ClipsReadResponse {
        request_id: "fallback-read".to_string(),
        batch_index: 0,
        clips: Vec::new(),
        markers: Vec::new(),
        transitions: Vec::new(),
        applied: 0,
        counts: BatchCounts::default(),
        elapsed_ms: 4,
    };
    let (request, response) = exchange(
        &server,
        &mut cep,
        CLIPS_READ,
        json!({
            "requestId": "fallback-read",
            "batchIndex": 0,
            "sequenceId": "seq-1",
            "sequenceName": "Podcast episode 12",
            "tracks": []
        }),
        serde_json::to_value(&clips_payload).expect("clips response"),
    )
    .await;
    assert_eq!(request.message_type, CLIPS_READ);
    let decoded: ClipsReadResponse = decode(&response);
    assert_eq!(decoded.request_id, "fallback-read");

    let markers_payload = BatchReport {
        request_id: "fallback-markers".to_string(),
        batch_index: 0,
        applied: 1,
        counts: BatchCounts::default(),
        elapsed_ms: 2,
        transitions: Vec::new(),
    };
    let (request, response) = exchange(
        &server,
        &mut cep,
        MARKERS_APPLY,
        json!({
            "requestId": "fallback-markers",
            "batchIndex": 0,
            "sequenceId": "seq-1",
            "sequenceName": "Podcast episode 12",
            "moves": [],
            "deletes": [],
            "adds": [],
            "lastBatch": true
        }),
        serde_json::to_value(&markers_payload).expect("markers response"),
    )
    .await;
    assert_eq!(request.message_type, MARKERS_APPLY);
    let decoded: BatchReport = decode(&response);
    assert_eq!(decoded.applied, 1);

    // With the dev-only UXP routing switch on and UXP connected, the same
    // shared requests route to UXP (the switch defaults off and never exists
    // in release builds).
    let mut uxp = MockHost::connect(server.local_addr().port()).await;
    uxp.handshake_as(server.local_addr().port(), server.token(), "uxp")
        .await;
    wait_components(&server, &[BridgeComponent::Cep, BridgeComponent::Uxp]).await;
    server.set_uxp_dev_routing(true);
    let (request, _response) = exchange(
        &server,
        &mut uxp,
        CLIPS_READ,
        json!({
            "requestId": "uxp-read",
            "batchIndex": 0,
            "sequenceId": "seq-1",
            "sequenceName": "Podcast episode 12",
            "tracks": []
        }),
        serde_json::to_value(&clips_payload).expect("clips response"),
    )
    .await;
    assert_eq!(request.message_type, CLIPS_READ);
    assert!(
        cep.recv_timeout().await.is_none(),
        "CEP must not see the UXP-routed read"
    );
}

fn assert_no_floats(value: &Value) {
    match value {
        Value::Number(number) => assert!(
            number.is_u64() || number.is_i64(),
            "wire number {number} must be an integer, not a float"
        ),
        Value::Array(items) => {
            for item in items {
                assert_no_floats(item);
            }
        }
        Value::Object(map) => {
            for item in map.values() {
                assert_no_floats(item);
            }
        }
        _ => {}
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn uxp_cut_batch_routes_to_uxp_not_cep() {
    let (_dir, server) = start().await;
    let mut cep = MockHost::connect(server.local_addr().port()).await;
    cep.handshake_as(server.local_addr().port(), server.token(), "cep")
        .await;
    wait_components(&server, &[BridgeComponent::Cep]).await;
    let mut uxp = MockHost::connect(server.local_addr().port()).await;
    uxp.handshake_as(server.local_addr().port(), server.token(), "uxp")
        .await;
    wait_components(&server, &[BridgeComponent::Cep, BridgeComponent::Uxp]).await;
    server.set_uxp_dev_routing(true);
    let track = TrackRef {
        kind: TrackKind::Video,
        index: 0,
    };
    let request = UxpCutBatchRequest {
        request_id: "plan-uxp".to_string(),
        batch_index: 0,
        batch_count: 1,
        sequence_id: "seq-1".to_string(),
        sequence_name: "Podcast episode 12".to_string(),
        expected_before: vec![TrackExpectation {
            track,
            clip_count: 1,
            first_start: Some(Tick(0)),
            last_end: Some(Tick(25)),
        }],
        last_batch: true,
        transaction: UxpCutTransaction::SetEnd {
            track,
            items: vec![UxpSetEndItem {
                clip_start: Tick(0),
                end: Tick(25),
            }],
        },
    };
    let response = BatchReport {
        request_id: "plan-uxp".to_string(),
        batch_index: 0,
        applied: 1,
        counts: BatchCounts {
            trimmed: 1,
            ..BatchCounts::default()
        },
        elapsed_ms: 4,
        transitions: Vec::new(),
    };
    let (sent, response_envelope) = exchange(
        &server,
        &mut uxp,
        UXP_CUT_BATCH,
        json!(request),
        json!(response),
    )
    .await;
    assert_eq!(sent.message_type, UXP_CUT_BATCH);
    assert_eq!(sent.payload["transaction"]["phase"], "setEnd");
    assert_eq!(sent.payload["transaction"]["items"][0]["end"], "25");
    assert!(
        cep.recv_timeout().await.is_none(),
        "CEP must not see UXP cut batches"
    );
    let decoded: BatchReport = decode(&response_envelope);
    assert_eq!(decoded.counts.trimmed, 1);
    assert!(core_host::MESSAGE_TYPES.contains(&UXP_CUT_BATCH));
}

#[tokio::test(flavor = "multi_thread")]
async fn default_switch_off_routes_every_premiere_operation_to_cep_and_parks_uxp_cut() {
    let (_dir, server) = start().await;
    let mut cep = MockHost::connect(server.local_addr().port()).await;
    cep.handshake_as(server.local_addr().port(), server.token(), "cep")
        .await;
    wait_components(&server, &[BridgeComponent::Cep]).await;
    let mut uxp = MockHost::connect(server.local_addr().port()).await;
    uxp.handshake_as(server.local_addr().port(), server.token(), "uxp")
        .await;
    wait_components(&server, &[BridgeComponent::Cep, BridgeComponent::Uxp]).await;

    // Shared read routes to CEP even though UXP is connected.
    let clips_payload = ClipsReadResponse {
        request_id: "stable-read".to_string(),
        batch_index: 0,
        clips: Vec::new(),
        markers: Vec::new(),
        transitions: Vec::new(),
        applied: 0,
        counts: BatchCounts::default(),
        elapsed_ms: 4,
    };
    let (request, response) = exchange(
        &server,
        &mut cep,
        CLIPS_READ,
        json!({
            "requestId": "stable-read",
            "batchIndex": 0,
            "sequenceId": "seq-1",
            "sequenceName": "Podcast episode 12",
            "tracks": []
        }),
        serde_json::to_value(&clips_payload).expect("clips response"),
    )
    .await;
    assert_eq!(request.message_type, CLIPS_READ);
    assert_eq!(decode::<ClipsReadResponse>(&response).applied, 0);
    assert!(uxp.recv_timeout().await.is_none());

    // Markers apply routes to CEP.
    let markers_payload = BatchReport {
        request_id: "stable-markers".to_string(),
        batch_index: 0,
        applied: 1,
        counts: BatchCounts::default(),
        elapsed_ms: 2,
        transitions: Vec::new(),
    };
    let (request, response) = exchange(
        &server,
        &mut cep,
        MARKERS_APPLY,
        json!({
            "requestId": "stable-markers",
            "batchIndex": 0,
            "sequenceId": "seq-1",
            "sequenceName": "Podcast episode 12",
            "moves": [],
            "deletes": [],
            "adds": [],
            "lastBatch": true
        }),
        serde_json::to_value(&markers_payload).expect("markers response"),
    )
    .await;
    assert_eq!(request.message_type, MARKERS_APPLY);
    assert_eq!(decode::<BatchReport>(&response).applied, 1);
    assert!(uxp.recv_timeout().await.is_none());

    // Restore batch routes to the stable CEP executor.
    let restore_payload = BatchReport {
        request_id: "stable-restore".to_string(),
        batch_index: 0,
        applied: 1,
        counts: BatchCounts {
            cloned: 1,
            ..BatchCounts::default()
        },
        elapsed_ms: 7,
        transitions: Vec::new(),
    };
    let restore_request = RestoreBatchRequest {
        request_id: "stable-restore".to_string(),
        batch_index: 0,
        batch_count: 1,
        sequence_id: "seq-1".to_string(),
        working_name: "Podcast episode 12".to_string(),
        backup_name: "Podcast episode 12 backup".to_string(),
        tracks: vec![TrackRef {
            kind: TrackKind::Video,
            index: 0,
        }],
        locked: Vec::new(),
        last_batch: true,
    };
    let (request, response) = exchange(
        &server,
        &mut cep,
        RESTORE_BATCH,
        json!(restore_request),
        serde_json::to_value(&restore_payload).expect("restore response"),
    )
    .await;
    assert_eq!(request.message_type, RESTORE_BATCH);
    assert_eq!(decode::<BatchReport>(&response).counts.cloned, 1);
    assert!(uxp.recv_timeout().await.is_none());

    // The parked UXP cut is refused with a structured code and never reaches UXP.
    let track = TrackRef {
        kind: TrackKind::Video,
        index: 0,
    };
    let cut_request = UxpCutBatchRequest {
        request_id: "parked".to_string(),
        batch_index: 0,
        batch_count: 1,
        sequence_id: "seq-1".to_string(),
        sequence_name: "Podcast episode 12".to_string(),
        expected_before: vec![TrackExpectation {
            track,
            clip_count: 1,
            first_start: Some(Tick(0)),
            last_end: Some(Tick(25)),
        }],
        last_batch: true,
        transaction: UxpCutTransaction::SetEnd {
            track,
            items: vec![UxpSetEndItem {
                clip_start: Tick(0),
                end: Tick(25),
            }],
        },
    };
    let error = server
        .call::<BatchReport>(UXP_CUT_BATCH, json!(cut_request))
        .await
        .expect_err("parked UXP cut must be refused");
    assert!(
        matches!(&error, core_host::Error::Host { code, .. } if code == "uxp_parked"),
        "unexpected error: {error:?}"
    );
    assert!(uxp.recv_timeout().await.is_none());
    assert!(cep.recv_timeout().await.is_none());
}
