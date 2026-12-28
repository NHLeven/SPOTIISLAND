use std::io;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use futures_util::{SinkExt, StreamExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{broadcast, mpsc, watch};
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tokio_tungstenite::tungstenite::http::StatusCode;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::tungstenite::protocol::{CloseFrame, WebSocketConfig};
use tokio_tungstenite::tungstenite::Message;

use crate::models::{LyricsPayload, PlayerState, DEFAULT_BRIDGE_PORT};
use crate::protocol::{
    parse_incoming, serialize_command, serialize_pong, BridgeCommand, IncomingMessage,
};

const MAX_MESSAGE_BYTES: usize = 2 * 1024 * 1024;
const EVENT_CHANNEL_CAPACITY: usize = 128;

/// Events emitted by [`SpicetifyBridgeServer`] to subscribers.
#[derive(Debug, Clone)]
pub enum BridgeEvent {
    ConnectionChanged(bool),
    HelloReceived {
        client: Option<String>,
        version: Option<String>,
    },
    StateReceived(PlayerState),
    LyricsReceived(LyricsPayload),
}

enum OutboundFrame {
    Text(String),
    Close(&'static str),
}

struct ServerInner {
    requested_port: u16,
    actual_port: AtomicU16,
    connected: AtomicBool,
    active_conn_id: AtomicU64,
    last_state_conn_id: AtomicU64,
    active_tx: Mutex<Option<mpsc::UnboundedSender<OutboundFrame>>>,
    events_tx: broadcast::Sender<BridgeEvent>,
    shutdown_tx: Mutex<Option<watch::Sender<bool>>>,
    accept_task: Mutex<Option<JoinHandle<()>>>,
}

/// Async loopback WebSocket server listening on `127.0.0.1:<port>` for
/// `spicetify-extension/spoti-island-bridge.js`.
#[derive(Clone)]
pub struct SpicetifyBridgeServer {
    inner: Arc<ServerInner>,
}

impl Default for SpicetifyBridgeServer {
    fn default() -> Self {
        Self::new(DEFAULT_BRIDGE_PORT)
    }
}

impl SpicetifyBridgeServer {
    pub fn new(port: u16) -> Self {
        let (events_tx, _) = broadcast::channel(EVENT_CHANNEL_CAPACITY);
        Self {
            inner: Arc::new(ServerInner {
                requested_port: port,
                actual_port: AtomicU16::new(port),
                connected: AtomicBool::new(false),
                active_conn_id: AtomicU64::new(0),
                last_state_conn_id: AtomicU64::new(0),
                active_tx: Mutex::new(None),
                events_tx,
                shutdown_tx: Mutex::new(None),
                accept_task: Mutex::new(None),
            }),
        }
    }

    /// Returns the actual bound TCP port (useful when started with port `0` in tests).
    pub fn actual_port(&self) -> u16 {
        self.inner.actual_port.load(Ordering::Acquire)
    }

    /// Returns `true` if a Spicetify bridge WebSocket client is currently connected.
    pub fn is_connected(&self) -> bool {
        self.inner.connected.load(Ordering::Acquire)
    }

    /// Subscribes to [`BridgeEvent`] notifications.
    pub fn subscribe(&self) -> broadcast::Receiver<BridgeEvent> {
        self.inner.events_tx.subscribe()
    }

    /// Starts listening on `127.0.0.1:<requested_port>`.
    ///
    /// If `requested_port > 0` and the port is temporarily busy (e.g. an older instance exiting),
    /// spawns a background retry bind loop matching the C# server behavior.
    pub async fn start(&self) -> io::Result<u16> {
        {
            let guard = self.inner.accept_task.lock().unwrap();
            if guard.is_some() {
                return Ok(self.actual_port());
            }
        }

        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        *self.inner.shutdown_tx.lock().unwrap() = Some(shutdown_tx);

        let addr = SocketAddr::from(([127, 0, 0, 1], self.inner.requested_port));
        match TcpListener::bind(addr).await {
            Ok(listener) => {
                let bound_port = listener.local_addr()?.port();
                self.inner.actual_port.store(bound_port, Ordering::Release);
                let inner = Arc::clone(&self.inner);
                let handle = tokio::spawn(async move {
                    accept_loop(inner, listener, shutdown_rx).await;
                });
                *self.inner.accept_task.lock().unwrap() = Some(handle);
                Ok(bound_port)
            }
            Err(err) if self.inner.requested_port > 0 => {
                let inner = Arc::clone(&self.inner);
                let handle = tokio::spawn(async move {
                    retry_bind_and_accept_loop(inner, shutdown_rx).await;
                });
                *self.inner.accept_task.lock().unwrap() = Some(handle);
                let _ = err;
                Ok(self.inner.requested_port)
            }
            Err(err) => {
                *self.inner.shutdown_tx.lock().unwrap() = None;
                Err(err)
            }
        }
    }

    /// Serializes and sends a [`BridgeCommand`] to the active WebSocket client.
    pub async fn send_command(&self, command: &BridgeCommand) -> bool {
        let json = serialize_command(command);
        self.send_text(json).await
    }

    /// Sends a raw UTF-8 text message to the active WebSocket client.
    pub async fn send_text(&self, text: impl Into<String>) -> bool {
        let tx = self.inner.active_tx.lock().unwrap().clone();
        match tx {
            Some(sender) => sender.send(OutboundFrame::Text(text.into())).is_ok(),
            None => false,
        }
    }

    /// Stops the server, closes any active WebSocket connection, and awaits loop shutdown.
    pub async fn stop(&self) {
        if let Some(shutdown_tx) = self.inner.shutdown_tx.lock().unwrap().take() {
            let _ = shutdown_tx.send(true);
        }

        let old_tx = self.inner.active_tx.lock().unwrap().take();
        if let Some(tx) = old_tx {
            let _ = tx.send(OutboundFrame::Close("Server stopping"));
        }

        if self.inner.connected.swap(false, Ordering::AcqRel) {
            let _ = self
                .inner
                .events_tx
                .send(BridgeEvent::ConnectionChanged(false));
        }

        let handle = self.inner.accept_task.lock().unwrap().take();
        if let Some(task) = handle {
            let _ = task.await;
        }
    }

    /// Validates the WebSocket `Origin` header against trusted Spotify / local origins.
    pub fn is_origin_allowed(origin: Option<&str>) -> bool {
        let Some(raw) = origin else {
            return true;
        };
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("null") {
            return true;
        }

        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with("spotify:") || lower.starts_with("xpui:") {
            return true;
        }

        // Parse scheme://host[:port][/...]
        let Some(after_scheme) = lower
            .strip_prefix("https://")
            .or_else(|| lower.strip_prefix("http://"))
            .or_else(|| lower.strip_prefix("ws://"))
            .or_else(|| lower.strip_prefix("wss://"))
        else {
            return false;
        };

        let authority = after_scheme.split('/').next().unwrap_or("");
        if authority.is_empty() || authority.contains('@') {
            return false;
        }

        let host = if let Some(rest) = authority.strip_prefix('[') {
            match rest.split_once(']') {
                Some((ipv6_host, suffix)) if suffix.is_empty() || suffix.starts_with(':') => {
                    ipv6_host
                }
                _ => return false,
            }
        } else {
            authority.split(':').next().unwrap_or("")
        };

        matches!(
            host,
            "xpui.app.spotify.com" | "open.spotify.com" | "localhost" | "127.0.0.1" | "::1"
        )
    }
}

async fn retry_bind_and_accept_loop(inner: Arc<ServerInner>, mut shutdown_rx: watch::Receiver<bool>) {
    let addr = SocketAddr::from(([127, 0, 0, 1], inner.requested_port));
    loop {
        if *shutdown_rx.borrow() {
            return;
        }

        match TcpListener::bind(addr).await {
            Ok(listener) => {
                if let Ok(local) = listener.local_addr() {
                    inner.actual_port.store(local.port(), Ordering::Release);
                }
                accept_loop(inner, listener, shutdown_rx).await;
                return;
            }
            Err(_) => {
                tokio::select! {
                    _ = shutdown_rx.changed() => {
                        if *shutdown_rx.borrow() {
                            return;
                        }
                    }
                    _ = tokio::time::sleep(Duration::from_millis(1500)) => {}
                }
            }
        }
    }
}

async fn accept_loop(
    inner: Arc<ServerInner>,
    listener: TcpListener,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    loop {
        tokio::select! {
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    break;
                }
            }
            accepted = listener.accept() => {
                match accepted {
                    Ok((stream, _peer)) => {
                        let inner_clone = Arc::clone(&inner);
                        let client_shutdown = shutdown_rx.clone();
                        tokio::spawn(async move {
                            handle_client(inner_clone, stream, client_shutdown).await;
                        });
                    }
                    Err(_) => {
                        tokio::time::sleep(Duration::from_millis(50)).await;
                    }
                }
            }
        }
    }
}

