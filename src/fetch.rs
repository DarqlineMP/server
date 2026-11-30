//! Outbound HTTPS requests of resources (ADR 0076). `dlmp.http` starts a request here and gets its answer in a later
//! server step; the requests run on a runtime of their own, off the server loop. Only HTTPS, only to public addresses:
//! the addresses a name resolves to are checked before the connection, so no name leads into the server's own network.
//! HTTP/1.1, one request per connection, redirects are not followed.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs};
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::sync::Semaphore;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::task::AbortHandle;
use tokio_rustls::TlsConnector;
use tokio_rustls::rustls::pki_types::ServerName;
use tokio_rustls::rustls::{self, ClientConfig, RootCertStore};

/// Requests of one resource waiting for their answer.
pub const MAX_PENDING: usize = 16;
pub const MAX_URL_LEN: usize = 2048;
/// Headers a resource sets on one request.
pub const MAX_HEADERS: usize = 32;
/// Bytes of one request header, name and value.
pub const MAX_HEADER_LEN: usize = 4096;
pub const MAX_REQUEST_BODY: usize = 1024 * 1024;
/// Bytes of the response's status line and headers, and separately of its trailer.
pub const MAX_RESPONSE_HEAD: usize = 32 * 1024;
pub const MAX_RESPONSE_HEADERS: usize = 100;
pub const MAX_RESPONSE_BODY: usize = 4 * 1024 * 1024;
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(10);
pub const MAX_TIMEOUT: Duration = Duration::from_secs(60);
/// Name lookups running at once, also those a timed-out or aborted request left behind; each holds a blocking thread.
const MAX_RESOLVERS: usize = 16;
const MAX_CHUNK_LINE: usize = 1024;
/// Headers the server writes itself: they frame the message on the connection.
const RESERVED_HEADERS: [&str; 10] = [
    "host",
    "content-length",
    "transfer-encoding",
    "connection",
    "keep-alive",
    "upgrade",
    "te",
    "trailer",
    "expect",
    "proxy-connection",
];
const CUT_SHORT: &str = "the connection closed before the response ended";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Get,
    Head,
    Post,
    Put,
    Patch,
    Delete,
}

impl Method {
    fn parse(text: &str) -> Option<Method> {
        Some(match text {
            "GET" => Method::Get,
            "HEAD" => Method::Head,
            "POST" => Method::Post,
            "PUT" => Method::Put,
            "PATCH" => Method::Patch,
            "DELETE" => Method::Delete,
            _ => return None,
        })
    }

    fn as_str(self) -> &'static str {
        match self {
            Method::Get => "GET",
            Method::Head => "HEAD",
            Method::Post => "POST",
            Method::Put => "PUT",
            Method::Patch => "PATCH",
            Method::Delete => "DELETE",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Host {
    /// Lowercase.
    Name(String),
    Ip(IpAddr),
}

/// An `https://` URL: host, port and the request target (path and query; the fragment is dropped).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Url {
    host: Host,
    port: u16,
    target: String,
}

impl Url {
    pub fn parse(text: &str) -> Result<Url, String> {
        if text.len() > MAX_URL_LEN {
            return Err(format!("the URL is over {MAX_URL_LEN} bytes"));
        }
        let rest = text
            .get(..8)
            .filter(|scheme| scheme.eq_ignore_ascii_case("https://"))
            .map(|_| &text[8..])
            .ok_or("the URL must start with https://")?;
        let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let (authority, tail) = rest.split_at(end);
        if authority.contains('@') {
            return Err("a URL with user info is not supported".into());
        }
        let (host, port) = match authority.strip_prefix('[') {
            Some(bracketed) => {
                let (ip, after) = bracketed.split_once(']').ok_or("the URL has an unclosed [")?;
                let ip: Ipv6Addr = ip.parse().map_err(|_| format!("'{ip}' is not an IPv6 address"))?;
                (Host::Ip(IpAddr::V6(ip)), port_of(after)?)
            }
            None => {
                let (name, port) = authority.split_at(authority.find(':').unwrap_or(authority.len()));
                (host_of(name)?, port_of(port)?)
            }
        };
        let tail = tail.split('#').next().unwrap_or_default();
        let target = match tail.as_bytes().first() {
            None => "/".to_string(),
            Some(b'?') => format!("/{tail}"),
            Some(_) => tail.to_string(),
        };
        if !target.bytes().all(|b| b.is_ascii_graphic()) {
            return Err("the URL's path and query must be percent-encoded ASCII".into());
        }
        Ok(Url { host, port, target })
    }

