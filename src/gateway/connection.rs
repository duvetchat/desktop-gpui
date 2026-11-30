//! createWebSocketConnection (lib/api/ws/connection.ts): one socket to the gateway at a time, on a thread of its own.
//! It identifies as it opens (resuming the session it had when it has a sequence to resume from), sends a heartbeat
//! every 45 s and closes when one isn't answered within 15 s, and reconnects after a close, 1 s then twice as long up
//! to 30 s, with up to 1 s of jitter. What it hears goes to the app as `Incoming`; what the app sends goes as `Outgoing`.
use std::io::ErrorKind;
use std::net::TcpStream;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use smol::channel::{Receiver, Sender, TryRecvError};
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Message, WebSocket};

pub const HEARTBEAT_INTERVAL: Duration = Duration::from_millis(45_000);
pub const HEARTBEAT_TIMEOUT: Duration = Duration::from_millis(15_000);
pub const RECONNECTS_PER_SESSION_CHECK: u32 = 5;
pub const INITIAL_RECONNECT_DELAY_MS: u64 = 1000;
pub const MAX_RECONNECT_DELAY_MS: u64 = 30_000;
pub const RECONNECT_JITTER_MS: u64 = 1000;
/// How long a read waits before the loop looks at what the app wants sent.
const POLL: Duration = Duration::from_millis(50);

/// What the gateway sent, as the app takes it.
#[derive(Debug, Clone)]
pub enum Incoming {
    /// A socket opened and its identify went out; `resuming` when it asked to resume.
    Opened { connection: u64, resuming: bool },
    /// `{event: "payload", op: 1, d: {type, data}, s}`.
    Payload { seq: Option<u64>, kind: String, data: Value },
    HeartbeatAck,
    /// `{event: "close-with-reason", code, reason}`, after which the gateway closes the socket.
    CloseWithReason { code: u16, reason: String },
    /// The socket closed (or couldn't open); the connection tries again after `retry_in`. `attempt` counts the
    /// tries since the last open, for the session checks every few of them.
    Closed { attempt: u32, retry_in: Duration, failed_to_open: bool },
}

#[derive(Debug, Clone)]
pub enum Outgoing {
    /// `{type, data}`, as the app sends any message.
    Message(String, Value),
    /// Close the socket now: the connection reconnects (a wanted fresh session, a device to name).
    Reconnect,
    /// Close for good.
    Destroy,
}

/// What the next identify sends, which the app keeps current: identifyData (lib/api/ws/identify.ts).
#[derive(Debug, Clone, Default)]
pub struct IdentifyState {
    pub url: String,
    pub token: Option<String>,
    pub platform: String,
    pub client: String,
    pub device_id: Option<String>,
    /// The session to resume, while there is one and no fresh session is wanted.
    pub resume: Option<(u64, String)>,
}

impl IdentifyState {
    pub fn data(&self) -> Value {
        let mut d = json!({ "token": self.token, "platform": self.platform, "client": self.client });
        if let Some(device) = &self.device_id {
            d["device_id"] = json!(device);
        }
        if let Some((seq, session)) = &self.resume {
            d["last_seq"] = json!(seq);
            d["session_token"] = json!(session);
        }
        d
    }
}

pub struct Handle {
    pub out: Sender<Outgoing>,
    pub incoming: Receiver<Incoming>,
    pub identify: Arc<Mutex<IdentifyState>>,
}

pub fn start(identify: IdentifyState) -> Handle {
    let (out_tx, out_rx) = smol::channel::unbounded::<Outgoing>();
    let (in_tx, in_rx) = smol::channel::unbounded::<Incoming>();
    let identify = Arc::new(Mutex::new(identify));
    let shared = identify.clone();
    std::thread::Builder::new()
        .name("gateway".into())
        .spawn(move || run(shared, out_rx, in_tx))
        .expect("the gateway thread starts");
    Handle { out: out_tx, incoming: in_rx, identify }
}

fn set_read_timeout(ws: &mut WebSocket<MaybeTlsStream<TcpStream>>, t: Duration) {
    let r = match ws.get_mut() {
        MaybeTlsStream::Plain(s) => s.set_read_timeout(Some(t)),
        MaybeTlsStream::Rustls(s) => s.sock.set_read_timeout(Some(t)),
        _ => Ok(()),
    };
    if let Err(err) = r {
        log::warn!("[WS] read timeout: {err}");
    }
}

fn reconnect_delay(attempt: u32) -> Duration {
    let base = (INITIAL_RECONNECT_DELAY_MS.saturating_mul(1u64 << attempt.saturating_sub(1).min(16))).min(MAX_RECONNECT_DELAY_MS);
    Duration::from_millis(base + fastrand::u64(0..RECONNECT_JITTER_MS))
}

