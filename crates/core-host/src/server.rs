//! The loopback WebSocket bridge server.
//!
//! The app listens on `127.0.0.1` on a random free port and writes
//! `{port, token}` to a per-user file. The host-side bridge is the only client:
//! it authenticates with the token in a `hello` message, then answers app
//! requests and sends progress events. One client is accepted at a time; a
//! second connection receives `busy` and is closed.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{broadcast, mpsc, oneshot, Mutex, Notify};
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::Message as WsMessage;
use tokio_tungstenite::{accept_async_with_config, WebSocketStream};

use crate::error::{Error, Result};
use crate::protocol::{
    Envelope, ErrorPayload, Hello, HelloInfo, ERROR, HELLO, PROTOCOL_MAJOR, PROTOCOL_VERSION,
};
use crate::security::{constant_time_eq, generate_token};

/// How long the app waits for a host response.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// How long a new connection has to send its `hello`.
pub const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);
/// Maximum accepted WebSocket message size.
pub const MAX_MESSAGE_BYTES: usize = 64 * 1024 * 1024;

const EVENT_BUFFER: usize = 64;
static BRIDGE_TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(1);

struct Client {
    id: u64,
    outbound: mpsc::UnboundedSender<WsMessage>,
}

struct Inner {
    next_id: AtomicU64,
    client: Mutex<Option<Client>>,
    connected_host: Mutex<Option<HelloInfo>>,
    pending: Mutex<HashMap<String, oneshot::Sender<Envelope>>>,
    events: broadcast::Sender<Envelope>,
    shutdown: Notify,
}

/// A running bridge server.
pub struct BridgeServer {
    address: SocketAddr,
    token: String,
    token_path: PathBuf,
    inner: Arc<Inner>,
    accept_task: JoinHandle<()>,
}

impl BridgeServer {
    /// Bind to a random loopback port and write the bridge file.
    ///
    /// The parent folder is created when missing. The file is written with
    /// user-only permissions on Unix.
    pub async fn start(token_path: impl AsRef<Path>) -> Result<Self> {
        let token_path = token_path.as_ref().to_path_buf();
        let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
        let address = listener.local_addr()?;
        let token = generate_token().map_err(Error::Hosts)?;
        write_bridge_file(&token_path, address.port(), &token)?;

        let inner = Arc::new(Inner {
            next_id: AtomicU64::new(1),
            client: Mutex::new(None),
            connected_host: Mutex::new(None),
            pending: Mutex::new(HashMap::new()),
            events: broadcast::channel(EVENT_BUFFER).0,
            shutdown: Notify::new(),
        });

        let accept_inner = Arc::clone(&inner);
        let accept_token = token.clone();
        let accept_task = tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = accept_inner.shutdown.notified() => break,
                    accepted = listener.accept() => {
                        let Ok((stream, _)) = accepted else {
                            break;
                        };
                        let connection_inner = Arc::clone(&accept_inner);
                        let connection_token = accept_token.clone();
                        tokio::spawn(async move {
                            if let Err(error) =
                                handle_connection(connection_inner, stream, &connection_token).await
                            {
                                let _ = error;
                            }
                        });
                    }
                }
            }
        });

        Ok(Self {
            address,
            token,
            token_path,
            inner,
            accept_task,
        })
    }

    /// Bound address.
    pub fn local_addr(&self) -> SocketAddr {
        self.address
    }

    /// Session token; only for the app and its tests.
    pub fn token(&self) -> &str {
        &self.token
    }

    /// Path of the per-user bridge file.
    pub fn token_path(&self) -> &Path {
        &self.token_path
    }

    /// True while an authenticated host bridge is connected.
    pub async fn is_connected(&self) -> bool {
        self.inner.client.lock().await.is_some()
    }

    /// Identity the host reported at handshake time.
    pub async fn connected_host(&self) -> Option<HelloInfo> {
        self.inner.connected_host.lock().await.clone()
    }

    /// Subscribe to one-way progress and error events.
    pub fn events(&self) -> broadcast::Receiver<Envelope> {
        self.inner.events.subscribe()
    }

    /// Send a request and return the raw response envelope.
    pub async fn request(&self, message_type: &str, payload: Value) -> Result<Envelope> {
        let (client_id, outbound) = {
            let client = self.inner.client.lock().await;
            let client = client.as_ref().ok_or(Error::NotConnected)?;
            (client.id, client.outbound.clone())
        };
        let id = format!("app-{}", self.inner.next_id.fetch_add(1, Ordering::Relaxed));
        let envelope = Envelope::request(id.clone(), message_type, payload);
        let text = serde_json::to_string(&envelope)?;
        let (sender, receiver) = oneshot::channel();
        self.inner.pending.lock().await.insert(id.clone(), sender);
        if outbound.send(WsMessage::Text(text.into())).is_err() {
            self.inner.pending.lock().await.remove(&id);
            return Err(Error::Closed);
        }
        let response = match tokio::time::timeout(REQUEST_TIMEOUT, receiver).await {
            Ok(Ok(response)) => response,
            Ok(Err(_)) => {
                self.inner.pending.lock().await.remove(&id);
                return Err(Error::Closed);
            }
            Err(_) => {
                self.inner.pending.lock().await.remove(&id);
                return Err(Error::Timeout);
            }
        };
        if response.message_type == ERROR {
            let error: ErrorPayload = response.decode()?;
            return Err(Error::Host {
                code: error.code,
                message: error.message,
            });
        }
        // A response must come back on the connection that is still current.
        if !self
            .inner
            .client
            .lock()
            .await
            .as_ref()
            .is_some_and(|client| client.id == client_id)
        {
            return Err(Error::Closed);
        }
        Ok(response)
    }

    /// Send a typed request and decode its typed payload.
    pub async fn call<T: DeserializeOwned>(&self, message_type: &str, payload: Value) -> Result<T> {
        let response = self.request(message_type, payload).await?;
        response
            .decode()
            .map_err(|error| Error::Protocol(error.message))
    }
}

