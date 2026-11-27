//! The control channel's connections: the TLS handshake, the frames in and out, and the limits that keep one peer from
//! holding the server. Decisions are the plane's; a connection only carries frames between its socket and the server loop.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::ops::Deref;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use dlmp_control::pin;
use dlmp_control::wire::{ClientFrame, CloseReason, MAX_CLIENT_FRAME, ServerFrame, frame_len};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio_rustls::TlsAcceptor;
use tokio_rustls::rustls::ServerConfig;
use tracing::debug;

use crate::tcp::{ConnectionRates, Slot, Slots, peer_key};

use super::plane::{ConnId, Input, Output};

/// Inputs waiting for the server loop; past it a connection waits, and TCP holds its peer back.
const INPUT_QUEUE: usize = 1024;
/// Frames waiting for one connection's socket; a peer that lets them pile up is not reading and is closed.
const OUTBOUND_QUEUE: usize = 32;

/// The listener's limits. Fixed in the server; tests shorten the times.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Connections held at once, all and from one address; this machine (loopback) has no limit of its own.
    pub connections: usize,
    pub connections_per_ip: usize,
    /// New connections of one address: this many at once, then this many per second. Each costs the server a TLS
    /// handshake and, for a player with a credential, a signature check on the server loop. Loopback is not limited.
    pub connection_rate: (f32, f32),
    /// The TLS handshake and the `Open` frame each arrive within this.
    pub handshake: Duration,
    /// A peer that takes no frame for this long is not reading.
    pub write_stall: Duration,
    /// Frames a connection may send in one second; past it the connection is closed.
    pub frames_per_second: u32,
    /// This machine (loopback) gets the per-address limits too.
    pub limit_local: bool,
}

impl Limits {
    pub const SERVER: Limits = Limits {
        connections: 1100,
        connections_per_ip: 8,
        connection_rate: (20.0, 1.0),
        handshake: Duration::from_secs(10),
        write_stall: Duration::from_secs(10),
        frames_per_second: 50,
        limit_local: false,
    };
}

enum Outgoing {
    Frame(Vec<u8>),
    Close,
}

struct Shared {
    next: AtomicU64,
    conns: Mutex<HashMap<ConnId, mpsc::Sender<Outgoing>>>,
    slots: Arc<Mutex<Slots>>,
    rates: Mutex<ConnectionRates>,
}

/// The server loop's end of the listener.
pub struct Hub {
    inputs: mpsc::Receiver<Input>,
    shared: Arc<Shared>,
}

/// Takes accepted TCP connections into the channel.
#[derive(Clone)]
pub struct Acceptor {
    tls: TlsAcceptor,
    inputs: mpsc::Sender<Input>,
    shared: Arc<Shared>,
    limits: Limits,
}

/// A listener for the TLS `config`: the hub for the server loop and the acceptor for the TCP front.
pub fn channel(config: ServerConfig, limits: Limits) -> (Hub, Acceptor) {
    let (tx, rx) = mpsc::channel(INPUT_QUEUE);
    let shared = Arc::new(Shared {
        next: AtomicU64::new(1),
        conns: Mutex::new(HashMap::new()),
        slots: Arc::new(Mutex::new(Slots::default())),
        rates: Mutex::new(ConnectionRates::default()),
    });
    let hub = Hub {
        inputs: rx,
        shared: shared.clone(),
    };
    let acceptor = Acceptor {
        tls: TlsAcceptor::from(Arc::new(config)),
        inputs: tx,
        shared,
        limits,
    };
    (hub, acceptor)
}

impl Hub {
    /// The next thing a connection brought. Cancel-safe.
    pub async fn recv(&mut self) -> Option<Input> {
        self.inputs.recv().await
    }

    /// Hands the plane's frames and closes to their connections and returns the rest (console lines to run, audit
    /// notes). A connection whose queue is full is not reading: it is dropped.
    pub fn deliver(&self, outputs: Vec<Output>) -> Vec<Output> {
        let mut rest = Vec::new();
        let mut conns = self.shared.conns.lock().unwrap_or_else(|e| e.into_inner());
        for output in outputs {
            let (conn, outgoing) = match output {
                Output::Frame { conn, frame } => (conn, Outgoing::Frame(frame.encode())),
                Output::Close { conn } => (conn, Outgoing::Close),
                other => {
                    rest.push(other);
                    continue;
                }
            };
            if let Some(tx) = conns.get(&conn)
                && tx.try_send(outgoing).is_err()
            {
                conns.remove(&conn);
            }
        }
        rest
    }

