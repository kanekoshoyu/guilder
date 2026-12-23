/// Duplex WebSocket transport trait.
///
/// Abstracts connection lifecycle and message I/O. Each exchange implements
/// it with its own `Inbound`/`Outbound` types.
pub trait WsTransport {
    /// Parsed inbound message type after deserialization.
    type Inbound;
    /// Typed outbound message to serialize before sending.
    type Outbound;
    /// Transport error type.
    type Error: std::fmt::Debug;

    /// Establish the WebSocket connection.
    fn connect(&mut self) -> impl std::future::Future<Output = Result<(), Self::Error>>;

    /// Send a typed message to the server.
    fn send(
        &mut self,
        msg: Self::Outbound,
    ) -> impl std::future::Future<Output = Result<(), Self::Error>>;

    /// Receive the next typed message from the server.
    /// Returns `None` when the connection is cleanly closed.
    fn recv(
        &mut self,
    ) -> impl std::future::Future<Output = Option<Result<Self::Inbound, Self::Error>>>;

    /// Close the WebSocket connection gracefully.
    fn close(&mut self) -> impl std::future::Future<Output = Result<(), Self::Error>>;

    /// Whether the underlying connection is currently established.
    fn is_connected(&self) -> bool;
}

/// Hyperliquid-specific WebSocket transport.
///
/// Wraps a `tokio_tungstenite` connection and implements `WsTransport`
/// with `InboundMessage` / `OutboundMessage` as the typed message pair.
use crate::ws::inbound::HyperliquidWsInboundMessage;
use crate::ws::outbound::HyperliquidWsOutboundMessage;
use futures_util::{SinkExt, StreamExt};
use tokio_tungstenite::{connect_async, tungstenite::Message};
const HYPERLIQUID_WS_URL: &str = "wss://api.hyperliquid.xyz/ws";

type TungsteniteStream =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// Hyperliquid WebSocket connection.
pub(crate) struct HyperliquidWs {
    url: String,
    stream: Option<TungsteniteStream>,
    /// Set to true when the stream was closed/dropped — distinguishes
    /// "never connected" from "was connected but lost".
    closed: bool,
}

impl HyperliquidWs {
    pub(crate) fn new(url: &'static str) -> Self {
        Self {
            url: url.to_string(),
            stream: None,
            closed: false,
        }
    }
}

/// Error type for Hyperliquid WebSocket operations.
#[derive(Debug)]
pub(crate) enum WsError {
    /// The WebSocket connection is not established.
    NotConnected,
    /// I/O error from the underlying transport.
    Io(String),
    /// Failed to deserialize an inbound message.
    Parse(String),
    /// The server closed the connection.
    Closed,
}

impl std::fmt::Display for WsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WsError::NotConnected => write!(f, "websocket not connected"),
            WsError::Io(e) => write!(f, "websocket I/O error: {e}"),
            WsError::Parse(e) => write!(f, "websocket parse error: {e}"),
            WsError::Closed => write!(f, "websocket connection closed"),
        }
    }
}

impl std::error::Error for WsError {}

impl WsTransport for HyperliquidWs {
    type Inbound = HyperliquidWsInboundMessage;
    type Outbound = HyperliquidWsOutboundMessage;
    type Error = WsError;

    async fn connect(&mut self) -> Result<(), Self::Error> {
        // tokio-tungstenite ignores HTTPS_PROXY; behind an egress proxy a
        // direct TCP+TLS attempt hits the proxy and fails with TLS
        // "wrong version number" (2026-12-23 live-test root cause, REST
        // via reqwest worked because reqwest honours the env). Tunnel
        // through an HTTP CONNECT proxy when one is configured; direct
        // connect otherwise (production).
        let ws = match proxy_from_env() {
            Some(proxy) => connect_via_proxy(&self.url, &proxy).await?,
            None => connect_async(&self.url)
                .await
                .map(|(ws, _)| ws)
                .map_err(|e| WsError::Io(e.to_string()))?,
        };
        self.stream = Some(ws);
        self.closed = false;
        Ok(())
    }

    async fn send(&mut self, msg: Self::Outbound) -> Result<(), Self::Error> {
        let stream = self.stream.as_mut().ok_or(WsError::NotConnected)?;
        let json = msg.to_json();
        stream
            .send(Message::Text(json.into()))
            .await
            .map_err(|e| WsError::Io(e.to_string()))
    }