impl Drop for BridgeServer {
    fn drop(&mut self) {
        self.inner.shutdown.notify_waiters();
        self.accept_task.abort();
        let _ = std::fs::remove_file(&self.token_path);
    }
}

fn write_bridge_file(path: &Path, port: u16, token: &str) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let document = serde_json::json!({ "port": port, "token": token });
    let bytes = serde_json::to_vec_pretty(&document)?;
    let mut last_collision = None;
    for attempt in 0..32_u32 {
        let mut name = path.as_os_str().to_os_string();
        name.push(format!(
            ".tmp-{}-{}-{attempt}",
            std::process::id(),
            BRIDGE_TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        let temporary = PathBuf::from(name);
        let mut file = match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
        {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                last_collision = Some(error);
                continue;
            }
            Err(error) => return Err(error.into()),
        };
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if let Err(error) = file.set_permissions(std::fs::Permissions::from_mode(0o600)) {
                drop(file);
                let _ = std::fs::remove_file(&temporary);
                return Err(error.into());
            }
        }
        use std::io::Write;
        let written = file.write_all(&bytes).and_then(|_| file.sync_all());
        drop(file);
        if let Err(error) = written {
            let _ = std::fs::remove_file(&temporary);
            return Err(error.into());
        }
        return match std::fs::rename(&temporary, path) {
            Ok(()) => Ok(()),
            Err(error) => {
                let _ = std::fs::remove_file(&temporary);
                Err(error.into())
            }
        };
    }
    Err(last_collision
        .unwrap_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                "no unique bridge temporary file name",
            )
        })
        .into())
}

async fn send_error_and_close(mut socket: WebSocketStream<TcpStream>, envelope: Envelope) {
    let _ = socket
        .send(WsMessage::Text(
            serde_json::to_string(&envelope).unwrap_or_default().into(),
        ))
        .await;
    let _ = socket.close(None).await;
}

