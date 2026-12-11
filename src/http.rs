//! The HTTP endpoint for client files: TCP on the port `ServerHello` announces (the game's port number unless configured
//! apart), `GET /<resource>/<path>` of the files the running resources declared, served from the snapshot their hashes
//! were taken of, whole or from an offset (`Range: bytes=N-`).
//! The listener is `tcp::serve`. One request per connection, no listing, no other method; over the connection limits a
//! client gets `503` with `Retry-After`. Clients check every file against the manifest they got over the game session, so nothing here is
//! trusted by them. See docs/protocol/resources.md §Resource client files.

use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tracing::debug;

use crate::client_files::{ClientFileStore, MANIFEST_PATH};
use crate::tcp::{ConnectionRates, FIRST_BYTE, Slot, Slots, UNDECIDED, UNDECIDED_PER_IP, peer_key};

/// The request line and headers; a client sends a short GET.
const MAX_REQUEST_HEAD: usize = 4096;
const WRITE_CHUNK: usize = 16 * 1024;
/// What `503` asks a client to wait before it tries again; clients add their own jitter on top.
const RETRY_AFTER_SECS: u32 = 2;

/// The endpoint's limits. Fixed in the server; tests shorten the times.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Limits {
    /// Connections served at once, all and from one address, taken once the request head is in. A client fetches up to
    /// two files at a time. The files are in memory, so a slot costs a task and a socket: the total is high enough that
    /// holding every slot with slow downloads takes many addresses and a sizable stream of bytes.
    pub connections: usize,
    pub connections_per_ip: usize,
    /// Connections waiting for their request head, all and from one address; past either a connection is closed
    /// unanswered. A silent connection costs a place here, never one of the served.
    pub waiting: usize,
    pub waiting_per_ip: usize,
    /// New connections of one address: this many at once, then this many per second; one past it is answered `503`.
    /// A client opens a connection per file, so the burst takes a resource's files at once. A response that does not
    /// finish costs its address the time it held the slot beyond its bytes at `min_rate`, at this rate.
    pub connection_rate: (f32, f32),
    /// The `503` answers for the rate an address gets, at once and per second; past them a connection over the rate
    /// is closed unanswered. A client waits `Retry-After` between tries.
    pub refusal_rate: (f32, f32),
    /// The request head arrives within this.
    pub request: Duration,
    /// A peer that takes no chunk for this long is not reading: its slot goes back.
    pub write_stall: Duration,
    /// A response is done within `write_stall` plus its length at this rate, so a trickling reader cannot hold a slot
    /// forever; a client cut off there resumes from the offset it has.
    pub min_rate: usize,
}

impl Limits {
    pub(crate) const SERVER: Limits = Limits {
        connections: 256,
        connections_per_ip: 4,
        waiting: UNDECIDED,
        waiting_per_ip: UNDECIDED_PER_IP,
        connection_rate: (64.0, 64.0),
        refusal_rate: (16.0, 4.0),
        request: FIRST_BYTE,
        write_stall: Duration::from_secs(10),
        min_rate: 64 * 1024,
    };

    fn response_deadline(&self, len: usize) -> Duration {
        self.write_stall + Duration::from_secs_f64(len as f64 / self.min_rate as f64)
    }
}

