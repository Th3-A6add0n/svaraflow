//! Executor parity contract tests (T5a2 M3.5).
//!
//! Runs the same read-back, markers and restore vectors against mock CEP and
//! UXP bridge components through the real bridge server, without Premiere, and
//! checks that both executors receive the same protocol requests and return
//! the same semantic responses. Also checks that the pure planner builds both
//! CEP and UXP cut batches for the same cut vector with one expected clip list.

mod support;

use core_host::{
    plan_cut, BatchCounts, BatchReport, BridgeComponent, BridgeServer, ClipInfo, ClipsReadRequest,
    ClipsReadResponse, CutPlanInput, MarkerDelete, MarkerInfo, MarkerMove, MarkersApplyRequest,
    RestoreBatchRequest, ScopeLimit, ScopeMode, Tick, TickRange, TrackConfig, TrackKind, TrackMode,
    TrackRef, CLIPS_READ, MARKERS_APPLY, RESTORE_BATCH,
};
use serde_json::{json, Value};
use support::MockHost;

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
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!(
        "components did not connect: {:?}",
        server.connected_components().await
    );
}

async fn exchange<T: serde::de::DeserializeOwned>(
    server: &BridgeServer,
    host: &mut MockHost,
    component: BridgeComponent,
    message_type: &str,
    payload: Value,
    response_payload: Value,
) -> (Value, T) {
    let request_future = server.call_to::<T>(component, message_type, payload);
    let host_future = async {
        let request = host.recv().await;
        assert_eq!(request.message_type, message_type);
        let id = request.id.clone().expect("request id");
        host.send(&core_host::Envelope::response(
            id,
            message_type,
            response_payload,
        ))
        .await;
        request.payload
    };
    let (response, sent_payload) = tokio::join!(request_future, host_future);
    (sent_payload, response.expect("response"))
}

#[tokio::test(flavor = "multi_thread")]
async fn read_markers_and_restore_vectors_match_on_cep_and_uxp_executors() {
    let (_dir, server) = start().await;
    let mut cep = MockHost::connect(server.local_addr().port()).await;
    let mut uxp = MockHost::connect(server.local_addr().port()).await;
    cep.handshake_as(server.local_addr().port(), server.token(), "cep")
        .await;
    uxp.handshake_as(server.local_addr().port(), server.token(), "uxp")
        .await;
    wait_components(&server, &[BridgeComponent::Cep, BridgeComponent::Uxp]).await;

    // Vector 1: read-back of one clip and one marker on one track.
    let read_request = ClipsReadRequest {
        request_id: "parity-read".to_string(),
        batch_index: 0,
        sequence_id: "seq-1".to_string(),
        sequence_name: "Podcast episode 12".to_string(),
        tracks: vec![TrackRef {
            kind: TrackKind::Audio,
            index: 0,
        }],
    };
    let read_response = ClipsReadResponse {
        request_id: "parity-read".to_string(),
        batch_index: 0,
        clips: vec![ClipInfo {
            track: TrackRef {
                kind: TrackKind::Audio,
                index: 0,
            },
            name: "take.wav".to_string(),
            start: Tick(1_000),
            end: Tick(2_000),
            in_point: Tick(0),
            out_point: Tick(1_000),
            speed: "1".to_string(),
            enabled: true,
            project_item: Some("take.wav".to_string()),
        }],
        markers: vec![MarkerInfo {
            name: "Intro".to_string(),
            comments: "start".to_string(),
            start: Tick(10),
        }],
        transitions: Vec::new(),
        applied: 1,
        counts: BatchCounts {
            read: 1,
            ..BatchCounts::default()
        },
        elapsed_ms: 4,
    };
    let (cep_sent, cep_read): (Value, ClipsReadResponse) = exchange(
        &server,
        &mut cep,
        BridgeComponent::Cep,
        CLIPS_READ,
        json!(read_request),
        json!(read_response),
    )
    .await;
    let (uxp_sent, uxp_read): (Value, ClipsReadResponse) = exchange(
        &server,
        &mut uxp,
        BridgeComponent::Uxp,
        CLIPS_READ,
        json!(read_request),
        json!(read_response),
    )
    .await;
    assert_eq!(cep_sent, uxp_sent, "read request payload differs");
    assert_eq!(cep_read, uxp_read, "read response differs");
    assert_eq!(cep_read.clips.len(), 1);

    // Vector 2: markers apply (move + delete + add).
    let markers_request = MarkersApplyRequest {
        request_id: "parity-markers".to_string(),
        batch_index: 0,
        sequence_id: "seq-1".to_string(),
        sequence_name: "Podcast episode 12".to_string(),
        moves: vec![MarkerMove {
            name: "Intro".to_string(),
            comments: "start".to_string(),
            from: Tick(10),
            to: Tick(20),
        }],
        deletes: vec![MarkerDelete {
            name: "Gone".to_string(),
            comments: "".to_string(),
            from: Tick(30),
        }],
        adds: vec![MarkerInfo {
            name: "New".to_string(),
            comments: "added".to_string(),
            start: Tick(40),
        }],
        last_batch: true,
    };
    let markers_response = BatchReport {
        request_id: "parity-markers".to_string(),
        batch_index: 0,
        applied: 3,
        counts: BatchCounts {
            markers_moved: 1,
            markers_deleted: 1,
            ..BatchCounts::default()
        },
        elapsed_ms: 5,
        transitions: Vec::new(),
    };
    let (cep_sent, cep_markers): (Value, BatchReport) = exchange(
        &server,
        &mut cep,
        BridgeComponent::Cep,
        MARKERS_APPLY,
        json!(markers_request),
        json!(markers_response),
    )
    .await;
    let (uxp_sent, uxp_markers): (Value, BatchReport) = exchange(
        &server,
        &mut uxp,
        BridgeComponent::Uxp,
        MARKERS_APPLY,
        json!(markers_request),
        json!(markers_response),
    )
    .await;
    assert_eq!(cep_sent, uxp_sent, "markers request payload differs");
    assert_eq!(cep_markers, uxp_markers, "markers response differs");
    assert_eq!(cep_markers.applied, 3);

    // Vector 3: restore batch (same request type and response on both).
    let restore_request = RestoreBatchRequest {
        request_id: "parity-restore".to_string(),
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
        request_id: "parity-restore".to_string(),
        batch_index: 0,
        applied: 1,
        counts: BatchCounts {
            cloned: 1,
            ..BatchCounts::default()
        },
        elapsed_ms: 7,
        transitions: Vec::new(),
    };
    let (cep_sent, cep_restore): (Value, BatchReport) = exchange(
        &server,
        &mut cep,
        BridgeComponent::Cep,
        RESTORE_BATCH,
        json!(restore_request),
        json!(restore_response),
    )
    .await;
    let (uxp_sent, uxp_restore): (Value, BatchReport) = exchange(
        &server,
        &mut uxp,
        BridgeComponent::Uxp,
        RESTORE_BATCH,
        json!(restore_request),
        json!(restore_response),
    )
    .await;
    assert_eq!(cep_sent, uxp_sent, "restore request payload differs");
    assert_eq!(cep_restore, uxp_restore, "restore response differs");
    assert_eq!(cep_restore.counts.cloned, 1);
}