    /// Waits up to `limit` for the connections to write what they were handed and close.
    pub async fn drain(&self, limit: Duration) {
        let deadline = tokio::time::Instant::now() + limit;
        while tokio::time::Instant::now() < deadline {
            if self.shared.conns.lock().unwrap_or_else(|e| e.into_inner()).is_empty() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}

impl Acceptor {
    /// Serves `stream` on a task of its own, or drops it over the connection limits.
    pub fn accept(&self, stream: TcpStream, addr: SocketAddr) {
        let peer = peer_key(addr.ip());
        let limit = if !crate::tcp::limited(addr.ip(), self.limits.limit_local) {
            self.limits.connections
        } else {
            let mut rates = self.shared.rates.lock().unwrap_or_else(|e| e.into_inner());
            if !rates.allow(peer, self.limits.connection_rate, Instant::now()) {
                debug!(from = %addr, "control connections too often - closed");
                return;
            }
            self.limits.connections_per_ip
        };
        let Some(slot) = Slot::take(&self.shared.slots, peer, self.limits.connections, limit) else {
            debug!(from = %addr, "control connection over the limit - closed");
            return;
        };
        let this = self.clone();
        tokio::spawn(async move {
            let _slot = slot;
            let conn = ConnId(this.shared.next.fetch_add(1, Ordering::Relaxed));
            if let Err(why) = this.serve(stream, addr, conn).await {
                debug!(from = %addr, "control connection ended: {why}");
            }
            this.shared
                .conns
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&conn);
            let _ = this.inputs.send(Input::Closed { conn }).await;
        });
    }

    async fn serve(&self, stream: TcpStream, addr: SocketAddr, conn: ConnId) -> Result<(), String> {
        let limits = &self.limits;
        stream.set_nodelay(true).map_err(|e| e.to_string())?;
        let tls = tokio::time::timeout(limits.handshake, self.tls.accept(stream))
            .await
            .map_err(|_| "no TLS handshake in time".to_string())?
            .map_err(|e| format!("TLS handshake: {e}"))?;
        let session = tls.get_ref().1;
        if session.alpn_protocol() != Some(pin::ALPN) {
            return Err("another application protocol".into());
        }
        let binding = pin::binding(session.deref()).map_err(|e| format!("exporter: {e}"))?;
        let (mut reader, mut writer) = tokio::io::split(tls);
        let mut frames = FrameReader::default();

        let first = tokio::time::timeout(limits.handshake, frames.next(&mut reader))
            .await
            .map_err(|_| "no Open in time".to_string())?
            .map_err(|e| e.to_string())?;
        let Some(ClientFrame::Open { version, role }) = first.as_deref().and_then(ClientFrame::decode) else {
            let _ = write(&mut writer, &closed(CloseReason::ProtocolError), limits.write_stall).await;
            return Err("the first frame is not an Open".into());
        };
        let (tx, mut outgoing) = mpsc::channel(OUTBOUND_QUEUE);
        self.shared
            .conns
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(conn, tx);
        let open = Input::Open {
            conn,
            ip: addr.ip(),
            version,
            role,
            binding,
        };
        self.inputs
            .send(open)
            .await
            .map_err(|_| "the server stopped".to_string())?;

        let mut window = (Instant::now(), 0u32);
        loop {
            tokio::select! {
                out = outgoing.recv() => match out {
                    Some(Outgoing::Frame(bytes)) => write(&mut writer, &bytes, limits.write_stall).await?,
                    Some(Outgoing::Close) => {
                        let _ = tokio::time::timeout(limits.write_stall, writer.shutdown()).await;
                        return Ok(());
                    }
                    // The hub dropped this connection: it did not read its replies.
                    None => {
                        let _ = write(&mut writer, &closed(CloseReason::Overloaded), limits.write_stall).await;
                        return Err("the peer does not read".into());
                    }
                },
                frame = frames.next(&mut reader) => {
                    let Some(frame) = frame.map_err(|e| e.to_string())? else {
                        return Ok(()); // the peer closed
                    };
                    if window.0.elapsed() >= Duration::from_secs(1) {
                        window = (Instant::now(), 0);
                    }
                    window.1 += 1;
                    let input = match ClientFrame::decode(&frame) {
                        Some(_) if window.1 > limits.frames_per_second => None,
                        Some(ClientFrame::Open { version, role }) => Some(Input::Open {
                            conn,
                            ip: addr.ip(),
                            version,
                            role,
                            binding,
                        }),
                        Some(ClientFrame::Request { request_id, consumer, version, body }) => Some(Input::Request {
                            conn,
                            request_id,
                            consumer,
                            version,
                            body,
                        }),
                        Some(ClientFrame::Cancel { request_id }) => Some(Input::Cancel { conn, request_id }),
                        None => None,
                    };
                    let Some(input) = input else {
                        let _ = write(&mut writer, &closed(CloseReason::ProtocolError), limits.write_stall).await;
                        return Err("an invalid frame or too many of them".into());
                    };
                    self.inputs.send(input).await.map_err(|_| "the server stopped".to_string())?;
                }
            }
        }
    }
}

fn closed(reason: CloseReason) -> Vec<u8> {
    ServerFrame::Closed { reason }.encode()
}

async fn write<W: AsyncWriteExt + Unpin>(writer: &mut W, bytes: &[u8], stall: Duration) -> Result<(), String> {
    let done = async {
        writer.write_all(bytes).await?;
        writer.flush().await
    };
    tokio::time::timeout(stall, done)
        .await
        .map_err(|_| "the peer takes no frame".to_string())?
        .map_err(|e| e.to_string())
}

/// Reads frames off a stream. `next` may be dropped at any await: what it read so far is kept for the next call.
#[derive(Default)]
struct FrameReader {
    buf: Vec<u8>,
}

impl FrameReader {
    /// The bytes of the next frame after its length prefix; None when the peer closed between frames. A frame over the
    /// limit or cut short is an error.
    async fn next<R: AsyncReadExt + Unpin>(&mut self, reader: &mut R) -> std::io::Result<Option<Vec<u8>>> {
        let invalid = |why: &str| std::io::Error::new(std::io::ErrorKind::InvalidData, why.to_string());
        loop {
            if self.buf.len() >= 2 {
                let len = frame_len([self.buf[0], self.buf[1]]);
                if len == 0 || len > MAX_CLIENT_FRAME {
                    return Err(invalid("a frame of an invalid length"));
                }
                if self.buf.len() >= 2 + len {
                    let frame = self.buf[2..2 + len].to_vec();
                    self.buf.drain(..2 + len);
                    return Ok(Some(frame));
                }
            }
            if reader.read_buf(&mut self.buf).await? == 0 {
                return match self.buf.is_empty() {
                    true => Ok(None),
                    false => Err(invalid("the connection closed inside a frame")),
                };
            }
        }
    }
}