/// What a request gets.
#[derive(Debug, PartialEq)]
pub(crate) enum Response {
    /// The file from byte `start`: `200` for 0 without a `Range`, else `206`.
    File {
        mime: &'static str,
        bytes: Arc<[u8]>,
        start: Option<usize>,
    },
    Status(u16, &'static str),
    /// `503` with `Retry-After`: over the connection limits.
    Busy,
    /// `416` for a file of this size.
    Unsatisfiable(usize),
}

// The one `Range` a client may send: `bytes=N-` with N inside the file. Anything else is refused, never ignored: a client
// that asked for an offset must not take the whole file as one.
fn range_start(value: &str, size: usize) -> Option<usize> {
    let (unit, spec) = value.trim().split_once('=')?;
    let digits = spec.strip_suffix('-')?;
    if !unit.eq_ignore_ascii_case("bytes") || digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let start: usize = digits.parse().ok()?;
    (start < size).then_some(start)
}

/// Decides the response to one request head.
pub(crate) fn respond(store: &ClientFileStore, head: &[u8]) -> Response {
    let Ok(text) = std::str::from_utf8(head) else {
        return Response::Status(400, "Bad Request");
    };
    let mut lines = text.split("\r\n");
    let line = lines.next().unwrap_or_default();
    let mut parts = line.split(' ');
    let (Some(method), Some(target), Some(version), None) = (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Response::Status(400, "Bad Request");
    };
    if version != "HTTP/1.1" && version != "HTTP/1.0" {
        return Response::Status(400, "Bad Request");
    }
    if method != "GET" {
        return Response::Status(405, "Method Not Allowed");
    }
    let mut ranges = lines
        .filter_map(|h| h.split_once(':'))
        .filter(|(name, _)| name.trim().eq_ignore_ascii_case("range"));
    let range = ranges.next().map(|(_, value)| value);
    let repeated = ranges.next().is_some();
    // Paths are plain lowercase ASCII: no query, no escapes, nothing to decode.
    let Some((resource, path)) = target.strip_prefix('/').and_then(|t| t.split_once('/')) else {
        return Response::Status(404, "Not Found");
    };
    let store = store.read().unwrap_or_else(|e| e.into_inner());
    let Some(res) = store.get(resource) else {
        return Response::Status(404, "Not Found");
    };
    let (mime, bytes) = if path == MANIFEST_PATH {
        ("application/octet-stream", res.manifest.clone())
    } else {
        let Some(file) = res.file(path) else {
            return Response::Status(404, "Not Found");
        };
        (file.mime, file.bytes.clone())
    };
    let start = match range {
        None => None,
        Some(value) => match range_start(value, bytes.len()) {
            Some(start) if !repeated => Some(start),
            _ => return Response::Unsatisfiable(bytes.len()),
        },
    };
    Response::File { mime, bytes, start }
}

/// Takes accepted TCP connections as client file requests.
#[derive(Clone)]
pub struct Acceptor {
    store: ClientFileStore,
    limits: Limits,
    slots: Arc<Mutex<Slots>>,
    waiting: Arc<Mutex<Slots>>,
    rates: Arc<Mutex<ConnectionRates>>,
    refusals: Arc<Mutex<ConnectionRates>>,
}

impl Acceptor {
    pub fn new(store: ClientFileStore) -> Acceptor {
        Acceptor::with(store, Limits::SERVER)
    }

    pub(crate) fn with(store: ClientFileStore, limits: Limits) -> Acceptor {
        Acceptor {
            store,
            limits,
            slots: Arc::new(Mutex::new(Slots::default())),
            waiting: Arc::new(Mutex::new(Slots::default())),
            rates: Arc::new(Mutex::new(ConnectionRates::default())),
            refusals: Arc::new(Mutex::new(ConnectionRates::default())),
        }
    }

    /// Serves `stream` on a task of its own: its request is read in a waiting place, then served in a slot or, over the
    /// connection limits or the address's rate, answered `503`. Past the waiting places, or over the rate past the
    /// address's `503` answers, it is closed.
    pub fn accept(&self, stream: TcpStream, addr: SocketAddr) {
        let limits = self.limits;
        let peer = peer_key(addr.ip());
        let Some(waiting) = Slot::take(&self.waiting, peer, limits.waiting, limits.waiting_per_ip) else {
            debug!(from = %addr, "http connection over the waiting limit - closed");
            return;
        };
        let now = Instant::now();
        let in_rate = self
            .rates
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .allow(peer, limits.connection_rate, now);
        if !in_rate
            && !self
                .refusals
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .allow(peer, limits.refusal_rate, now)
        {
            debug!(from = %addr, "http connections too often - closed");
            return;
        }
        let this = self.clone();
        tokio::spawn(async move {
            if let Err(e) = this.serve(stream, peer, waiting, in_rate).await {
                debug!(from = %addr, "http connection ended: {e}");
            }
        });
    }