async fn handle_client(
    inner: Arc<ServerInner>,
    stream: TcpStream,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    let _ = stream.set_nodelay(true);

    let ws_config = WebSocketConfig::default()
        .max_message_size(Some(MAX_MESSAGE_BYTES))
        .max_frame_size(Some(MAX_MESSAGE_BYTES));

    let handshake = tokio::time::timeout(
        Duration::from_secs(5),
        tokio_tungstenite::accept_hdr_async_with_config(
            stream,
            |req: &Request, response: Response| -> Result<Response, ErrorResponse> {
                let origin = req
                    .headers()
                    .get("origin")
                    .and_then(|v| v.to_str().ok());
                if !SpicetifyBridgeServer::is_origin_allowed(origin) {
                    let mut err_resp = ErrorResponse::new(Some("Forbidden origin".to_string()));
                    *err_resp.status_mut() = StatusCode::FORBIDDEN;
                    return Err(err_resp);
                }
                Ok(response)
            },
            Some(ws_config),
        ),
    )
    .await;

    let Ok(Ok(ws_stream)) = handshake else {
        return;
    };

    let (mut ws_sink, mut ws_rx) = ws_stream.split();
    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<OutboundFrame>();

    let conn_id = inner.active_conn_id.fetch_add(1, Ordering::AcqRel) + 1;
    let previous_tx = {
        let mut guard = inner.active_tx.lock().unwrap();
        let prev = guard.replace(out_tx.clone());
        inner.connected.store(true, Ordering::Release);
        prev
    };

    if let Some(prev) = previous_tx {
        let _ = prev.send(OutboundFrame::Close("Replaced"));
    }

    let _ = inner.events_tx.send(BridgeEvent::ConnectionChanged(true));

    // Nudge client for state if no state frame arrives within 500ms of connect.
    {
        let inner_nudge = Arc::clone(&inner);
        let out_nudge = out_tx.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(500)).await;
            if inner_nudge.active_conn_id.load(Ordering::Acquire) == conn_id
                && inner_nudge.last_state_conn_id.load(Ordering::Acquire) != conn_id
            {
                let json = serialize_command(&BridgeCommand::RequestState);
                let _ = out_nudge.send(OutboundFrame::Text(json));
            }
        });
    }

    // Writer task forwarding outbound messages and periodic pings.
    let writer_handle = tokio::spawn(async move {
        let mut keepalive = tokio::time::interval(Duration::from_secs(20));
        keepalive.tick().await; // skip immediate first tick

        loop {
            tokio::select! {
                maybe_frame = out_rx.recv() => {
                    match maybe_frame {
                        Some(OutboundFrame::Text(text)) => {
                            if ws_sink.send(Message::Text(text.into())).await.is_err() {
                                break;
                            }
                        }
                        Some(OutboundFrame::Close(reason)) => {
                            let frame = CloseFrame {
                                code: CloseCode::Normal,
                                reason: reason.into(),
                            };
                            let _ = tokio::time::timeout(
                                Duration::from_secs(1),
                                ws_sink.send(Message::Close(Some(frame))),
                            ).await;
                            break;
                        }
                        None => break,
                    }
                }
                _ = keepalive.tick() => {
                    if ws_sink.send(Message::Ping(Vec::new().into())).await.is_err() {
                        break;
                    }
                }
            }
        }
    });

    // Reader loop
    loop {
        tokio::select! {
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    let _ = out_tx.send(OutboundFrame::Close("Server stopping"));
                    break;
                }
            }
            next_msg = ws_rx.next() => {
                match next_msg {
                    Some(Ok(Message::Text(text))) => {
                        process_incoming_text(&inner, conn_id, &out_tx, text.as_str());
                    }
                    Some(Ok(Message::Ping(_))) | Some(Ok(Message::Pong(_))) => {
                        // Handled automatically / ignored.
                    }
                    Some(Ok(Message::Close(_))) | Some(Err(_)) | None => {
                        break;
                    }
                    Some(Ok(_)) => {}
                }
            }
        }
    }

    drop(out_tx);
    let _ = writer_handle.await;

    // Only flip connected -> false if this connection is still the active one.
    let was_active = {
        let mut guard = inner.active_tx.lock().unwrap();
        if inner.active_conn_id.load(Ordering::Acquire) == conn_id {
            *guard = None;
            inner.connected.store(false, Ordering::Release);
            true
        } else {
            false
        }
    };

    if was_active {
        let _ = inner.events_tx.send(BridgeEvent::ConnectionChanged(false));
    }
}