    /// The host as the URL names it, for errors and the log; the path and query may hold secrets and stay out.
    pub fn host_text(&self) -> String {
        match &self.host {
            Host::Name(name) => name.clone(),
            Host::Ip(IpAddr::V4(ip)) => ip.to_string(),
            Host::Ip(IpAddr::V6(ip)) => format!("[{ip}]"),
        }
    }

    fn host_header(&self) -> String {
        match self.port {
            443 => self.host_text(),
            port => format!("{}:{port}", self.host_text()),
        }
    }

    fn server_name(&self) -> Result<ServerName<'static>, String> {
        match &self.host {
            Host::Name(name) => ServerName::try_from(name.clone()).map_err(|_| format!("'{name}' is not a host name")),
            Host::Ip(ip) => Ok(ServerName::IpAddress((*ip).into())),
        }
    }
}

// `:port` or nothing.
fn port_of(after: &str) -> Result<u16, String> {
    if after.is_empty() {
        return Ok(443);
    }
    let digits = after.strip_prefix(':').ok_or("the URL's host ends with junk")?;
    if digits.is_empty() || digits.len() > 5 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!("'{digits}' is not a port"));
    }
    match digits.parse::<u16>() {
        Ok(port) if port > 0 => Ok(port),
        _ => Err(format!("'{digits}' is not a port")),
    }
}

// A dotted IPv4 address, or a DNS name of letters, digits and hyphens (an internationalized name in its `xn--` form).
fn host_of(name: &str) -> Result<Host, String> {
    if let Ok(ip) = name.parse::<Ipv4Addr>() {
        return Ok(Host::Ip(IpAddr::V4(ip)));
    }
    let valid = !name.is_empty()
        && name.len() <= 253
        && name.split('.').all(|label| {
            (1..=63).contains(&label.len()) && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        });
    if !valid {
        return Err(format!("'{name}' is not a host name"));
    }
    Ok(Host::Name(name.to_ascii_lowercase()))
}

/// Whether `ip` is an address on the public internet. Loopback, private, link-local (cloud metadata among them),
/// shared, multicast, documentation and reserved ranges are not; an IPv4 address mapped into IPv6 is judged as IPv4.
pub fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => public_v4(v4),
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => public_v4(v4),
            None => public_v6(v6),
        },
    }
}

fn public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    let special = a == 0
        || a == 10
        || a == 127
        || a >= 224
        || (a == 100 && (b & 0xC0) == 64)
        || (a == 169 && b == 254)
        || (a == 172 && (b & 0xF0) == 16)
        || (a == 192 && b == 0 && (c == 0 || c == 2))
        || (a == 192 && b == 88 && c == 99)
        || (a == 192 && b == 168)
        || (a == 198 && (b & 0xFE) == 18)
        || (a == 198 && b == 51 && c == 100)
        || (a == 203 && b == 0 && c == 113);
    !special
}

// Global unicast (2000::/3) without the IETF protocol block (Teredo among it), documentation and 6to4.
fn public_v6(ip: Ipv6Addr) -> bool {
    let s = ip.segments();
    (s[0] & 0xE000) == 0x2000
        && !(s[0] == 0x2001 && s[1] < 0x0200)
        && !(s[0] == 0x2001 && s[1] == 0x0DB8)
        && s[0] != 0x2002
        && (s[0] & 0xFFF0) != 0x3FF0
}

/// A request a resource asked for, checked.
#[derive(Debug)]
pub struct Request {
    method: Method,
    url: Url,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    timeout: Duration,
}

