//! A blocking client of the control channel: one TCP connection, the pinned TLS handshake, then frames.

use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rustls::ClientConnection;
use rustls::pki_types::ServerName;

use crate::pin::{self, SERVER_KEY_LEN};
use crate::wire::{BINDING_LEN, ClientFrame, MAX_SERVER_FRAME, ServerFrame, frame_len};

/// Why a channel could not be used.
#[derive(Debug)]
pub enum Error {
    /// The TCP connection or a read or write on it failed or ran out of time.
    Io(io::Error),
    /// The TLS handshake failed: the peer does not hold the pinned key, or speaks something else.
    Tls(rustls::Error),
    /// The peer sent something that is not a frame of this channel.
    Protocol,
    /// The peer closed the connection.
    Closed,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Io(e) => write!(f, "connection error: {e}"),
            Error::Tls(e) => write!(f, "TLS error: {e}"),
            Error::Protocol => f.write_str("the peer sent an invalid frame"),
            Error::Closed => f.write_str("the peer closed the connection"),
        }
    }
}

impl std::error::Error for Error {}

// A TLS failure reaches the stream as an I/O error that wraps the rustls one.
fn classify(e: io::Error) -> Error {
    if e.kind() == io::ErrorKind::UnexpectedEof {
        return Error::Closed;
    }
    match e.downcast::<rustls::Error>() {
        Ok(tls) => Error::Tls(tls),
        Err(e) => Error::Io(e),
    }
}

/// How often an operation that waits for the peer asks whether it was cancelled.
const CANCEL_POLL: Duration = Duration::from_millis(50);

// The socket as every operation of a connection sees it. A socket timeout bounds one read, so a peer that feeds a TLS
// record or a frame byte by byte would hold a handshake or a `recv` for as long as it likes: here every read and write
// of the operation ends by `until` (None: no limit), and soon after `cancelled` turns true.
struct Bounded<'a> {
    tcp: &'a TcpStream,
    until: Option<Instant>,
    cancelled: &'a dyn Fn() -> bool,
}

impl Bounded<'_> {
    // How long the next wait may take; an error once the time is up or the operation was cancelled.
    fn slice(&self) -> io::Result<Duration> {
        if (self.cancelled)() {
            return Err(io::Error::new(io::ErrorKind::ConnectionAborted, "cancelled"));
        }
        let Some(until) = self.until else {
            return Ok(CANCEL_POLL);
        };
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        Ok(left.min(CANCEL_POLL))
    }
}

fn never() -> bool {
    false
}

fn would_block(e: &io::Error) -> bool {
    matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut)
}

impl Read for Bounded<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            self.tcp.set_read_timeout(Some(self.slice()?))?;
            match self.tcp.read(buf) {
                Err(e) if would_block(&e) => {}
                done => return done,
            }
        }
    }
}

impl Write for Bounded<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        loop {
            self.tcp.set_write_timeout(Some(self.slice()?))?;
            match self.tcp.write(buf) {
                Err(e) if would_block(&e) => {}
                done => return done,
            }
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// An established connection to the server that holds the pinned key.
pub struct Connection {
    tls: ClientConnection,
    tcp: TcpStream,
    binding: [u8; BINDING_LEN],
    // Bytes read off the stream that are not a whole frame yet.
    pending: Vec<u8>,
    // How long a write may take, and how long `recv` waits for a frame.
    timeout: Duration,
    read_timeout: Option<Duration>,
}

impl Connection {
    /// Connects to `addr` and completes the TLS handshake with the holder of `server_key`, both within `timeout` in
    /// all. Later, a write and a `recv` each take up to `timeout`.
    pub fn connect(
        addr: SocketAddr,
        server_key: &[u8; SERVER_KEY_LEN],
        timeout: Duration,
    ) -> Result<Connection, Error> {
        Connection::connect_with(addr, server_key, timeout, &|| false)
    }