async fn handle_connection(inner: Arc<Inner>, stream: TcpStream, token: &str) -> Result<()> {
    let config = WebSocketConfig::default()
        .max_message_size(Some(MAX_MESSAGE_BYTES))
        .max_frame_size(Some(MAX_MESSAGE_BYTES));
    let mut socket = accept_async_with_config(stream, Some(config)).await?;

    let first = tokio::time::timeout(HANDSHAKE_TIMEOUT, socket.next())
        .await
        .map_err(|_| Error::Timeout)?;
    let Some(first) = first else {
        return Ok(());
    };
    let first = match first {
        Ok(WsMessage::Text(text)) => text,
        Ok(WsMessage::Close(_)) | Err(_) => return Ok(()),
        Ok(_) => {
            send_error_and_close(
                socket,
                Envelope::error(
                    None,
                    "malformed_json",
                    "the first message must be JSON text",
                ),
            )
            .await;
            return Ok(());
        }
    };
    let envelope: Envelope = match serde_json::from_str(&first) {
        Ok(envelope) => envelope,
        Err(error) => {
            send_error_and_close(
                socket,
                Envelope::error(
                    None,
                    "malformed_json",
                    &format!("the first message is not a protocol envelope: {error}"),
                ),
            )
            .await;
            return Ok(());
        }
    };
    let id = envelope.id.clone();
    if let Err(version_error) = envelope.check_version() {
        send_error_and_close(
            socket,
            Envelope::error(id, &version_error.code, &version_error.message),
        )
        .await;
        return Ok(());
    }
    if envelope.message_type != HELLO {
        send_error_and_close(
            socket,
            Envelope::error(
                id,
                "authentication_required",
                "the first message must be hello",
            ),
        )
        .await;
        return Ok(());
    }
    let hello: Hello = match envelope.decode() {
        Ok(hello) => hello,
        Err(error) => {
            send_error_and_close(socket, Envelope::error(id, &error.code, &error.message)).await;
            return Ok(());
        }
    };
    if !constant_time_eq(&hello.token, token) {
        send_error_and_close(
            socket,
            Envelope::error(id, "unauthorized", "the session token is missing or wrong"),
        )
        .await;
        return Ok(());
    }

    let mut client_slot = inner.client.lock().await;
    if client_slot.is_some() {
        drop(client_slot);
        send_error_and_close(
            socket,
            Envelope::error(id, "busy", "another bridge client is already connected"),
        )
        .await;
        return Ok(());
    }

    let client_id = inner.next_id.fetch_add(1, Ordering::Relaxed);
    let hello_info = HelloInfo::from(&hello);
    let (outbound, mut outbound_rx) = mpsc::unbounded_channel::<WsMessage>();
    let (mut sink, mut source) = socket.split();
    let writer = tokio::spawn(async move {
        while let Some(message) = outbound_rx.recv().await {
            if sink.send(message).await.is_err() {
                break;
            }
        }
        let _ = sink.close().await;
    });

    *client_slot = Some(Client {
        id: client_id,
        outbound,
    });
    *inner.connected_host.lock().await = Some(hello_info);
    drop(client_slot);

    let result = loop_reading(&inner, &mut source, client_id).await;

    {
        let mut client_slot = inner.client.lock().await;
        if client_slot
            .as_ref()
            .is_some_and(|client| client.id == client_id)
        {
            *client_slot = None;
        }
    }
    *inner.connected_host.lock().await = None;
    inner.pending.lock().await.clear();
    writer.abort();
    result
}

async fn loop_reading(
    inner: &Arc<Inner>,
    source: &mut futures_util::stream::SplitStream<WebSocketStream<TcpStream>>,
    _client_id: u64,
) -> Result<()> {
    while let Some(message) = source.next().await {
        let message = message?;
        match message {
            WsMessage::Text(text) => {
                let envelope: Envelope = match serde_json::from_str(&text) {
                    Ok(envelope) => envelope,
                    Err(_) => continue,
                };
                if envelope.check_version().is_err() {
                    continue;
                }
                if envelope.message_type == ERROR {
                    if let Some(id) = envelope.id.clone() {
                        if let Some(pending) = inner.pending.lock().await.remove(&id) {
                            let _ = pending.send(envelope);
                            continue;
                        }
                    }
                } else if let Some(id) = &envelope.id {
                    if let Some(pending) = inner.pending.lock().await.remove(id) {
                        let _ = pending.send(envelope);
                        continue;
                    }
                    // A response we did not ask for is dropped. A request from
                    // the host is refused on the host connection.
                    let error = Envelope::error(
                        Some(id.clone()),
                        "unsupported_request",
                        "the app does not accept requests from the host",
                    );
                    if let Ok(text) = serde_json::to_string(&error) {
                        if let Some(client) = inner.client.lock().await.as_ref() {
                            let _ = client.outbound.send(WsMessage::Text(text.into()));
                        }
                    }
                    continue;
                }
                let _ = inner.events.send(envelope);
            }
            WsMessage::Close(_) => break,
            WsMessage::Ping(payload) => {
                // The split writer owns the sink, so a ping is answered by
                // enqueueing the pong through the client channel.
                if let Some(client) = inner.client.lock().await.as_ref() {
                    let _ = client.outbound.send(WsMessage::Pong(payload));
                }
            }
            WsMessage::Pong(_) | WsMessage::Binary(_) | WsMessage::Frame(_) => {}
        }
    }
    Ok(())
}

/// Version string supported by this build.
pub fn protocol_version() -> &'static str {
    PROTOCOL_VERSION
}

/// Major version supported by this build.
pub fn protocol_major() -> u32 {
    PROTOCOL_MAJOR
}
