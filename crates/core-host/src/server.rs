//! The loopback WebSocket bridge server.
//!
//! The app listens on `127.0.0.1` on a random free port and writes
//! `{port, token}` to a per-user file. A Premiere session has at most one CEP
//! client and one UXP client; each authenticates with the token in `hello`.
//! Protocol 1.0 clients omit `component` and are treated as one legacy CEP
//! client. Requests are routed to the component that owns the operation, and
//! every request has a timeout.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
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
    BridgeComponent, Envelope, ErrorPayload, Hello, HelloInfo, CLIPS_READ, ERROR, HELLO,
    MARKERS_APPLY, PROTOCOL_MAJOR, PROTOCOL_VERSION, RESTORE_BATCH, UXP_CUT_BATCH,
};
use crate::security::{constant_time_eq, generate_token};

/// How long the app waits for a host response by default.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);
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

struct Pending {
    component: BridgeComponent,
    sender: oneshot::Sender<Envelope>,
}

struct Inner {
    next_id: AtomicU64,
    clients: Mutex<HashMap<BridgeComponent, Client>>,
    connected: Mutex<HashMap<BridgeComponent, HelloInfo>>,
    pending: Mutex<HashMap<String, Pending>>,
    events: broadcast::Sender<Envelope>,
    shutdown: Notify,
    request_timeout: StdMutex<Duration>,
    rejected_unauthorized: AtomicU64,
    rejected_unauthorized_cep: AtomicU64,
    rejected_unauthorized_uxp: AtomicU64,
    uxp_dev_routing: std::sync::atomic::AtomicBool,
}

/// A running bridge server.
pub struct BridgeServer {
    address: SocketAddr,
    token: String,
    token_path: PathBuf,
    inner: Arc<Inner>,
    accept_task: JoinHandle<()>,
}