fn run(identify: Arc<Mutex<IdentifyState>>, out: Receiver<Outgoing>, incoming: Sender<Incoming>) {
    let mut attempt: u32 = 0;
    let mut connection: u64 = 0;
    'connect: loop {
        let state = identify.lock().map(|s| s.clone()).unwrap_or_default();
        let url = format!("{}?token={}", state.url, state.token.clone().unwrap_or_default());
        let opened = tungstenite::connect(url.as_str());
        let mut ws = match opened {
            Ok((ws, _)) => ws,
            Err(err) => {
                log::warn!("[WS] Connection failed during handshake: {err}");
                attempt += 1;
                let retry_in = reconnect_delay(attempt);
                if incoming.send_blocking(Incoming::Closed { attempt, retry_in, failed_to_open: true }).is_err() {
                    return;
                }
                if wait_or_destroyed(&out, retry_in) {
                    return;
                }
                continue;
            }
        };
        attempt = 0;
        connection += 1;
        set_read_timeout(&mut ws, POLL);
        let state = identify.lock().map(|s| s.clone()).unwrap_or_default();
        let resuming = state.resume.is_some();
        let mut ok = ws.send(Message::text(json!({"type": "identify", "data": state.data()}).to_string())).is_ok();
        // Asking to resume, the app learns that it did from this heartbeat's answer, queued behind the replay.
        if ok && resuming {
            ok = ws.send(Message::text(json!({"type": "heartbeat", "data": {}}).to_string())).is_ok();
        }
        if incoming.send_blocking(Incoming::Opened { connection, resuming }).is_err() {
            return;
        }
        let mut last_beat = Instant::now();
        let mut awaiting_ack: Option<Instant> = None;
        while ok {
            // What the app wants sent.
            loop {
                match out.try_recv() {
                    Ok(Outgoing::Message(kind, data)) => {
                        if ws.send(Message::text(json!({"type": kind, "data": data}).to_string())).is_err() {
                            ok = false;
                            break;
                        }
                    }
                    Ok(Outgoing::Reconnect) => {
                        let _closing = ws.close(None);
                        ok = false;
                        break;
                    }
                    Ok(Outgoing::Destroy) | Err(TryRecvError::Closed) => {
                        let _closing = ws.close(None);
                        return;
                    }
                    Err(TryRecvError::Empty) => break,
                }
            }
            if !ok {
                break;
            }
            let now = Instant::now();
            if let Some(since) = awaiting_ack {
                if now.duration_since(since) >= HEARTBEAT_TIMEOUT {
                    log::warn!("[WS] Heartbeat ACK timed out, closing connection");
                    break;
                }
            }
            if now.duration_since(last_beat) >= HEARTBEAT_INTERVAL {
                if awaiting_ack.is_some() {
                    log::warn!("[WS] No heartbeat ACK received, reconnecting...");
                    break;
                }
                awaiting_ack = Some(now);
                last_beat = now;
                if ws.send(Message::text(json!({"type": "heartbeat", "data": {}}).to_string())).is_err() {
                    break;
                }
            }
            match ws.read() {
                Ok(Message::Text(text)) => {
                    let Ok(msg) = serde_json::from_str::<Value>(&text) else {
                        log::error!("[WS] Failed to parse message");
                        continue;
                    };
                    match msg.get("event").and_then(Value::as_str) {
                        Some("heartbeat_ack") => {
                            awaiting_ack = None;
                            if incoming.send_blocking(Incoming::HeartbeatAck).is_err() {
                                return;
                            }
                        }
                        Some("close-with-reason") => {
                            let code = msg.get("code").and_then(Value::as_u64).unwrap_or(0) as u16;
                            let reason = msg.get("reason").and_then(Value::as_str).unwrap_or("").to_string();
                            if incoming.send_blocking(Incoming::CloseWithReason { code, reason }).is_err() {
                                return;
                            }
                        }
                        Some("payload") => {
                            let seq = msg.get("s").and_then(Value::as_u64).filter(|s| *s > 0);
                            let Some(d) = msg.get("d") else {
                                log::warn!("[WS] Received event with no data");
                                continue;
                            };
                            let kind = d.get("type").and_then(Value::as_str).unwrap_or("").to_string();
                            let data = d.get("data").cloned().unwrap_or(Value::Null);
                            if incoming.send_blocking(Incoming::Payload { seq, kind, data }).is_err() {
                                return;
                            }
                        }
                        _ => {}
                    }
                }
                Ok(Message::Close(_)) => break,
                Ok(_) => {}
                Err(tungstenite::Error::Io(e)) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
                Err(err) => {
                    log::warn!("[WS] Connection closed: {err}");
                    break;
                }
            }
        }
        attempt += 1;
        let retry_in = reconnect_delay(attempt);
        if incoming.send_blocking(Incoming::Closed { attempt, retry_in, failed_to_open: false }).is_err() {
            return;
        }
        if wait_or_destroyed(&out, retry_in) {
            return;
        }
        continue 'connect;
    }
}

/// Waits `d`, or less when the app destroys the connection (true then). Messages sent meanwhile are dropped, as a
/// closed socket's are.
fn wait_or_destroyed(out: &Receiver<Outgoing>, d: Duration) -> bool {
    let end = Instant::now() + d;
    while Instant::now() < end {
        match out.try_recv() {
            Ok(Outgoing::Destroy) | Err(TryRecvError::Closed) => return true,
            Ok(Outgoing::Reconnect) => return false,
            Ok(Outgoing::Message(..)) | Err(TryRecvError::Empty) => std::thread::sleep(POLL),
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff() {
        for (attempt, base) in [(1, 1000), (2, 2000), (3, 4000), (6, 30_000), (40, 30_000)] {
            let d = reconnect_delay(attempt).as_millis() as u64;
            assert!(d >= base && d < base + RECONNECT_JITTER_MS, "{attempt}: {d}");
        }
    }

    #[test]
    fn identify_data() {
        let s = IdentifyState {
            token: Some("t".into()),
            platform: "desktop".into(),
            client: "desktop-linux/1.2.13".into(),
            resume: Some((7, "s".into())),
            ..Default::default()
        };
        let d = s.data();
        assert_eq!(d["last_seq"], 7);
        assert_eq!(d["session_token"], "s");
        assert!(d.get("device_id").is_none());
    }
}