impl Request {
    /// Checks what a resource asked for: `method` in capitals, the default timeout when `timeout` (seconds) is None.
    pub fn new(
        method: &str,
        url: &str,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
        timeout: Option<f64>,
    ) -> Result<Request, String> {
        let method = Method::parse(method)
            .ok_or_else(|| format!("method '{method}' is not GET, HEAD, POST, PUT, PATCH or DELETE"))?;
        let url = Url::parse(url)?;
        if headers.len() > MAX_HEADERS {
            return Err(format!("a request takes at most {MAX_HEADERS} headers"));
        }
        for (i, (name, value)) in headers.iter().enumerate() {
            check_header(name, value)?;
            if headers[..i].iter().any(|(other, _)| other.eq_ignore_ascii_case(name)) {
                return Err(format!("header '{name}' is set twice"));
            }
        }
        if body.len() > MAX_REQUEST_BODY {
            return Err(format!("the body is over {} KiB", MAX_REQUEST_BODY / 1024));
        }
        if !body.is_empty() && matches!(method, Method::Get | Method::Head) {
            return Err(format!("a {} request has no body", method.as_str()));
        }
        let timeout = match timeout {
            None => DEFAULT_TIMEOUT,
            Some(secs) if secs > 0.0 && secs <= MAX_TIMEOUT.as_secs_f64() => Duration::from_secs_f64(secs),
            Some(_) => {
                return Err(format!(
                    "timeout must be over 0 and at most {} seconds",
                    MAX_TIMEOUT.as_secs()
                ));
            }
        };
        Ok(Request {
            method,
            url,
            headers,
            body,
            timeout,
        })
    }

    pub fn host_text(&self) -> String {
        self.url.host_text()
    }

    // The request line and headers. The server frames the message: one request, then the connection closes.
    fn head(&self) -> String {
        let mut head = format!(
            "{} {} HTTP/1.1\r\nHost: {}\r\n",
            self.method.as_str(),
            self.url.target,
            self.url.host_header()
        );
        if !self
            .headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("user-agent"))
        {
            head.push_str(concat!(
                "User-Agent: DarqlineMP-server/",
                env!("CARGO_PKG_VERSION"),
                "\r\n"
            ));
        }
        for (name, value) in &self.headers {
            head.push_str(&format!("{name}: {value}\r\n"));
        }
        if !self.body.is_empty() || matches!(self.method, Method::Post | Method::Put | Method::Patch) {
            head.push_str(&format!("Content-Length: {}\r\n", self.body.len()));
        }
        head.push_str("Connection: close\r\n\r\n");
        head
    }
}

fn is_token(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
}

fn check_header(name: &str, value: &str) -> Result<(), String> {
    if !is_token(name) {
        return Err(format!("'{name}' is not a header name"));
    }
    if name.len() + value.len() > MAX_HEADER_LEN {
        return Err(format!("header '{name}' is over {MAX_HEADER_LEN} bytes"));
    }
    if RESERVED_HEADERS.iter().any(|r| r.eq_ignore_ascii_case(name)) {
        return Err(format!("header '{name}' is set by the server"));
    }
    if !value.bytes().all(|b| b == b'\t' || (b' '..=b'~').contains(&b)) {
        return Err(format!("header '{name}' must be printable ASCII"));
    }
    Ok(())
}

/// A response, whatever its status. Header names are lowercase; repeated headers are joined with `, `. Values are the
/// bytes the server sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, Vec<u8>)>,
    pub body: Vec<u8>,
}

impl Response {
    fn header(&self, name: &str) -> Option<&[u8]> {
        self.headers.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_slice())
    }
}

/// The answer to the request started under `ticket`: the response, or why there is none.
#[derive(Debug)]
pub struct Done {
    pub ticket: u64,
    pub result: Result<Response, String>,
}

/// Runs the requests on a runtime of its own; dropping it drops the requests still running.
pub struct Fetcher {
    runtime: Option<tokio::runtime::Runtime>,
    answers: UnboundedSender<Done>,
    tls: TlsConnector,
    resolvers: Arc<Semaphore>,
    /// Off only in tests, whose servers listen on loopback.
    public_only: bool,
}