fn component_label(component: BridgeComponent) -> &'static str {
    match component {
        BridgeComponent::Cep => "CEP",
        BridgeComponent::Uxp => "UXP",
    }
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
            clients: Mutex::new(HashMap::new()),
            connected: Mutex::new(HashMap::new()),
            pending: Mutex::new(HashMap::new()),
            events: broadcast::channel(EVENT_BUFFER).0,
            shutdown: Notify::new(),
            request_timeout: StdMutex::new(REQUEST_TIMEOUT),
            rejected_unauthorized: AtomicU64::new(0),
            rejected_unauthorized_cep: AtomicU64::new(0),
            rejected_unauthorized_uxp: AtomicU64::new(0),
            uxp_dev_routing: std::sync::atomic::AtomicBool::new(
                crate::dev_switch::uxp_dev_enabled(),
            ),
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

    /// Override the default request timeout (tests and the run orchestrator).
    pub fn set_request_timeout(&self, timeout: Duration) {
        if let Ok(mut guard) = self.inner.request_timeout.lock() {
            *guard = timeout;
        }
    }

    /// Current request timeout.
    pub fn request_timeout(&self) -> Duration {
        self.inner
            .request_timeout
            .lock()
            .map(|guard| *guard)
            .unwrap_or(REQUEST_TIMEOUT)
    }

    /// True while at least one authenticated host bridge client is connected.
    pub async fn is_connected(&self) -> bool {
        !self.inner.clients.lock().await.is_empty()
    }

    /// Connected bridge components.
    pub async fn connected_components(&self) -> Vec<BridgeComponent> {
        let clients = self.inner.clients.lock().await;
        let mut components: Vec<BridgeComponent> = clients.keys().copied().collect();
        components.sort_by_key(|component| match component {
            BridgeComponent::Cep => 0,
            BridgeComponent::Uxp => 1,
        });
        components
    }

    /// True when the given component is connected.
    pub async fn is_component_connected(&self, component: BridgeComponent) -> bool {
        self.inner.clients.lock().await.contains_key(&component)
    }

    /// Identity the host reported at handshake time (CEP preferred, then UXP).
    pub async fn connected_host(&self) -> Option<HelloInfo> {
        let connected = self.inner.connected.lock().await;
        connected
            .get(&BridgeComponent::Cep)
            .or_else(|| connected.get(&BridgeComponent::Uxp))
            .cloned()
    }

    /// Identity reported by one connected component.
    pub async fn connected_info(&self, component: BridgeComponent) -> Option<HelloInfo> {
        self.inner.connected.lock().await.get(&component).cloned()
    }

    /// Capability report from the connected session (CEP preferred, then UXP).
    pub async fn connected_capabilities(&self) -> Option<crate::protocol::HostCapabilities> {
        self.connected_host()
            .await
            .and_then(|info| info.capabilities)
    }

    /// Number of real handshakes refused because the token was wrong.
    pub fn rejected_unauthorized(&self) -> u64 {
        self.inner.rejected_unauthorized.load(Ordering::Relaxed)
    }

    /// Number of wrong-token handshakes refused for one component.
    pub fn rejected_unauthorized_for(&self, component: BridgeComponent) -> u64 {
        match component {
            BridgeComponent::Cep => self.inner.rejected_unauthorized_cep.load(Ordering::Relaxed),
            BridgeComponent::Uxp => self.inner.rejected_unauthorized_uxp.load(Ordering::Relaxed),
        }
    }

    /// Close every connected bridge client (used to exercise reconnect and
    /// wrong-token refusal with the real host clients).
    pub async fn disconnect_clients(&self) {
        let drained: Vec<Client> = {
            let mut clients = self.inner.clients.lock().await;
            clients.drain().map(|(_, client)| client).collect()
        };
        for client in drained {
            let _ = client.outbound.send(WsMessage::Close(None));
        }
        self.inner.connected.lock().await.clear();
        self.inner.pending.lock().await.clear();
    }

    /// Subscribe to one-way progress and error events.
    pub fn events(&self) -> broadcast::Receiver<Envelope> {
        self.inner.events.subscribe()
    }

    /// Enable or disable the dev-only UXP routing switch (tests and dev tools).
    ///
    /// Only compiled with the `uxp-dev` feature; release builds always route
    /// every host operation to CEP.
    #[cfg(feature = "uxp-dev")]
    pub fn set_uxp_dev_routing(&self, enabled: bool) {
        self.inner.uxp_dev_routing.store(enabled, Ordering::Relaxed);
    }

    async fn route_component(&self, message_type: &str) -> Result<BridgeComponent> {
        let dev_routing =
            cfg!(feature = "uxp-dev") && self.inner.uxp_dev_routing.load(Ordering::Relaxed);
        match message_type {
            UXP_CUT_BATCH => {
                if dev_routing {
                    Ok(BridgeComponent::Uxp)
                } else {
                    Err(Error::Host {
                        code: "uxp_parked".to_string(),
                        message: "the UXP cut is parked in this build".to_string(),
                    })
                }
            }
            RESTORE_BATCH | MARKERS_APPLY | CLIPS_READ => {
                if !dev_routing {
                    return Ok(BridgeComponent::Cep);
                }
                let clients = self.inner.clients.lock().await;
                if clients.contains_key(&BridgeComponent::Uxp) {
                    Ok(BridgeComponent::Uxp)
                } else {
                    Ok(BridgeComponent::Cep)
                }
            }
            _ => Ok(BridgeComponent::Cep),
        }
    }

    /// Send a request on the component that owns the message type.
    ///
    /// Release builds and the default (switch off) dev build route every
    /// Premiere operation to the stable CEP executor.
    pub async fn request(&self, message_type: &str, payload: Value) -> Result<Envelope> {
        let component = self.route_component(message_type).await?;
        self.request_to(component, message_type, payload).await
    }

    /// Send a request to one specific component.
    pub async fn request_to(
        &self,
        component: BridgeComponent,
        message_type: &str,
        payload: Value,
    ) -> Result<Envelope> {
        let timeout = self.request_timeout();
        self.request_to_with_timeout(component, message_type, payload, timeout)
            .await
    }

    async fn request_to_with_timeout(
        &self,
        component: BridgeComponent,
        message_type: &str,
        payload: Value,
        timeout: Duration,
    ) -> Result<Envelope> {
        let (client_id, outbound) = {
            let clients = self.inner.clients.lock().await;
            let client = clients.get(&component).ok_or(Error::NotConnected)?;
            (client.id, client.outbound.clone())
        };
        let id = format!("app-{}", self.inner.next_id.fetch_add(1, Ordering::Relaxed));
        let envelope = Envelope::request(id.clone(), message_type, payload);
        let text = serde_json::to_string(&envelope)?;
        let (sender, receiver) = oneshot::channel();
        self.inner
            .pending
            .lock()
            .await
            .insert(id.clone(), Pending { component, sender });
        if outbound.send(WsMessage::Text(text.into())).is_err() {
            self.inner.pending.lock().await.remove(&id);
            return Err(Error::Closed);
        }
        let response = match tokio::time::timeout(timeout, receiver).await {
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
            .clients
            .lock()
            .await
            .get(&component)
            .is_some_and(|client| client.id == client_id)
        {
            return Err(Error::Closed);
        }
        Ok(response)
    }

    /// Send a typed request on the owning component and decode its payload.
    pub async fn call<T: DeserializeOwned>(&self, message_type: &str, payload: Value) -> Result<T> {
        let response = self.request(message_type, payload).await?;
        response
            .decode()
            .map_err(|error| Error::Protocol(error.message))
    }

    /// Send a typed request with an explicit per-request timeout.
    ///
    /// The server-wide timeout is left unchanged, so a short preflight probe
    /// can detect a modal dialog without shortening the deadline for later
    /// long-running cut batches.
    pub async fn call_with_timeout<T: DeserializeOwned>(
        &self,
        message_type: &str,
        payload: Value,
        timeout: Duration,
    ) -> Result<T> {
        let component = self.route_component(message_type).await?;
        let response = self
            .request_to_with_timeout(component, message_type, payload, timeout)
            .await?;
        response
            .decode()
            .map_err(|error| Error::Protocol(error.message))
    }

    /// Send a typed request to one specific component.
    pub async fn call_to<T: DeserializeOwned>(
        &self,
        component: BridgeComponent,
        message_type: &str,
        payload: Value,
    ) -> Result<T> {
        let response = self.request_to(component, message_type, payload).await?;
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

fn role_from_hello(envelope: &Envelope) -> std::result::Result<BridgeComponent, (String, String)> {
    match envelope.payload.get("component") {
        Some(Value::String(text)) => match text.as_str() {
            "cep" => Ok(BridgeComponent::Cep),
            "uxp" => Ok(BridgeComponent::Uxp),
            other => Err((
                "invalid_component".to_string(),
                format!("hello component {other:?} must be \"cep\" or \"uxp\""),
            )),
        },
        Some(_) => Err((
            "invalid_component".to_string(),
            "hello component must be \"cep\" or \"uxp\"".to_string(),
        )),
        None => {
            if envelope.protocol_version == "1.0" {
                Ok(BridgeComponent::Cep)
            } else {
                Err((
                    "invalid_component".to_string(),
                    "hello must carry component \"cep\" or \"uxp\"".to_string(),
                ))
            }
        }
    }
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
    // Check the token directly from the envelope before decoding the typed
    // hello so a wrong token is always unauthorized, even with a bad payload.
    let token_matches = envelope
        .payload
        .get("token")
        .and_then(Value::as_str)
        .map(|presented| constant_time_eq(presented, token))
        .unwrap_or_else(|| constant_time_eq("", token));
    if !token_matches {
        inner.rejected_unauthorized.fetch_add(1, Ordering::Relaxed);
        match envelope.payload.get("component").and_then(Value::as_str) {
            Some("cep") => {
                inner
                    .rejected_unauthorized_cep
                    .fetch_add(1, Ordering::Relaxed);
            }
            Some("uxp") => {
                inner
                    .rejected_unauthorized_uxp
                    .fetch_add(1, Ordering::Relaxed);
            }
            _ => {}
        }
        send_error_and_close(
            socket,
            Envelope::error(id, "unauthorized", "the session token is missing or wrong"),
        )
        .await;
        return Ok(());
    }
    let component = match role_from_hello(&envelope) {
        Ok(component) => component,
        Err((code, message)) => {
            send_error_and_close(socket, Envelope::error(id, &code, &message)).await;
            return Ok(());
        }
    };
    let hello: Hello = match envelope.decode() {
        Ok(hello) => hello,
        Err(error) => {
            send_error_and_close(socket, Envelope::error(id, &error.code, &error.message)).await;
            return Ok(());
        }
    };

    let mut clients = inner.clients.lock().await;
    if clients.contains_key(&component) {
        drop(clients);
        send_error_and_close(
            socket,
            Envelope::error(
                id,
                "busy",
                &format!(
                    "another {} bridge client is already connected",
                    component_label(component)
                ),
            ),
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

    clients.insert(
        component,
        Client {
            id: client_id,
            outbound,
        },
    );
    inner.connected.lock().await.insert(component, hello_info);
    drop(clients);

    let result = loop_reading(&inner, &mut source, client_id, component).await;

    {
        let mut clients = inner.clients.lock().await;
        if clients
            .get(&component)
            .is_some_and(|client| client.id == client_id)
        {
            clients.remove(&component);
            inner.connected.lock().await.remove(&component);
            inner
                .pending
                .lock()
                .await
                .retain(|_, pending| pending.component != component);
        }
    }
    writer.abort();
    result
}

async fn loop_reading(
    inner: &Arc<Inner>,
    source: &mut futures_util::stream::SplitStream<WebSocketStream<TcpStream>>,
    _client_id: u64,
    component: BridgeComponent,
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
                        let mut pending_map = inner.pending.lock().await;
                        let matches = pending_map
                            .get(&id)
                            .is_some_and(|pending| pending.component == component);
                        if matches {
                            if let Some(pending) = pending_map.remove(&id) {
                                drop(pending_map);
                                let _ = pending.sender.send(envelope);
                                continue;
                            }
                        }
                    }
                } else if let Some(id) = &envelope.id {
                    let mut pending = inner.pending.lock().await;
                    if let Some(existing) = pending.get(id) {
                        if existing.component == component {
                            let pending = pending.remove(id).expect("pending entry exists");
                            let _ = pending.sender.send(envelope);
                            continue;
                        }
                        drop(pending);
                        let error = Envelope::error(
                            Some(id.clone()),
                            "wrong_component",
                            "this request belongs to the other bridge component",
                        );
                        if let Ok(text) = serde_json::to_string(&error) {
                            if let Some(client) = inner.clients.lock().await.get(&component) {
                                let _ = client.outbound.send(WsMessage::Text(text.into()));
                            }
                        }
                        continue;
                    }
                    drop(pending);
                    let error = Envelope::error(
                        Some(id.clone()),
                        "unsupported_request",
                        "the app does not accept requests from the host",
                    );
                    if let Ok(text) = serde_json::to_string(&error) {
                        if let Some(client) = inner.clients.lock().await.get(&component) {
                            let _ = client.outbound.send(WsMessage::Text(text.into()));
                        }
                    }
                    continue;
                }
                let _ = inner.events.send(envelope);
            }
            WsMessage::Close(_) => break,
            WsMessage::Ping(payload) => {
                if let Some(client) = inner.clients.lock().await.get(&component) {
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