#[test]
fn same_cut_vector_builds_cep_and_uxp_plans_with_one_expected_clip_list() {
    let tpf = 10_160_640_000_u64;
    let video = TrackRef {
        kind: TrackKind::Video,
        index: 0,
    };
    let audio = TrackRef {
        kind: TrackKind::Audio,
        index: 0,
    };
    let clips = vec![
        ClipInfo {
            track: video,
            name: "video.wav".to_string(),
            start: Tick(0),
            end: Tick(100 * tpf),
            in_point: Tick(0),
            out_point: Tick(100 * tpf),
            speed: "1".to_string(),
            enabled: true,
            project_item: Some("video.wav".to_string()),
        },
        ClipInfo {
            track: audio,
            name: "speech.wav".to_string(),
            start: Tick(0),
            end: Tick(100 * tpf),
            in_point: Tick(0),
            out_point: Tick(100 * tpf),
            speed: "1".to_string(),
            enabled: true,
            project_item: Some("speech.wav".to_string()),
        },
    ];
    let tracks = vec![
        TrackConfig {
            track: video,
            name: "V1".to_string(),
            locked: false,
            mode: TrackMode::Follow,
        },
        TrackConfig {
            track: audio,
            name: "A1".to_string(),
            locked: false,
            mode: TrackMode::Analyse,
        },
    ];
    let removals = vec![
        TickRange {
            start: Tick(20 * tpf),
            end: Tick(25 * tpf),
        },
        TickRange {
            start: Tick(60 * tpf),
            end: Tick(66 * tpf),
        },
    ];
    let plan = plan_cut(&CutPlanInput {
        sequence_id: "seq-1".to_string(),
        ticks_per_frame: tpf,
        clips: clips.clone(),
        tracks,
        transitions: Vec::new(),
        markers: Vec::new(),
        removals,
        scope: ScopeLimit {
            mode: ScopeMode::Entire,
            ranges: Vec::new(),
        },
        batch_range_limit: 25,
    })
    .expect("plan");
    assert!(!plan.batches.is_empty(), "CEP cut batches missing");
    assert!(!plan.uxp_batches.is_empty(), "UXP cut batches missing");
    assert_eq!(plan.ranges.len(), 2);
    // Both executors target the same planned expected clip list: each track
    // ends with three kept pieces (two removals split the two source clips).
    assert_eq!(plan.expected_clips.len(), 6);
    let video_pieces = plan
        .expected_clips
        .iter()
        .filter(|clip| clip.track == video)
        .count();
    let audio_pieces = plan
        .expected_clips
        .iter()
        .filter(|clip| clip.track == audio)
        .count();
    assert_eq!(video_pieces, 3);
    assert_eq!(audio_pieces, 3);
    // The CEP plan executes razors + removes + moves; the UXP plan executes
    // bounded clone/trim/move actions; both have per-batch expectations.
    assert!(plan
        .batches
        .iter()
        .all(|batch| !batch.operations.is_empty()));
    assert!(plan
        .uxp_batches
        .iter()
        .all(|batch| batch.action_count >= 1 && batch.action_count <= 100));
    assert!(plan
        .uxp_batches
        .iter()
        .all(|batch| !batch.expected_before.is_empty()));
}