impl Fetcher {
    /// The fetcher with the web's root certificates, and the stream of its answers for the server loop.
    pub fn start() -> Result<(Fetcher, UnboundedReceiver<Done>), String> {
        Fetcher::with(webpki_roots::TLS_SERVER_ROOTS.iter().cloned().collect(), true)
    }

    fn with(roots: RootCertStore, public_only: bool) -> Result<(Fetcher, UnboundedReceiver<Done>), String> {
        let mut config = ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_safe_default_protocol_versions()
            .map_err(|e| format!("HTTP client TLS: {e}"))?
            .with_root_certificates(roots)
            .with_no_client_auth();
        config.alpn_protocols = vec![b"http/1.1".to_vec()];
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .max_blocking_threads(MAX_RESOLVERS)
            .thread_name("http")
            .enable_io()
            .enable_time()
            .build()
            .map_err(|e| format!("HTTP client runtime: {e}"))?;
        let (answers, rx) = unbounded_channel();
        let fetcher = Fetcher {
            runtime: Some(runtime),
            answers,
            tls: TlsConnector::from(Arc::new(config)),
            resolvers: Arc::new(Semaphore::new(MAX_RESOLVERS)),
            public_only,
        };
        Ok((fetcher, rx))
    }

    /// Starts `request`; its `Done` carries `ticket`. Aborting the returned handle drops the request with its
    /// connection, and no `Done` comes for it.
    pub fn submit(&self, ticket: u64, request: Request) -> AbortHandle {
        let (answers, tls, resolvers, public_only) = (
            self.answers.clone(),
            self.tls.clone(),
            self.resolvers.clone(),
            self.public_only,
        );
        let runtime = self
            .runtime
            .as_ref()
            .expect("the runtime lives until the fetcher drops");
        let task = runtime.spawn(async move {
            let timeout = request.timeout;
            let result = tokio::time::timeout(timeout, fetch(&tls, &resolvers, public_only, request))
                .await
                .unwrap_or_else(|_| Err(format!("no response within {} s", timeout.as_secs_f64())));
            let _ = answers.send(Done { ticket, result });
        });
        task.abort_handle()
    }
}

impl Drop for Fetcher {
    fn drop(&mut self) {
        // The server loop drops it on its own runtime, where a blocking shutdown would panic.
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

async fn fetch(
    tls: &TlsConnector,
    resolvers: &Arc<Semaphore>,
    public_only: bool,
    request: Request,
) -> Result<Response, String> {
    let host = request.url.host_text();
    let found: Vec<SocketAddr> = match &request.url.host {
        Host::Ip(ip) => vec![SocketAddr::new(*ip, request.url.port)],
        Host::Name(name) => resolve(resolvers, name, request.url.port)
            .await
            .map_err(|e| format!("{host}: {e}"))?,
    };
    let mut tcp = None;
    let mut failure = format!("{host} has no public address");
    for address in found.into_iter().filter(|a| !public_only || is_public(a.ip())) {
        match TcpStream::connect(address).await {
            Ok(stream) => {
                tcp = Some(stream);
                break;
            }
            Err(e) => failure = format!("connect to {host}: {e}"),
        }
    }
    let tcp = tcp.ok_or(failure)?;
    let stream = tls
        .connect(request.url.server_name()?, tcp)
        .await
        .map_err(|e| format!("TLS with {host}: {e}"))?;
    // The response is read while the request is still being sent: a server may answer (`413`) without taking the body.
    let (reader, mut writer) = tokio::io::split(stream);
    let mut reader = BufReader::new(reader);
    let send = async {
        writer.write_all(request.head().as_bytes()).await?;
        writer.write_all(&request.body).await?;
        writer.flush().await
    };
    let read = read_response(&mut reader, request.method == Method::Head);
    tokio::pin!(send, read);
    let (mut sent, mut send_error) = (false, None);
    loop {
        tokio::select! {
            response = &mut read => {
                return response.map_err(|e| match send_error.take() {
                    Some(sending) => format!("send to {host}: {sending}"),
                    None => e,
                });
            }
            result = &mut send, if !sent => {
                sent = true;
                send_error = result.err();
            }
        }
    }
}

// The blocking lookup holds its permit to the end: a timeout or an abort stops waiting for it, not the lookup, so the
// lookups given up on still count and cannot pile up.
async fn resolve(resolvers: &Arc<Semaphore>, name: &str, port: u16) -> std::io::Result<Vec<SocketAddr>> {
    let permit = resolvers.clone().acquire_owned().await.map_err(std::io::Error::other)?;
    let name = name.to_string();
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        (name.as_str(), port).to_socket_addrs().map(Iterator::collect)
    })
    .await
    .map_err(std::io::Error::other)?
}

