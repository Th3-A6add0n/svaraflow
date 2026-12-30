//! Shared mock host and fixtures for the bridge contract tests.

#![allow(dead_code)]

use core_host::{
    ApplyReport, AudioMap, AudioTrack, BackupInfo, BridgeComponent, CaptionChunk, CaptionPlan,
    CaptionWord, ClipSpec, Envelope, Hello, HelloInfo, Range, ScopeMode, ScopeSelection,
    SequenceInfo, HELLO,
};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message as WsMessage;
use tokio_tungstenite::{connect_async, MaybeTlsStream, WebSocketStream};

pub type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

pub struct MockHost {
    socket: Socket,
}

impl MockHost {
    pub async fn connect(port: u16) -> Self {
        let url = format!("ws://127.0.0.1:{port}");
        let (socket, _) = connect_async(url).await.expect("connect mock host");
        Self { socket }
    }

    pub async fn send(&mut self, envelope: &Envelope) {
        let text = serde_json::to_string(envelope).expect("serialise");
        self.socket
            .send(WsMessage::Text(text.into()))
            .await
            .expect("send");
    }

    pub async fn send_raw(&mut self, text: &str) {
        self.socket
            .send(WsMessage::Text(text.to_string().into()))
            .await
            .expect("send raw");
    }

    pub async fn recv(&mut self) -> Envelope {
        loop {
            let message =
                tokio::time::timeout(std::time::Duration::from_secs(5), self.socket.next())
                    .await
                    .expect("host read timed out")
                    .expect("host socket closed")
                    .expect("host read failed");
            match message {
                WsMessage::Text(text) => {
                    return serde_json::from_str(&text).expect("server sent invalid JSON");
                }
                WsMessage::Close(_) => panic!("server closed the socket"),
                _ => {}
            }
        }
    }

    pub async fn recv_timeout(&mut self) -> Option<Envelope> {
        loop {
            let message =
                tokio::time::timeout(std::time::Duration::from_secs(2), self.socket.next())
                    .await
                    .ok()??
                    .ok()?;
            match message {
                WsMessage::Text(text) => {
                    return serde_json::from_str(&text).ok();
                }
                WsMessage::Close(_) => return None,
                _ => {}
            }
        }
    }

    pub async fn handshake(&mut self, port: u16, token: &str) -> HelloInfo {
        self.handshake_as(port, token, "cep").await
    }

    pub async fn handshake_as(&mut self, port: u16, token: &str, component: &str) -> HelloInfo {
        self.send(&Envelope::request(
            format!("hello-{component}"),
            HELLO,
            json!({
                "token": token,
                "host": "Mock Premiere",
                "hostVersion": "26.5.2",
                "bridgeVersion": "0.1.0",
                "component": component
            }),
        ))
        .await;
        let info = HelloInfo {
            host: "Mock Premiere".to_string(),
            host_version: "26.5.2".to_string(),
            bridge_version: "0.1.0".to_string(),
            capabilities: None,
        };
        let _ = port;
        info
    }

    pub async fn sorry(&mut self, request: &Envelope, code: &str, message: &str) {
        let id = request.id.clone().expect("request id");
        self.send(&Envelope::error(Some(id), code, message)).await;
    }
}

pub fn hello(token: &str) -> Hello {
    Hello {
        token: token.to_string(),
        host: "Mock Premiere".to_string(),
        host_version: "26.5.2".to_string(),
        bridge_version: "0.1.0".to_string(),
        component: Some(BridgeComponent::Cep),
        capabilities: None,
    }
}

pub fn sequence() -> SequenceInfo {
    SequenceInfo {
        id: "seq-1".to_string(),
        name: "Podcast episode 12".to_string(),
        fps: 25.0,
        width: 1920,
        height: 1080,
        tracks: vec![
            AudioTrack {
                id: "A1".to_string(),
                name: "Dialogue".to_string(),
                locked: false,
                muted: false,
                kind: None,
            },
            AudioTrack {
                id: "A2".to_string(),
                name: "Music".to_string(),
                locked: true,
                muted: false,
                kind: None,
            },
        ],
        video_tracks: Vec::new(),
        ticks_per_frame: Some(core_host::Tick(10_160_640_000)),
    }
}

pub fn scope(mode: ScopeMode) -> ScopeSelection {
    ScopeSelection {
        mode,
        ranges: vec![Range {
            start_ms: 1_000,
            end_ms: 9_000,
        }],
        tick_ranges: Vec::new(),
        track_ids: vec!["A1".to_string()],
        selected_clip_ids: Vec::new(),
    }
}

pub fn audio_map() -> AudioMap {
    AudioMap {
        duration_ms: 8_000,
        clips: vec![ClipSpec {
            id: "clip-1".to_string(),
            path: format!("C:{}media{}take.wav", '\\', '\\'),
            src_in_ms: 500,
            src_out_ms: 8_500,
            timeline_start_ms: 1_000,
            speed: 1.0,
            enabled: true,
            gain_db: 0.0,
            host_render: false,
        }],
    }
}

pub fn backup() -> BackupInfo {
    BackupInfo {
        backup_id: "backup-7".to_string(),
        backup_sequence_id: Some("backup-seq-7".to_string()),
        sequence_name: "Podcast episode 12".to_string(),
        sequence_bin_path: Some("root".to_string()),
        clone_ms: None,
        move_ms: None,
        save_ms: None,
        elapsed_ms: None,
    }
}

pub fn report(applied: u64) -> ApplyReport {
    ApplyReport {
        applied,
        elapsed_ms: 42,
    }
}

pub fn caption_plan(chunks: usize) -> CaptionPlan {
    CaptionPlan {
        sequence_id: "seq-1".to_string(),
        chunks: (0..chunks)
            .map(|index| CaptionChunk {
                id: format!("chunk-{index}"),
                words: vec![
                    CaptionWord {
                        text: "aaj".to_string(),
                        start_ms: index as u64 * 2_000,
                        end_ms: index as u64 * 2_000 + 400,
                    },
                    CaptionWord {
                        text: "hum".to_string(),
                        start_ms: index as u64 * 2_000 + 420,
                        end_ms: index as u64 * 2_000 + 800,
                    },
                ],
                lines: Some(vec![vec!["aaj hum".to_string()]]),
                start_ms: None,
                end_ms: None,
                style: json!({ "font": { "family": "Inter" } }),
            })
            .collect(),
    }
}

pub fn decode<T: serde::de::DeserializeOwned>(envelope: &Envelope) -> T {
    serde_json::from_value(envelope.payload.clone()).expect("payload type")
}

pub fn payload_has(envelope: &Envelope, key: &str) -> bool {
    envelope.payload.get(key).is_some()
}

pub fn value_has(value: &Value, key: &str) -> bool {
    value.get(key).is_some()
}