    /// As `connect`; the handshake also ends, with an error, soon after `cancelled` starts to return true. A TCP
    /// connect in progress is not interrupted.
    pub fn connect_with(
        addr: SocketAddr,
        server_key: &[u8; SERVER_KEY_LEN],
        timeout: Duration,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Connection, Error> {
        let until = Instant::now() + timeout;
        let config = pin::client_config(server_key).map_err(Error::Tls)?;
        let name = ServerName::try_from(pin::SERVER_NAME).map_err(|_| Error::Protocol)?;
        let mut tls = ClientConnection::new(Arc::new(config), name).map_err(Error::Tls)?;
        let tcp = TcpStream::connect_timeout(&addr, timeout).map_err(Error::Io)?;
        tcp.set_nodelay(true).map_err(Error::Io)?;
        let mut bounded = Bounded {
            tcp: &tcp,
            until: Some(until),
            cancelled,
        };
        while tls.is_handshaking() {
            tls.complete_io(&mut bounded).map_err(classify)?;
        }
        if tls.alpn_protocol() != Some(pin::ALPN) {
            return Err(Error::Protocol);
        }
        let binding = pin::binding(&tls).map_err(Error::Tls)?;
        Ok(Connection {
            tls,
            tcp,
            binding,
            pending: Vec::new(),
            timeout,
            read_timeout: Some(timeout),
        })
    }

    /// The value that names this TLS connection to both ends; a player's credential signs it.
    pub fn binding(&self) -> &[u8; BINDING_LEN] {
        &self.binding
    }

    /// How long `recv` waits for a frame; None waits forever.
    pub fn set_read_timeout(&mut self, timeout: Option<Duration>) {
        self.read_timeout = timeout;
    }

    pub fn send(&mut self, frame: &ClientFrame) -> Result<(), Error> {
        self.send_bytes(&frame.encode())
    }

    /// Writes bytes as they are: for a frame built elsewhere.
    pub fn send_bytes(&mut self, bytes: &[u8]) -> Result<(), Error> {
        let mut bounded = Bounded {
            tcp: &self.tcp,
            until: Some(Instant::now() + self.timeout),
            cancelled: &never,
        };
        let mut stream = rustls::Stream::new(&mut self.tls, &mut bounded);
        stream.write_all(bytes).map_err(classify)?;
        stream.flush().map_err(classify)
    }

    /// The next frame, waited for up to the read timeout in all. Running out of time is an error `timed_out` knows;
    /// what was read so far is kept, so the next call goes on with the same frame.
    pub fn recv(&mut self) -> Result<ServerFrame, Error> {
        let until = self.read_timeout.map(|timeout| Instant::now() + timeout);
        self.recv_bounded(until, &never)
    }

    /// The next frame, waited for until `until` and no longer than shortly after `cancelled` starts to return true.
    /// However slowly the peer feeds a frame, the call ends by then, and what it read is kept as in `recv`.
    pub fn recv_until(&mut self, until: Instant, cancelled: &dyn Fn() -> bool) -> Result<ServerFrame, Error> {
        self.recv_bounded(Some(until), cancelled)
    }

    fn recv_bounded(&mut self, until: Option<Instant>, cancelled: &dyn Fn() -> bool) -> Result<ServerFrame, Error> {
        let mut bounded = Bounded {
            tcp: &self.tcp,
            until,
            cancelled,
        };
        let mut stream = rustls::Stream::new(&mut self.tls, &mut bounded);
        loop {
            if self.pending.len() >= 2 {
                let len = frame_len([self.pending[0], self.pending[1]]);
                if len == 0 || len > MAX_SERVER_FRAME {
                    return Err(Error::Protocol);
                }
                if self.pending.len() >= 2 + len {
                    let frame = ServerFrame::decode(&self.pending[2..2 + len]);
                    self.pending.drain(..2 + len);
                    return frame.ok_or(Error::Protocol);
                }
            }
            let mut chunk = [0u8; 4096];
            match stream.read(&mut chunk).map_err(classify)? {
                0 => return Err(Error::Closed),
                n => self.pending.extend_from_slice(&chunk[..n]),
            }
        }
    }

    /// Ends the TLS session and the connection.
    pub fn close(mut self) {
        self.tls.send_close_notify();
        let mut bounded = Bounded {
            tcp: &self.tcp,
            until: Some(Instant::now() + self.timeout),
            cancelled: &never,
        };
        let _ = self.tls.complete_io(&mut bounded);
        let _ = self.tcp.shutdown(std::net::Shutdown::Both);
    }
}

/// Whether `error` is a read that ran out of time, on either platform's spelling of it.
pub fn timed_out(error: &Error) -> bool {
    matches!(error, Error::Io(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut))
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;

    // A peer that takes the connection and then feeds one TLS handshake record byte by byte, never finishing it, for
    // `lasts`. Returns its address.
    fn dripping_peer(lasts: Duration) -> SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("address");
        std::thread::spawn(move || {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            // A handshake record of 16384 bytes: each byte keeps the client reading.
            let _ = stream.write_all(&[0x16, 0x03, 0x03, 0x40, 0x00]);
            let until = Instant::now() + lasts;
            while Instant::now() < until && stream.write_all(&[0]).is_ok() {
                std::thread::sleep(Duration::from_millis(20));
            }
        });
        addr
    }

    #[test]
    fn a_peer_that_drips_its_handshake_is_given_up_on_at_the_deadline() {
        let addr = dripping_peer(Duration::from_secs(5));
        let started = Instant::now();
        let result = Connection::connect(addr, &[7; SERVER_KEY_LEN], Duration::from_millis(300));
        assert!(matches!(&result, Err(e) if timed_out(e)), "{:?}", result.err());
        let took = started.elapsed();
        assert!(
            took >= Duration::from_millis(300) && took < Duration::from_secs(2),
            "{took:?}"
        );
    }

    #[test]
    fn a_cancelled_handshake_ends_without_waiting_for_the_deadline() {
        let addr = dripping_peer(Duration::from_secs(5));
        let cancelled = Arc::new(AtomicBool::new(false));
        let flag = cancelled.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            flag.store(true, Ordering::Relaxed);
        });
        let started = Instant::now();
        let result = Connection::connect_with(addr, &[7; SERVER_KEY_LEN], Duration::from_secs(30), &|| {
            cancelled.load(Ordering::Relaxed)
        });
        assert!(matches!(&result, Err(Error::Io(e)) if e.kind() == io::ErrorKind::ConnectionAborted));
        assert!(started.elapsed() < Duration::from_secs(2), "{:?}", started.elapsed());
    }
}