fn read_error(e: std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::UnexpectedEof => CUT_SHORT.to_string(),
        _ => format!("read: {e}"),
    }
}

/// The response to a request, after any informational (1xx) ones.
async fn read_response<R: AsyncBufRead + Unpin>(r: &mut R, head_request: bool) -> Result<Response, String> {
    let mut budget = MAX_RESPONSE_HEAD;
    loop {
        let (status, headers) = read_head(r, &mut budget).await?;
        if status == 101 {
            return Err("the server switched protocols".into());
        }
        if status < 200 {
            continue;
        }
        let mut response = Response {
            status,
            headers,
            body: Vec::new(),
        };
        if !head_request && status != 204 && status != 304 {
            response.body = read_body(r, &response).await?;
        }
        return Ok(response);
    }
}

// One line without its line break, taking its bytes from `budget`.
async fn read_line<R: AsyncBufRead + Unpin>(r: &mut R, budget: &mut usize, what: &str) -> Result<Vec<u8>, String> {
    let mut line = Vec::new();
    loop {
        let buf = r.fill_buf().await.map_err(read_error)?;
        if buf.is_empty() {
            return Err(CUT_SHORT.into());
        }
        let (take, ended) = match buf.iter().position(|&b| b == b'\n') {
            Some(at) => (at + 1, true),
            None => (buf.len(), false),
        };
        if take > *budget {
            return Err(format!("{what} is too long"));
        }
        *budget -= take;
        line.extend_from_slice(&buf[..take]);
        r.consume(take);
        if ended {
            line.pop();
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            return Ok(line);
        }
    }
}

async fn read_head<R: AsyncBufRead + Unpin>(
    r: &mut R,
    budget: &mut usize,
) -> Result<(u16, Vec<(String, Vec<u8>)>), String> {
    const HEAD: &str = "the response head";
    let line = read_line(r, budget, HEAD).await?;
    let status = line
        .strip_prefix(b"HTTP/1.1 ")
        .or_else(|| line.strip_prefix(b"HTTP/1.0 "))
        .filter(|rest| rest.len() == 3 || rest.get(3) == Some(&b' '))
        .and_then(|rest| rest.get(..3))
        .filter(|code| code.iter().all(u8::is_ascii_digit))
        .map(|code| code.iter().fold(0u16, |n, digit| n * 10 + u16::from(digit - b'0')))
        .filter(|code| (100..=599).contains(code))
        .ok_or("the response is not HTTP/1.1")?;
    let mut headers: Vec<(String, Vec<u8>)> = Vec::new();
    let mut count = 0;
    loop {
        let line = read_line(r, budget, HEAD).await?;
        if line.is_empty() {
            return Ok((status, headers));
        }
        count += 1;
        if count > MAX_RESPONSE_HEADERS {
            return Err(format!("the response has over {MAX_RESPONSE_HEADERS} headers"));
        }
        let (name, value) = field_line(&line).ok_or("the response has a malformed header")?;
        match headers.iter_mut().find(|(n, _)| *n == name) {
            Some((_, joined)) => {
                joined.extend_from_slice(b", ");
                joined.extend_from_slice(value);
            }
            None => headers.push((name, value.to_vec())),
        }
    }
}