    async fn serve(&self, mut stream: TcpStream, peer: IpAddr, waiting: Slot, in_rate: bool) -> std::io::Result<()> {
        let limits = &self.limits;
        let head = match tokio::time::timeout(limits.request, read_head(&mut stream)).await {
            Ok(head) => head?,
            Err(_) => return Ok(()),
        };
        // The request is read before any answer: a socket closed with unread bytes resets, and the client could lose
        // the answer with it. An answer without a slot keeps the waiting place until it is written.
        let mut sent = 0;
        let Some(head) = head else {
            return answer(stream, Response::Status(400, "Bad Request"), limits, &mut sent)
                .await
                .map(drop);
        };
        let slot = in_rate
            .then(|| Slot::take(&self.slots, peer, limits.connections, limits.connections_per_ip))
            .flatten();
        let Some(_slot) = slot else {
            debug!(from = %peer, "http connection over the limits - 503");
            return answer(stream, Response::Busy, limits, &mut sent).await.map(drop);
        };
        drop(waiting);
        let started = Instant::now();
        let result = answer(stream, respond(&self.store, &head), limits, &mut sent).await;
        if !matches!(result, Ok(true)) {
            // A slot held without downloading is paid for with the address's admissions: stalls cannot hold the slots
            // for nothing. `sent` counts what the socket buffers took too, so a stall is charged whole on its own.
            let stalled = matches!(&result, Err(e) if e.kind() == std::io::ErrorKind::TimedOut);
            let unpaid = (started.elapsed().as_secs_f32() - sent as f32 / limits.min_rate as f32).max(if stalled {
                limits.write_stall.as_secs_f32()
            } else {
                0.0
            });
            if unpaid > 0.0 {
                let rate = limits.connection_rate;
                self.rates
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .spend(peer, rate, unpaid * rate.1, Instant::now());
            }
        }
        result.map(drop)
    }
}

async fn read_head(stream: &mut TcpStream) -> std::io::Result<Option<Vec<u8>>> {
    let mut head = Vec::with_capacity(512);
    let mut buf = [0u8; 1024];
    loop {
        let n = stream.read(&mut buf).await?;
        if n == 0 {
            return Ok(None);
        }
        head.extend_from_slice(&buf[..n]);
        if let Some(end) = head.windows(4).position(|w| w == b"\r\n\r\n") {
            head.truncate(end);
            return Ok(Some(head));
        }
        if head.len() > MAX_REQUEST_HEAD {
            return Ok(None);
        }
    }
}

// Writes `response` and closes; true when it was written whole, false when its deadline cut it. `sent` counts the body
// bytes the peer took.
async fn answer(mut stream: TcpStream, response: Response, limits: &Limits, sent: &mut usize) -> std::io::Result<bool> {
    let (header, body) = match response {
        Response::File { mime, bytes, start } => {
            let len = bytes.len();
            let header = match start {
                None => format!("HTTP/1.1 200 OK\r\nContent-Length: {len}\r\n"),
                Some(from) => format!(
                    "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {from}-{}/{len}\r\nContent-Length: {}\r\n",
                    len - 1,
                    len - from
                ),
            };
            let header = format!(
                "{header}Content-Type: {mime}\r\nAccept-Ranges: bytes\r\nCache-Control: no-store\r\n\
                 X-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n"
            );
            (header, Some((bytes, start.unwrap_or(0))))
        }
        Response::Status(code, reason) => (
            format!("HTTP/1.1 {code} {reason}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"),
            None,
        ),
        Response::Busy => (
            format!(
                "HTTP/1.1 503 Service Unavailable\r\nRetry-After: {RETRY_AFTER_SECS}\r\nContent-Length: 0\r\n\
                 Connection: close\r\n\r\n"
            ),
            None,
        ),
        Response::Unsatisfiable(len) => (
            format!(
                "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{len}\r\nContent-Length: 0\r\n\
                 Connection: close\r\n\r\n"
            ),
            None,
        ),
    };
    let len = body.as_ref().map_or(0, |(bytes, from)| bytes.len() - from);
    let write = async {
        tokio::time::timeout(limits.write_stall, stream.write_all(header.as_bytes()))
            .await
            .map_err(|_| std::io::Error::from(std::io::ErrorKind::TimedOut))??;
        if let Some((bytes, from)) = &body {
            for chunk in bytes[*from..].chunks(WRITE_CHUNK) {
                tokio::time::timeout(limits.write_stall, stream.write_all(chunk))
                    .await
                    .map_err(|_| std::io::Error::from(std::io::ErrorKind::TimedOut))??;
                *sent += chunk.len();
            }
        }
        stream.shutdown().await
    };
    match tokio::time::timeout(limits.response_deadline(len), write).await {
        Ok(result) => result.map(|()| true),
        Err(_) => Ok(false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client_files::ClientResource;
    use tokio::net::{TcpListener, TcpSocket};

    const BIG: usize = 4 * 1024 * 1024;

    fn store() -> ClientFileStore {
        let res = ClientResource::from_files(
            "ui_test",
            1,
            vec![
                ("index.html".into(), b"<html></html>".to_vec()),
                ("js/app.js".into(), b"1".to_vec()),
                ("models/ship.glb".into(), b"glTF".to_vec()),
                ("big.png".into(), (0..BIG).map(|i| (i % 251) as u8).collect()),
            ],
        )
        .unwrap();
        let store = ClientFileStore::default();
        store.write().unwrap().insert("ui_test".into(), Arc::new(res));
        store
    }

    fn file(start: Option<usize>, body: &[u8]) -> Response {
        Response::File {
            mime: "text/html; charset=utf-8",
            bytes: Arc::from(body),
            start,
        }
    }

    #[test]
    fn a_declared_file_of_a_running_resource_is_served() {
        let store = store();
        match respond(&store, b"GET /ui_test/js/app.js HTTP/1.1\r\nHost: x") {
            Response::File { mime, bytes, start } => {
                assert_eq!(mime, "text/javascript; charset=utf-8");
                assert_eq!(&*bytes, b"1");
                assert_eq!(start, None);
            }
            other => panic!("{other:?}"),
        }
        match respond(&store, b"GET /ui_test/models/ship.glb HTTP/1.1") {
            Response::File { mime, .. } => assert_eq!(mime, "model/gltf-binary"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn the_manifest_of_a_running_resource_is_served_as_announced() {
        let store = store();
        let res = store.read().unwrap()["ui_test"].clone();
        match respond(&store, b"GET /ui_test/manifest HTTP/1.1") {
            Response::File { mime, bytes, start } => {
                assert_eq!(mime, "application/octet-stream");
                assert_eq!(&*bytes, &*res.manifest);
                assert_eq!(start, None);
                let entries = crate::protocol::read_client_manifest(&bytes).expect("a manifest");
                let paths: Vec<&str> = entries.iter().map(|e| e.0).collect();
                assert_eq!(paths, ["index.html", "js/app.js", "models/ship.glb", "big.png"]);
                assert_eq!(entries[1].2, res.files[1].sha256);
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn everything_else_is_refused() {
        let store = store();
        for (head, code) in [
            (&b"GET /ui_test/missing.js HTTP/1.1"[..], 404),
            (b"GET /other/index.html HTTP/1.1", 404),
            (b"GET /ui_test/../ui_test/index.html HTTP/1.1", 404),
            (b"GET /ui_test/index.html?x=1 HTTP/1.1", 404),
            (b"GET /ui_test/ HTTP/1.1", 404),
            (b"GET / HTTP/1.1", 404),
            (b"GET /ui_test/missing.js HTTP/1.1\r\nRange: bytes=0-", 404),
            (b"POST /ui_test/index.html HTTP/1.1", 405),
            (b"GET /ui_test/index.html HTTP/2", 400),
            (b"GET /ui_test/index.html", 400),
            (b"\xff\xfe", 400),
        ] {
            assert_eq!(
                respond(&store, head),
                Response::Status(
                    code,
                    match code {
                        404 => "Not Found",
                        405 => "Method Not Allowed",
                        _ => "Bad Request",
                    }
                ),
                "{}",
                String::from_utf8_lossy(head)
            );
        }
    }

    #[test]
    fn a_range_from_an_offset_inside_the_file_is_served_from_there() {
        let store = store();
        for (head, start) in [
            (&b"GET /ui_test/index.html HTTP/1.1\r\nRange: bytes=0-"[..], 0),
            (b"GET /ui_test/index.html HTTP/1.1\r\nHost: x\r\nrange:  bytes=6-  ", 6),
            (b"GET /ui_test/index.html HTTP/1.1\r\nRANGE: Bytes=12-", 12),
            (b"GET /ui_test/index.html HTTP/1.1\r\nRange: bytes=0006-", 6),
        ] {
            assert_eq!(
                respond(&store, head),
                file(Some(start), b"<html></html>"),
                "{}",
                String::from_utf8_lossy(head)
            );
        }
    }

    #[test]
    fn any_other_range_is_unsatisfiable() {
        let store = store();
        for range in [
            "bytes=13-",
            "bytes=99999999999999999999999-",
            "bytes=0-4",
            "bytes=-5",
            "bytes=0-,5-",
            "bytes=2-, 5-",
            "bytes=",
            "bytes=-",
            "bytes=+1-",
            "bytes = 1-",
            "items=1-",
            "bytes=1",
            "garbage",
            "",
        ] {
            let head = format!("GET /ui_test/index.html HTTP/1.1\r\nRange: {range}");
            assert_eq!(respond(&store, head.as_bytes()), Response::Unsatisfiable(13), "{range}");
        }
        let twice = b"GET /ui_test/index.html HTTP/1.1\r\nRange: bytes=1-\r\nRange: bytes=1-";
        assert_eq!(respond(&store, twice), Response::Unsatisfiable(13));
    }

    #[test]
    fn the_response_deadline_grows_with_the_length() {
        let limits = Limits::SERVER;
        // 4 MiB at the floor rate is about 75 s: a reader that holds a slot that long takes the file at a client's
        // speed, and a client cut off there resumes.
        let big = limits.response_deadline(BIG);
        assert!(
            big > Duration::from_secs(60) && big < Duration::from_secs(90),
            "{big:?}"
        );
        assert_eq!(limits.response_deadline(0), limits.write_stall);
    }

    const INDEX: &str = "GET /ui_test/index.html HTTP/1.1\r\n\r\n";
    /// Another loopback address: the server counts it apart from 127.0.0.1.
    const OTHER: [u8; 4] = [127, 0, 0, 2];

    async fn start(limits: Limits) -> SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(crate::tcp::serve(listener, Some(Acceptor::with(store(), limits)), None));
        addr
    }

    async fn connect_from(from: [u8; 4], addr: SocketAddr, recv_buffer: Option<u32>) -> TcpStream {
        let socket = TcpSocket::new_v4().unwrap();
        if let Some(size) = recv_buffer {
            socket.set_recv_buffer_size(size).unwrap();
        }
        socket.bind(SocketAddr::from((from, 0))).unwrap();
        socket.connect(addr).await.unwrap()
    }

    // The whole reply; empty for a connection closed unanswered.
    async fn get_from(from: [u8; 4], addr: SocketAddr, request: &str) -> Vec<u8> {
        let mut stream = connect_from(from, addr, None).await;
        let _ = stream.write_all(request.as_bytes()).await;
        let mut reply = Vec::new();
        let _ = stream.read_to_end(&mut reply).await;
        reply
    }

    async fn get(addr: SocketAddr, request: &str) -> Vec<u8> {
        get_from([127, 0, 0, 1], addr, request).await
    }

    fn status(reply: &[u8]) -> String {
        let line = reply.split(|&b| b == b'\r').next().unwrap_or_default();
        String::from_utf8_lossy(line).into_owned()
    }

    fn split(reply: &[u8]) -> (String, &[u8]) {
        let end = reply.windows(4).position(|w| w == b"\r\n\r\n").expect("a whole head") + 4;
        (String::from_utf8(reply[..end].to_vec()).unwrap(), &reply[end..])
    }

    #[tokio::test]
    async fn a_file_goes_over_tcp() {
        let addr = start(Limits::SERVER).await;
        let reply = get(addr, "GET /ui_test/index.html HTTP/1.1\r\nHost: x\r\n\r\n").await;
        let (head, body) = split(&reply);
        assert!(head.starts_with("HTTP/1.1 200 OK\r\n"), "{head}");
        assert!(head.contains("Content-Length: 13\r\n"));
        assert_eq!(body, b"<html></html>");
    }

    #[tokio::test]
    async fn a_range_goes_over_tcp_as_206() {
        let addr = start(Limits::SERVER).await;
        let reply = get(addr, "GET /ui_test/index.html HTTP/1.1\r\nRange: bytes=6-\r\n\r\n").await;
        let (head, body) = split(&reply);
        assert!(head.starts_with("HTTP/1.1 206 Partial Content\r\n"), "{head}");
        assert!(head.contains("Content-Range: bytes 6-12/13\r\n"), "{head}");
        assert!(head.contains("Content-Length: 7\r\n"), "{head}");
        assert_eq!(body, b"</html>");

        let reply = get(addr, "GET /ui_test/index.html HTTP/1.1\r\nRange: bytes=13-\r\n\r\n").await;
        let (head, body) = split(&reply);
        assert!(head.starts_with("HTTP/1.1 416 Range Not Satisfiable\r\n"), "{head}");
        assert!(head.contains("Content-Range: bytes */13\r\n"), "{head}");
        assert!(body.is_empty());
    }

    #[tokio::test]
    async fn silent_connections_hold_no_slot_and_lose_their_place() {
        // The listener takes connections in the order they were made, so the places fill without waiting; the request
        // time only has to outlast the checks below on a loaded machine.
        let limits = Limits {
            waiting_per_ip: 6,
            request: Duration::from_secs(2),
            ..Limits::SERVER
        };
        let addr = start(limits).await;
        // More silent connections than the address has slots: its requests are still served.
        let mut silent = Vec::new();
        for _ in 0..5 {
            silent.push(TcpStream::connect(addr).await.unwrap());
        }
        assert_eq!(status(&get(addr, INDEX).await), "HTTP/1.1 200 OK");
        // Past the address's waiting places a connection is closed unanswered; another address is served.
        silent.push(TcpStream::connect(addr).await.unwrap());
        assert!(get(addr, INDEX).await.is_empty());
        assert_eq!(status(&get_from(OTHER, addr, INDEX).await), "HTTP/1.1 200 OK");
        // A silent connection is closed when its request time is over, and its place goes back.
        for mut stream in silent {
            let mut byte = [0u8; 1];
            let read = tokio::time::timeout(Duration::from_secs(10), stream.read(&mut byte)).await;
            assert!(matches!(read, Ok(Ok(0) | Err(_))), "{read:?}");
        }
        assert_eq!(status(&get(addr, INDEX).await), "HTTP/1.1 200 OK");
    }

    #[tokio::test]
    async fn a_slow_reader_is_cut_at_its_deadline_and_holds_only_its_own_slots() {
        let limits = Limits {
            connections_per_ip: 1,
            write_stall: Duration::from_millis(600),
            min_rate: usize::MAX,
            ..Limits::SERVER
        };
        let addr = start(limits).await;
        let mut slow = connect_from([127, 0, 0, 1], addr, Some(4096)).await;
        slow.write_all(b"GET /ui_test/big.png HTTP/1.1\r\n\r\n").await.unwrap();
        // It reads, but at a trickle: no write stalls, only the deadline of the whole response ends it.
        let reader = tokio::spawn(async move {
            let (mut got, mut buf) = (0usize, [0u8; 2048]);
            while let Ok(n @ 1..) = slow.read(&mut buf).await {
                got += n;
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            got
        });
        tokio::time::sleep(Duration::from_millis(150)).await;
        // Its address has no other slot meanwhile; another address is served.
        let reply = get(addr, INDEX).await;
        let (head, body) = split(&reply);
        assert!(head.starts_with("HTTP/1.1 503 Service Unavailable\r\n"), "{head}");
        assert!(head.contains(&format!("Retry-After: {RETRY_AFTER_SECS}\r\n")), "{head}");
        assert!(body.is_empty());
        assert_eq!(status(&get_from(OTHER, addr, INDEX).await), "HTTP/1.1 200 OK");
        // Past the deadline the slot is back, whatever the reader still has to drain.
        tokio::time::sleep(Duration::from_millis(700)).await;
        assert_eq!(status(&get(addr, INDEX).await), "HTTP/1.1 200 OK");
        let got = tokio::time::timeout(Duration::from_secs(60), reader)
            .await
            .unwrap()
            .unwrap();
        assert!(got < BIG, "{got} bytes");
    }

    #[tokio::test]
    async fn a_stalled_response_costs_its_address_the_time_it_held_the_slot() {
        // The floor rate of the server: what the socket buffers took before the stall does not pay for it.
        let limits = Limits {
            write_stall: Duration::from_millis(1000),
            connection_rate: (2.0, 2.0),
            ..Limits::SERVER
        };
        let addr = start(limits).await;
        let mut stalled = connect_from([127, 0, 0, 1], addr, Some(4096)).await;
        stalled
            .write_all(b"GET /ui_test/big.png HTTP/1.1\r\n\r\n")
            .await
            .unwrap();
        // Cut after a second without progress: the second at 2 per second takes the budget the address had.
        tokio::time::sleep(Duration::from_millis(1300)).await;
        assert_eq!(status(&get(addr, INDEX).await), "HTTP/1.1 503 Service Unavailable");
        assert_eq!(status(&get_from(OTHER, addr, INDEX).await), "HTTP/1.1 200 OK");
        tokio::time::sleep(Duration::from_millis(600)).await;
        assert_eq!(status(&get(addr, INDEX).await), "HTTP/1.1 200 OK");
    }

    #[tokio::test]
    async fn a_reader_that_stops_reading_loses_its_slot() {
        let limits = Limits {
            connections_per_ip: 1,
            write_stall: Duration::from_millis(200),
            min_rate: usize::MAX,
            ..Limits::SERVER
        };
        let addr = start(limits).await;
        let mut stalled = connect_from([127, 0, 0, 1], addr, Some(4096)).await;
        stalled
            .write_all(b"GET /ui_test/big.png HTTP/1.1\r\n\r\n")
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(800)).await;
        // The slot went back: the address's one connection is served again.
        assert_eq!(status(&get(addr, INDEX).await), "HTTP/1.1 200 OK");
        // And the stalled reader never got the whole file.
        let mut reply = Vec::new();
        let _ = stalled.read_to_end(&mut reply).await;
        assert!(reply.len() < BIG, "{} bytes", reply.len());
    }

    #[tokio::test]
    async fn an_address_that_connects_too_often_gets_503_and_another_does_not() {
        let limits = Limits {
            connection_rate: (3.0, 0.5),
            ..Limits::SERVER
        };
        let addr = start(limits).await;
        for _ in 0..3 {
            assert_eq!(status(&get(addr, INDEX).await), "HTTP/1.1 200 OK");
        }
        let reply = get(addr, INDEX).await;
        assert_eq!(status(&reply), "HTTP/1.1 503 Service Unavailable");
        assert!(
            split(&reply)
                .0
                .contains(&format!("Retry-After: {RETRY_AFTER_SECS}\r\n"))
        );
        assert_eq!(status(&get_from(OTHER, addr, INDEX).await), "HTTP/1.1 200 OK");
        // The budget refills.
        tokio::time::sleep(Duration::from_millis(2100)).await;
        assert_eq!(status(&get(addr, INDEX).await), "HTTP/1.1 200 OK");
    }

    #[tokio::test]
    async fn past_its_503_answers_an_address_over_the_rate_is_closed() {
        let limits = Limits {
            connection_rate: (1.0, 0.1),
            refusal_rate: (2.0, 0.1),
            ..Limits::SERVER
        };
        let addr = start(limits).await;
        assert_eq!(status(&get(addr, INDEX).await), "HTTP/1.1 200 OK");
        for _ in 0..2 {
            assert_eq!(status(&get(addr, INDEX).await), "HTTP/1.1 503 Service Unavailable");
        }
        assert!(get(addr, INDEX).await.is_empty());
        assert_eq!(status(&get_from(OTHER, addr, INDEX).await), "HTTP/1.1 200 OK");
    }

    // A client like the game's: on 503 or a cut it waits and resumes from the bytes it has.
    async fn fetch_all(addr: SocketAddr, seed: u64) -> Vec<u8> {
        let mut have: Vec<u8> = Vec::new();
        let mut wait = seed % 7;
        loop {
            let request = if have.is_empty() {
                "GET /ui_test/big.png HTTP/1.1\r\n\r\n".to_string()
            } else {
                format!("GET /ui_test/big.png HTTP/1.1\r\nRange: bytes={}-\r\n\r\n", have.len())
            };
            if let Ok(mut stream) = TcpStream::connect(addr).await
                && stream.write_all(request.as_bytes()).await.is_ok()
            {
                let mut reply = Vec::new();
                let _ = stream.read_to_end(&mut reply).await;
                if let Some(end) = reply.windows(4).position(|w| w == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&reply[..end]).into_owned();
                    let body = &reply[end + 4..];
                    if head.starts_with("HTTP/1.1 200") {
                        have = body.to_vec();
                    } else if head.starts_with("HTTP/1.1 206") {
                        have.extend_from_slice(body);
                    }
                    if have.len() == BIG {
                        return have;
                    }
                }
            }
            wait = (wait * 31 + seed) % 20 + 5;
            tokio::time::sleep(Duration::from_millis(wait)).await;
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn many_clients_behind_one_address_all_get_the_file() {
        let addr = start(Limits::SERVER).await;
        let clients: Vec<_> = (0..120u64).map(|i| tokio::spawn(fetch_all(addr, i))).collect();
        let expected: Vec<u8> = (0..BIG).map(|i| (i % 251) as u8).collect();
        for client in clients {
            let got = tokio::time::timeout(Duration::from_secs(120), client)
                .await
                .expect("every client gets the file in time")
                .unwrap();
            assert!(got == expected);
        }
    }
}