    async fn recv(&mut self) -> Option<Result<Self::Inbound, Self::Error>> {
        let stream = self.stream.as_mut()?;
        loop {
            match stream.next().await {
                None => {
                    self.closed = true;
                    return Some(Err(WsError::Closed));
                }
                Some(Err(e)) => {
                    self.closed = true;
                    return Some(Err(WsError::Io(e.to_string())));
                }
                Some(Ok(Message::Text(text))) => {
                    let Ok(env) =
                        serde_json::from_str::<crate::ws::inbound::HyperliquidWsEnvelope>(&text)
                    else {
                        return Some(Err(WsError::Parse(format!(
                            "invalid envelope: {text:.100}"
                        ))));
                    };
                    match HyperliquidWsInboundMessage::try_from(env) {
                        Ok(msg) => return Some(Ok(msg)),
                        Err(e) => return Some(Err(WsError::Parse(e.to_string()))),
                    }
                }
                Some(Ok(Message::Ping(_))) => {
                    // Tungstenite auto-responds to pongs; skip silently.
                }
                Some(Ok(Message::Pong(_))) => {}
                Some(Ok(Message::Close(_))) => {
                    self.closed = true;
                    return Some(Err(WsError::Closed));
                }
                Some(Ok(Message::Binary(_))) => {
                    // Unexpected on Hyperliquid WS; skip.
                }
                Some(Ok(Message::Frame(_))) => {}
            }
        }
    }

    async fn close(&mut self) -> Result<(), Self::Error> {
        if let Some(stream) = self.stream.as_mut() {
            stream
                .close(None)
                .await
                .map_err(|e| WsError::Io(e.to_string()))
        } else {
            Ok(())
        }
    }

    fn is_connected(&self) -> bool {
        self.stream.is_some() && !self.closed
    }
}

struct ProxyAddr {
    host_port: String,
    auth: Option<String>,
}

fn proxy_from_env() -> Option<ProxyAddr> {
    let raw = std::env::var("HTTPS_PROXY")
        .or_else(|_| std::env::var("https_proxy"))
        .ok()?;
    parse_proxy(&raw)
}

/// Parse `http://[user:pass@]host:port` (the only proxy shape supported).
fn parse_proxy(raw: &str) -> Option<ProxyAddr> {
    let rest = raw.strip_prefix("http://")?;
    let rest = rest.trim_end_matches('/');
    let (auth, host_port) = match rest.rsplit_once('@') {
        Some((auth, host_port)) => (Some(auth.to_string()), host_port),
        None => (None, rest),
    };
    if host_port.is_empty() || !host_port.contains(':') {
        return None;
    }
    Some(ProxyAddr {
        host_port: host_port.to_string(),
        auth,
    })
}

fn base64(input: &[u8]) -> String {
    const TABLE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in input.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(TABLE[((n >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

async fn connect_via_proxy(url: &str, proxy: &ProxyAddr) -> Result<TungsteniteStream, WsError> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let host = url
        .strip_prefix("wss://")
        .and_then(|r| r.split('/').next())
        .ok_or_else(|| WsError::Io(format!("unsupported ws url {url}")))?;
    let authority = if host.contains(':') {
        host.to_string()
    } else {
        format!("{host}:443")
    };
    let mut tcp = tokio::net::TcpStream::connect(&proxy.host_port)
        .await
        .map_err(|e| WsError::Io(format!("proxy connect {}: {e}", proxy.host_port)))?;
    let mut req = format!("CONNECT {authority} HTTP/1.1\r\nHost: {authority}\r\n");
    if let Some(auth) = &proxy.auth {
        req.push_str(&format!(
            "Proxy-Authorization: Basic {}\r\n",
            base64(auth.as_bytes())
        ));
    }
    req.push_str("\r\n");
    tcp.write_all(req.as_bytes())
        .await
        .map_err(|e| WsError::Io(format!("proxy CONNECT write: {e}")))?;
    let mut buf = Vec::new();
    let mut byte = [0u8; 1];
    while !buf.ends_with(b"\r\n\r\n") && buf.len() < 8192 {
        let n = tcp
            .read(&mut byte)
            .await
            .map_err(|e| WsError::Io(format!("proxy CONNECT read: {e}")))?;
        if n == 0 {
            break;
        }
        buf.push(byte[0]);
    }
    let head = String::from_utf8_lossy(&buf);
    if !head.starts_with("HTTP/1.1 200") && !head.starts_with("HTTP/1.0 200") {
        return Err(WsError::Io(format!(
            "proxy CONNECT rejected: {}",
            head.lines().next().unwrap_or_default()
        )));
    }
    let (ws, _) = tokio_tungstenite::client_async_tls(url, tcp)
    .await
    .map_err(|e| WsError::Io(e.to_string()))?;
    Ok(ws)
}

#[cfg(test)]
mod proxy_tests {
    use super::*;

    #[test]
    fn parses_proxy_with_and_without_auth() {
        let p = parse_proxy("http://user:pass@proxy.example:3128").unwrap();
        assert_eq!(p.host_port, "proxy.example:3128");
        assert_eq!(p.auth.as_deref(), Some("user:pass"));
        let p = parse_proxy("http://proxy.example:3128/").unwrap();
        assert_eq!(p.host_port, "proxy.example:3128");
        assert!(p.auth.is_none());
        assert!(parse_proxy("socks5://proxy.example:1080").is_none());
        assert!(parse_proxy("http://noport").is_none());
    }

    #[test]
    fn base64_matches_rfc4648() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"user:pass"), "dXNlcjpwYXNz");
    }
}