// `name: value` with a token name, lowercased, and the value without its surrounding whitespace. A value never holds
// NUL or CR (RFC 9110 §5.5).
fn field_line(line: &[u8]) -> Option<(String, &[u8])> {
    let at = line.iter().position(|&b| b == b':')?;
    let name = std::str::from_utf8(&line[..at]).ok().filter(|name| is_token(name))?;
    let value = &line[at + 1..];
    if value.iter().any(|&b| b == 0 || b == b'\r') {
        return None;
    }
    let start = value
        .iter()
        .position(|b| !matches!(b, b' ' | b'\t'))
        .unwrap_or(value.len());
    let end = value
        .iter()
        .rposition(|b| !matches!(b, b' ' | b'\t'))
        .map_or(start, |i| i + 1);
    Some((name.to_ascii_lowercase(), &value[start..end]))
}

fn too_large() -> String {
    format!("the response body is over {} MiB", MAX_RESPONSE_BODY / (1024 * 1024))
}

async fn read_body<R: AsyncBufRead + Unpin>(r: &mut R, response: &Response) -> Result<Vec<u8>, String> {
    if let Some(coding) = response.header("transfer-encoding") {
        if !coding.eq_ignore_ascii_case(b"chunked") {
            let coding = String::from_utf8_lossy(coding);
            return Err(format!("transfer coding '{coding}' is not supported"));
        }
        return read_chunked(r).await;
    }
    if let Some(length) = response.header("content-length") {
        // A repeated header joined into one: every copy must agree.
        let length = std::str::from_utf8(length).map_err(|_| "the response has a malformed Content-Length")?;
        let mut lengths = length.split(',').map(|l| l.trim_matches([' ', '\t']));
        let first = lengths.next().unwrap_or_default();
        let length = (!first.is_empty() && first.bytes().all(|b| b.is_ascii_digit()) && lengths.all(|l| l == first))
            .then(|| first.parse::<u64>().ok())
            .flatten()
            .ok_or("the response has a malformed Content-Length")?;
        if length > MAX_RESPONSE_BODY as u64 {
            return Err(too_large());
        }
        let mut body = vec![0; length as usize];
        r.read_exact(&mut body).await.map_err(read_error)?;
        return Ok(body);
    }
    let mut body = Vec::new();
    (&mut *r)
        .take(MAX_RESPONSE_BODY as u64 + 1)
        .read_to_end(&mut body)
        .await
        .map_err(read_error)?;
    if body.len() > MAX_RESPONSE_BODY {
        return Err(too_large());
    }
    Ok(body)
}

async fn read_chunked<R: AsyncBufRead + Unpin>(r: &mut R) -> Result<Vec<u8>, String> {
    const MALFORMED: &str = "the response has a malformed chunked body";
    let mut body = Vec::new();
    loop {
        let mut budget = MAX_CHUNK_LINE;
        let line = read_line(r, &mut budget, "a chunk size line").await?;
        let size = line.split(|&b| b == b';').next().unwrap_or_default();
        let size = std::str::from_utf8(size)
            .ok()
            .map(|s| s.trim_matches([' ', '\t']))
            .filter(|s| (1..=15).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_hexdigit()))
            .and_then(|s| u64::from_str_radix(s, 16).ok())
            .ok_or(MALFORMED)?;
        if size == 0 {
            let mut budget = MAX_RESPONSE_HEAD;
            loop {
                let line = read_line(r, &mut budget, "the response trailer").await?;
                if line.is_empty() {
                    return Ok(body);
                }
                field_line(&line).ok_or(MALFORMED)?;
            }
        }
        if body.len() as u64 + size > MAX_RESPONSE_BODY as u64 {
            return Err(too_large());
        }
        let start = body.len();
        body.resize(start + size as usize, 0);
        r.read_exact(&mut body[start..]).await.map_err(read_error)?;
        if !read_line(r, &mut 2, MALFORMED).await?.is_empty() {
            return Err(MALFORMED.into());
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