fn process_incoming_text(
    inner: &ServerInner,
    conn_id: u64,
    out_tx: &mpsc::UnboundedSender<OutboundFrame>,
    json: &str,
) {
    let Some(parsed) = parse_incoming(json) else {
        return;
    };

    match parsed {
        IncomingMessage::Hello(hello) => {
            let _ = inner.events_tx.send(BridgeEvent::HelloReceived {
                client: hello.client,
                version: hello.version,
            });
        }
        IncomingMessage::State(state_msg) => {
            inner.last_state_conn_id.store(conn_id, Ordering::Release);
            let now_ms = current_unix_ms();
            let state = state_msg.to_player_state(now_ms);
            let _ = inner.events_tx.send(BridgeEvent::StateReceived(state));
        }
        IncomingMessage::Lyrics(lyrics_msg) => {
            let payload = lyrics_msg.to_lyrics_payload();
            let _ = inner.events_tx.send(BridgeEvent::LyricsReceived(payload));
        }
        IncomingMessage::Ping(ping) => {
            let ts = if ping.timestamp_ms > 0 {
                ping.timestamp_ms
            } else {
                current_unix_ms()
            };
            let _ = out_tx.send(OutboundFrame::Text(serialize_pong(ts)));
        }
        IncomingMessage::Pong(_) | IncomingMessage::Unknown(_) => {}
    }
}

fn current_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
