use std::io::ErrorKind;
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

use tungstenite::client::IntoClientRequest;
use tungstenite::http::HeaderValue;
use tungstenite::protocol::WebSocketConfig;
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Connector, Message, WebSocket};

pub const MAX_MESSAGE: usize = 1 << 20;

pub struct Ws {
    sock: WebSocket<MaybeTlsStream<TcpStream>>,
}

impl std::fmt::Debug for Ws {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ws").finish_non_exhaustive()
    }
}

fn tcp(sock: &MaybeTlsStream<TcpStream>) -> Option<&TcpStream> {
    match sock {
        MaybeTlsStream::Plain(s) => Some(s),
        MaybeTlsStream::Rustls(s) => Some(&s.sock),
        _ => None,
    }
}

impl Ws {
    /// `timeout` limits each address tried and each handshake read or write, not the whole call.
    pub fn connect(
        url: &str,
        headers: &[(String, String)],
        insecure: bool,
        timeout: Duration,
    ) -> Result<Self, String> {
        let mut req = url
            .into_client_request()
            .map_err(|e| format!("bad address: {e}"))?;
        for (k, v) in headers {
            let name: tungstenite::http::HeaderName =
                k.parse().map_err(|_| format!("bad header name {k:?}"))?;
            let value = HeaderValue::from_str(v).map_err(|_| format!("bad value for header {k}"))?;
            req.headers_mut().insert(name, value);
        }
        let uri = req.uri().clone();
        let host = uri
            .host()
            .ok_or("the address has no host")?
            .trim_matches(['[', ']']);
        let tls = uri.scheme_str() == Some("wss");
        let port = uri.port_u16().unwrap_or(if tls { 443 } else { 80 });
        let addrs: Vec<_> = (host, port)
            .to_socket_addrs()
            .map_err(|e| format!("host not found: {e}"))?
            .collect();
        let mut last = "host not found".to_string();
        let mut stream = None;
        for a in addrs {
            match TcpStream::connect_timeout(&a, timeout) {
                Ok(s) => {
                    stream = Some(s);
                    break;
                }
                Err(e) => last = describe_io(&e),
            }
        }
        let stream = stream.ok_or(last)?;
        stream
            .set_read_timeout(Some(timeout))
            .map_err(|e| e.to_string())?;
        stream
            .set_write_timeout(Some(timeout))
            .map_err(|e| e.to_string())?;
        let _ = stream.set_nodelay(true);
        let mut cfg = WebSocketConfig::default();
        cfg.max_message_size = Some(MAX_MESSAGE);
        cfg.max_frame_size = Some(MAX_MESSAGE);
        let (sock, _resp) = tungstenite::client_tls_with_config(
            req,
            stream,
            Some(cfg),
            Some(Connector::Rustls(crate::tls::client_config(insecure))),
        )
        .map_err(|e| match e {
            tungstenite::HandshakeError::Failure(e) => describe(e),
            tungstenite::HandshakeError::Interrupted(_) => "the server did not answer".into(),
        })?;
        Ok(Self { sock })
    }

    pub fn send(&mut self, text: &str) -> Result<(), String> {
        self.sock.send(Message::text(text)).map_err(describe)
    }

    /// Text, or binary read as text. `Ok(None)`: nothing came within `wait`. An error means the
    /// connection is gone.
    pub fn recv(&mut self, wait: Duration) -> Result<Option<String>, String> {
        if let Some(s) = tcp(self.sock.get_ref()) {
            let _ = s.set_read_timeout(Some(wait.max(Duration::from_millis(1))));
        }
        loop {
            match self.sock.read() {
                Ok(Message::Text(t)) => return Ok(Some(t.to_string())),
                Ok(Message::Binary(b)) => return Ok(Some(String::from_utf8_lossy(&b).into_owned())),
                Ok(Message::Close(f)) => {
                    return Err(match f {
                        Some(f) if !f.reason.is_empty() => {
                            format!("closed: {} ({})", f.reason, u16::from(f.code))
                        }
                        Some(f) => format!("closed ({})", u16::from(f.code)),
                        None => "closed".into(),
                    });
                }
                Ok(_) => {}
                Err(tungstenite::Error::Io(e))
                    if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) =>
                {
                    return Ok(None);
                }
                Err(e) => return Err(describe(e)),
            }
        }
    }

    pub fn recv_json(&mut self, wait: Duration) -> Result<serde_json::Value, String> {
        let deadline = std::time::Instant::now() + wait;
        loop {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() {
                return Err("the server did not answer".into());
            }
            if let Some(t) = self.recv(left)? {
                return serde_json::from_str(&t).map_err(|e| format!("unexpected answer: {e}"));
            }
        }
    }

    pub fn close(&mut self) {
        let _ = self.sock.close(None);
        let _ = self.sock.flush();
    }
}

pub(crate) fn describe_io(e: &std::io::Error) -> String {
    match e.kind() {
        ErrorKind::ConnectionRefused => "connection refused (is it running?)".into(),
        ErrorKind::TimedOut | ErrorKind::WouldBlock => "no answer (wrong address or port?)".into(),
        ErrorKind::HostUnreachable | ErrorKind::NetworkUnreachable => no_route().into(),
        _ => e.to_string(),
    }
}

/// macOS answers "No route to host" at once, for a machine that is up, when the app may not
/// use the local network (Privacy & Security → Local Network).
fn no_route() -> &'static str {
    if cfg!(target_os = "macos") {
        "no route to host: check the machine is on, and that Privacy & Security → Local Network \
         allows OpenNexus"
    } else {
        "no route to host (is the machine on and on this network?)"
    }
}

fn describe(e: tungstenite::Error) -> String {
    match e {
        tungstenite::Error::Io(e) => describe_io(&e),
        tungstenite::Error::Http(r) => format!("the server answered HTTP {}", r.status().as_u16()),
        tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed => "closed".into(),
        tungstenite::Error::Tls(e) => format!("TLS: {e}"),
        e => e.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn network_errors_in_words() {
        let e = |k| describe_io(&std::io::Error::from(k));
        assert!(e(ErrorKind::HostUnreachable).starts_with("no route to host"));
        if cfg!(target_os = "macos") {
            assert!(e(ErrorKind::HostUnreachable).contains("Local Network"));
        }
        assert!(e(ErrorKind::ConnectionRefused).starts_with("connection refused"));
    }
}
