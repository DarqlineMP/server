//! The HTTP client against a local HTTPS server: the request it writes, the responses it reads, its limits, its
//! timeout, the address check and the abort.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio_rustls::TlsAcceptor;
use tokio_rustls::rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use tokio_rustls::rustls::{RootCertStore, ServerConfig};

use super::*;

/// What the test server answers to a request.
pub(crate) enum Reply {
    Bytes(Vec<u8>),
    /// Holds the connection open without answering until the client goes away.
    Hang,
}

pub(crate) fn ok(body: &str) -> Reply {
    Reply::Bytes(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}", body.len()).into_bytes())
}

/// An HTTPS server on 127.0.0.1 with a certificate of its own, which only its `fetcher` trusts.
pub(crate) struct TestServer {
    pub port: u16,
    /// Each request as the server read it, head and body.
    pub requests: Arc<Mutex<Vec<String>>>,
    pub accepted: Arc<AtomicUsize>,
    /// Hanging connections the client closed.
    pub dropped: Arc<AtomicUsize>,
    root: CertificateDer<'static>,
    _runtime: tokio::runtime::Runtime,
}

impl TestServer {
    pub(crate) fn start(reply: impl Fn(&str) -> Reply + Send + Sync + 'static) -> TestServer {
        let certified = rcgen::generate_simple_self_signed(vec!["127.0.0.1".to_string()]).expect("certificate");
        let root = certified.cert.der().clone();
        let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(certified.signing_key.serialize_der()));
        let config = ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_safe_default_protocol_versions()
            .expect("versions")
            .with_no_client_auth()
            .with_single_cert(vec![root.clone()], key)
            .expect("server config");
        let acceptor = TlsAcceptor::from(Arc::new(config));
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .expect("runtime");
        let listener = runtime.block_on(TcpListener::bind("127.0.0.1:0")).expect("listener");
        let port = listener.local_addr().expect("address").port();
        let (requests, accepted, dropped) = (
            Arc::new(Mutex::new(Vec::new())),
            Arc::new(AtomicUsize::new(0)),
            Arc::new(AtomicUsize::new(0)),
        );
        let reply = Arc::new(reply);
        let (r, a, d) = (requests.clone(), accepted.clone(), dropped.clone());
        runtime.spawn(async move {
            while let Ok((tcp, _)) = listener.accept().await {
                a.fetch_add(1, Ordering::SeqCst);
                let (acceptor, reply, r, d) = (acceptor.clone(), reply.clone(), r.clone(), d.clone());
                tokio::spawn(async move {
                    let Ok(mut tls) = acceptor.accept(tcp).await else {
                        return;
                    };
                    let Some((request, early)) = read_request(&mut tls).await else {
                        return;
                    };
                    r.lock().unwrap().push(request.clone());
                    match reply(&request) {
                        // Answered before the body, which the server never takes.
                        Reply::Bytes(bytes) if early => {
                            let _ = tls.write_all(&bytes).await;
                            let _ = tls.flush().await;
                            tokio::time::sleep(Duration::from_secs(30)).await;
                        }
                        Reply::Bytes(bytes) => {
                            let _ = tls.write_all(&bytes).await;
                            let _ = tls.shutdown().await;
                        }
                        Reply::Hang => {
                            let mut byte = [0u8; 1];
                            let _ = tls.read(&mut byte).await;
                            d.fetch_add(1, Ordering::SeqCst);
                        }
                    }
                });
            }
        });
        TestServer {
            port,
            requests,
            accepted,
            dropped,
            root,
            _runtime: runtime,
        }
    }

    pub(crate) fn url(&self, path: &str) -> String {
        format!("https://127.0.0.1:{}{path}", self.port)
    }

    /// A fetcher that trusts this server and lets requests reach loopback.
    pub(crate) fn fetcher(&self) -> (Fetcher, UnboundedReceiver<Done>) {
        let mut roots = RootCertStore::empty();
        roots.add(self.root.clone()).expect("root");
        Fetcher::with(roots, false).expect("fetcher")
    }
}

// The head and, by its Content-Length, the body; only the head of a request with `X-Early`, and whether it had one.
async fn read_request(tls: &mut tokio_rustls::server::TlsStream<tokio::net::TcpStream>) -> Option<(String, bool)> {
    let mut data = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        if let Some(end) = data.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&data[..end]).to_ascii_lowercase();
            let length: usize = head
                .lines()
                .find_map(|l| l.strip_prefix("content-length: "))
                .and_then(|l| l.trim().parse().ok())
                .unwrap_or(0);
            if head.contains("\r\nx-early:") {
                return Some((String::from_utf8_lossy(&data[..end]).into_owned(), true));
            }
            if data.len() >= end + 4 + length {
                return Some((String::from_utf8_lossy(&data).into_owned(), false));
            }
        }
        let n = tls.read(&mut chunk).await.ok()?;
        if n == 0 {
            return None;
        }
        data.extend_from_slice(&chunk[..n]);
    }
}

/// The next answer, waiting for it.
pub(crate) fn next(answers: &mut UnboundedReceiver<Done>) -> Done {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Ok(done) = answers.try_recv() {
            return done;
        }
        assert!(Instant::now() < deadline, "no answer");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn get(url: &str) -> Request {
    Request::new("GET", url, Vec::new(), Vec::new(), None).expect("request")
}

fn fetch_one(server: &TestServer, request: Request) -> Result<Response, String> {
    let (fetcher, mut answers) = server.fetcher();
    fetcher.submit(1, request);
    next(&mut answers).result
}

#[test]
fn a_url_is_https_with_a_host_and_a_target() {
    let url = Url::parse("HTTPS://Api.Example.com/v1/x?a=1#frag").expect("url");
    assert_eq!(url.host, Host::Name("api.example.com".into()));
    assert_eq!((url.port, url.target.as_str()), (443, "/v1/x?a=1"));
    assert_eq!(url.host_header(), "api.example.com");
    let url = Url::parse("https://[2606:4700::1]:8443?q").expect("url");
    assert_eq!(url.host_header(), "[2606:4700::1]:8443");
    assert_eq!(url.target, "/?q");
    assert_eq!(
        Url::parse("https://1.2.3.4").expect("url").host,
        Host::Ip("1.2.3.4".parse().unwrap())
    );

    for bad in [
        "http://example.com/",
        "ftp://example.com",
        "https://",
        "https://user:pw@example.com/",
        "https://example.com:0/",
        "https://example.com:65536/",
        "https://example.com:/",
        "https://exa mple.com/",
        "https://example..com/",
        "https://example.com/a b",
        "https://example.com/\u{e9}",
        "https://[::1/",
    ] {
        assert!(Url::parse(bad).is_err(), "{bad}");
    }
    assert!(Url::parse(&format!("https://example.com/{}", "a".repeat(MAX_URL_LEN))).is_err());
}

#[test]
fn only_public_addresses_are_public() {
    for private in [
        "0.0.0.0",
        "10.1.2.3",
        "100.64.0.1",
        "127.0.0.1",
        "169.254.169.254",
        "172.16.0.1",
        "172.31.255.255",
        "192.0.0.8",
        "192.0.2.1",
        "192.168.1.1",
        "198.18.0.1",
        "198.51.100.1",
        "203.0.113.1",
        "224.0.0.1",
        "240.0.0.1",
        "255.255.255.255",
        "::",
        "::1",
        "::ffff:127.0.0.1",
        "::ffff:10.0.0.1",
        "64:ff9b::a00:1",
        "fc00::1",
        "fd12:3456::1",
        "fe80::1",
        "ff02::1",
        "2001::1",
        "2001:db8::1",
        "2002:a00:1::1",
        "3fff::1",
    ] {
        assert!(!is_public(private.parse().unwrap()), "{private}");
    }
    for public in [
        "1.1.1.1",
        "8.8.8.8",
        "100.128.0.1",
        "172.32.0.1",
        "192.0.1.1",
        "::ffff:8.8.8.8",
        "2606:4700:4700::1111",
        "2a00:1450::1",
    ] {
        assert!(is_public(public.parse().unwrap()), "{public}");
    }
}

#[test]
fn a_request_is_checked_before_it_starts() {
    let url = "https://example.com/";
    let header = |name: &str, value: &str| vec![(name.to_string(), value.to_string())];
    let refused = |method: &str, headers: Vec<(String, String)>, body: &[u8], timeout: Option<f64>| {
        Request::new(method, url, headers, body.to_vec(), timeout).is_err()
    };
    assert!(refused("get", Vec::new(), b"", None));
    assert!(refused("CONNECT", Vec::new(), b"", None));
    assert!(refused("GET", Vec::new(), b"x", None));
    assert!(refused("POST", Vec::new(), &vec![0; MAX_REQUEST_BODY + 1], None));
    assert!(refused("GET", Vec::new(), b"", Some(0.0)));
    assert!(refused("GET", Vec::new(), b"", Some(60.5)));
    assert!(refused("GET", Vec::new(), b"", Some(f64::NAN)));
    assert!(refused("GET", header("Host", "evil"), b"", None));
    assert!(refused("GET", header("content-LENGTH", "1"), b"", None));
    assert!(refused("GET", header("X-A", "a\r\nX-B: b"), b"", None));
    assert!(refused("GET", header("X A", "a"), b"", None));
    assert!(refused("GET", header("X-A", &"a".repeat(MAX_HEADER_LEN)), b"", None));
    let twice = vec![("X-A".into(), "1".into()), ("x-a".into(), "2".into())];
    assert!(refused("GET", twice, b"", None));
    let many = (0..=MAX_HEADERS).map(|i| (format!("X-{i}"), "v".into())).collect();
    assert!(refused("GET", many, b"", None));
    assert!(!refused("POST", header("Authorization", "Bearer t"), b"{}", Some(60.0)));
}

#[test]
fn a_request_reaches_the_server_and_its_response_comes_back() {
    let server = TestServer::start(|_| {
        Reply::Bytes(
            b"HTTP/1.1 201 Created\r\nContent-Type: application/json\r\nX-Twice: a\r\nx-twice: b\r\nContent-Length: 11\r\n\r\n{\"ok\":true}"
                .to_vec(),
        )
    });
    let request = Request::new(
        "POST",
        &server.url("/hook?x=1"),
        vec![("Content-Type".into(), "application/json".into())],
        b"{\"a\":1}".to_vec(),
        None,
    )
    .expect("request");
    let response = fetch_one(&server, request).expect("response");
    assert_eq!(response.status, 201);
    assert_eq!(response.body, b"{\"ok\":true}");
    assert_eq!(response.header("content-type"), Some(&b"application/json"[..]));
    assert_eq!(response.header("x-twice"), Some(&b"a, b"[..]));

    let sent = server.requests.lock().unwrap()[0].clone();
    let host = format!("Host: 127.0.0.1:{}\r\n", server.port);
    assert!(sent.starts_with("POST /hook?x=1 HTTP/1.1\r\n"), "{sent}");
    assert!(sent.contains(&host), "{sent}");
    assert!(
        sent.contains("Content-Length: 7\r\n") && sent.contains("Connection: close\r\n"),
        "{sent}"
    );
    assert!(
        sent.contains("User-Agent: DarqlineMP-server/") && sent.ends_with("\r\n\r\n{\"a\":1}"),
        "{sent}"
    );
}

#[test]
fn bodies_are_read_by_length_by_chunks_and_to_the_close() {
    let server = TestServer::start(|request| {
        let reply: &[u8] = if request.starts_with("GET /chunked ") {
            b"HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5;ext=1\r\nhello\r\n6\r\n world\r\n0\r\nX-Trailer: t\r\n\r\n"
        } else if request.starts_with("GET /close ") {
            b"HTTP/1.0 200 OK\r\n\r\nuntil the end"
        } else if request.starts_with("HEAD ") {
            b"HTTP/1.1 200 OK\r\nContent-Length: 1000\r\n\r\n"
        } else {
            b"HTTP/1.1 204 No Content\r\n\r\n"
        };
        Reply::Bytes(reply.to_vec())
    });
    let body = |request| fetch_one(&server, request).expect("response").body;
    assert_eq!(body(get(&server.url("/chunked"))), b"hello world");
    assert_eq!(body(get(&server.url("/close"))), b"until the end");
    let head = Request::new("HEAD", &server.url("/"), Vec::new(), Vec::new(), None).expect("request");
    assert_eq!(body(head), b"");
    assert_eq!(
        fetch_one(&server, get(&server.url("/none"))).expect("response").status,
        204
    );
}

#[test]
fn a_response_over_the_limits_or_malformed_fails() {
    let server = TestServer::start(|request| {
        let path = request.split(' ').nth(1).unwrap_or_default();
        let reply = match path {
            "/long" => format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", MAX_RESPONSE_BODY + 1).into_bytes(),
            "/chunks" => {
                let chunk = format!("{:x}\r\n{}\r\n", 1024 * 1024, "a".repeat(1024 * 1024));
                let mut reply = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec();
                for _ in 0..5 {
                    reply.extend_from_slice(chunk.as_bytes());
                }
                reply
            }
            "/head" => format!("HTTP/1.1 200 OK\r\nX-Big: {}\r\n\r\n", "a".repeat(MAX_RESPONSE_HEAD)).into_bytes(),
            "/gzip" => b"HTTP/1.1 200 OK\r\nTransfer-Encoding: gzip\r\n\r\n".to_vec(),
            "/lengths" => b"HTTP/1.1 200 OK\r\nContent-Length: 1\r\nContent-Length: 2\r\n\r\nab".to_vec(),
            "/short" => b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nabc".to_vec(),
            "/plus" => b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n+5\r\nhello\r\n0\r\n\r\n".to_vec(),
            "/trailer" => b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n0\r\nnot a field\r\n\r\n".to_vec(),
            "/nul" => b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n0\r\nX-T: a\0b\r\n\r\n".to_vec(),
            "/nul-header" => b"HTTP/1.1 200 OK\r\nX-H: a\0b\r\nContent-Length: 0\r\n\r\n".to_vec(),
            _ => b"SSH-2.0-OpenSSH\r\n\r\n".to_vec(),
        };
        Reply::Bytes(reply)
    });
    let error = |path: &str| fetch_one(&server, get(&server.url(path))).expect_err(path);
    assert!(error("/long").contains("body is over 4 MiB"));
    assert!(error("/chunks").contains("body is over 4 MiB"));
    assert!(error("/head").contains("head is too long"));
    assert!(error("/gzip").contains("transfer coding 'gzip'"));
    assert!(error("/lengths").contains("Content-Length"));
    assert_eq!(error("/short"), CUT_SHORT);
    assert!(error("/plus").contains("malformed chunked body"));
    assert!(error("/trailer").contains("malformed chunked body"));
    assert!(error("/nul").contains("malformed chunked body"));
    assert!(error("/nul-header").contains("malformed header"));
    assert!(error("/junk").contains("not HTTP/1.1"));
}

#[test]
fn a_request_past_its_timeout_fails_and_its_connection_closes() {
    let server = TestServer::start(|_| Reply::Hang);
    let request = Request::new("GET", &server.url("/"), Vec::new(), Vec::new(), Some(0.2)).expect("request");
    let started = Instant::now();
    assert_eq!(fetch_one(&server, request), Err("no response within 0.2 s".to_string()));
    assert!(started.elapsed() < Duration::from_secs(5));
    wait_until(|| server.dropped.load(Ordering::SeqCst) == 1);
}

#[test]
fn an_aborted_request_closes_its_connection_and_is_not_answered() {
    let server = TestServer::start(|_| Reply::Hang);
    let (fetcher, mut answers) = server.fetcher();
    let abort = fetcher.submit(7, get(&server.url("/")));
    wait_until(|| server.requests.lock().unwrap().len() == 1);
    abort.abort();
    wait_until(|| server.dropped.load(Ordering::SeqCst) == 1);
    std::thread::sleep(Duration::from_millis(50));
    assert!(answers.try_recv().is_err(), "an aborted request is not answered");
}

#[test]
fn loopback_and_private_hosts_are_refused_before_a_connection() {
    let server = TestServer::start(|_| ok("secret"));
    // The fetcher of the server: the web's roots, public addresses only.
    let (fetcher, mut answers) = Fetcher::start().expect("fetcher");
    let port = server.port;
    for (ticket, url) in [
        format!("https://127.0.0.1:{port}/"),
        format!("https://localhost:{port}/"),
        format!("https://[::ffff:127.0.0.1]:{port}/"),
        "https://169.254.169.254/latest/meta-data/".to_string(),
    ]
    .iter()
    .enumerate()
    {
        fetcher.submit(ticket as u64, get(url));
        let error = next(&mut answers).result.expect_err(url);
        assert!(error.ends_with("has no public address"), "{url}: {error}");
    }
    assert_eq!(server.accepted.load(Ordering::SeqCst), 0);
}

#[test]
fn a_certificate_the_roots_do_not_vouch_for_fails() {
    let server = TestServer::start(|_| ok("x"));
    let other = TestServer::start(|_| ok("x"));
    let (fetcher, mut answers) = other.fetcher();
    fetcher.submit(1, get(&server.url("/")));
    let error = next(&mut answers).result.expect_err("an unknown issuer");
    assert!(error.starts_with("TLS with 127.0.0.1"), "{error}");
}

fn wait_until(done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < deadline, "the condition never held");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_status_reason_and_header_values_keep_their_bytes() {
    let server = TestServer::start(|_| {
        Reply::Bytes(b"HTTP/1.1 200 \xd0\xee\xea\r\nX-Name: caf\xe9 \r\nContent-Length: 0\r\n\r\n".to_vec())
    });
    let response = fetch_one(&server, get(&server.url("/"))).expect("response");
    assert_eq!(response.header("x-name"), Some(&b"caf\xe9"[..]));
}

#[test]
fn a_response_before_the_body_is_sent_comes_back() {
    let server =
        TestServer::start(|_| Reply::Bytes(b"HTTP/1.1 413 Content Too Large\r\nContent-Length: 0\r\n\r\n".to_vec()));
    let request = Request::new(
        "POST",
        &server.url("/upload"),
        vec![("X-Early".into(), "1".into())],
        vec![0; MAX_REQUEST_BODY],
        Some(5.0),
    )
    .expect("request");
    assert_eq!(fetch_one(&server, request).expect("response").status, 413);
}
