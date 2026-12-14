//! `dlmp.http` through the host (ADR 0076): a request starts at once, its answer reaches the callback or the task in a
//! later step, malformed requests raise, a resource has at most `MAX_PENDING` waiting, and a stop aborts them unanswered.

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use tokio::sync::mpsc::UnboundedReceiver;

use super::{ResourceId, start_with_probe};
use crate::event_dispatch;
use crate::fetch::tests::{Reply, TestServer, ok};
use crate::fetch::{Done, MAX_PENDING};
use crate::test_support::Harness;

fn with_http(server: &TestServer) -> (Harness, UnboundedReceiver<Done>) {
    let (fetcher, answers) = server.fetcher();
    let mut h = Harness::new();
    h.host.set_http(fetcher);
    (h, answers)
}

/// Delivers answers until no request waits, as the server loop does.
fn settle(h: &mut Harness, answers: &mut UnboundedReceiver<Done>) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while h.host.http_pending() > 0 {
        let mut batch = Vec::new();
        while let Ok(done) = answers.try_recv() {
            batch.push(done);
        }
        if batch.is_empty() {
            assert!(Instant::now() < deadline, "no answer");
            std::thread::sleep(Duration::from_millis(1));
            continue;
        }
        event_dispatch::after_http(&mut h.session, &mut h.host, batch);
    }
}

fn eval(h: &mut Harness, id: ResourceId, code: &str) -> String {
    h.run_in_dispatch(|host| host.vm_of(id).expect("vm").load(code).eval::<String>().expect("eval"))
        .0
}

#[test]
fn a_response_reaches_the_callback_and_the_task_in_a_later_step() {
    let server = TestServer::start(|request| {
        if request.starts_with("POST /hook ") && request.ends_with("\r\n\r\n{\"n\":1}") {
            Reply::Bytes(b"HTTP/1.1 202 Accepted\r\nX-Id: 7\r\nContent-Length: 2\r\n\r\nok".to_vec())
        } else {
            ok("fallback")
        }
    });
    let (mut h, mut answers) = with_http(&server);
    let script = format!(
        r#"
        local url = "{}"
        probe("called " .. tostring(dlmp.http.request({{ url = url .. "/hook", method = "POST",
            headers = {{ ["Content-Type"] = "application/json" }}, body = '{{"n":1}}' }},
            function(response, err)
                probe("callback " .. response.status .. " " .. response.headers["x-id"] .. " " .. response.body
                    .. " " .. tostring(dlmp.event_name))
            end)))
        dlmp.async(function()
            local response = dlmp.http.request_await({{ url = url .. "/x", timeout = 5 }})
            probe("task " .. response.status .. " " .. response.body)
        end)
        "#,
        server.url("")
    );
    let (_, log) = start_with_probe(&mut h, "web", &script);
    assert_eq!(*log.borrow(), ["called true"], "the request does not hold the step");
    assert_eq!(h.host.http_pending(), 2);
    settle(&mut h, &mut answers);
    let mut log = log.borrow().clone();
    log[1..].sort();
    assert_eq!(log, ["called true", "callback 202 7 ok nil", "task 200 fallback"]);
}

#[test]
fn a_json_response_decodes_and_a_json_body_goes_out() {
    let server = TestServer::start(|request| {
        if request.ends_with("\r\n\r\n{\"ids\":[1,2],\"name\":\"x\"}") {
            ok(r#"{"items": [{"id": 7, "tags": ["a", null, "c"]}], "next": null, "ratio": 0.5}"#)
        } else {
            ok("unexpected body")
        }
    });
    let (mut h, mut answers) = with_http(&server);
    let script = format!(
        r#"
        dlmp.async(function()
            local response = dlmp.http.request_await({{ url = "{}", method = "POST",
                body = dlmp.json.encode({{ name = "x", ids = {{ 1, 2 }} }}) }})
            local data, err = dlmp.json.decode(response.body)
            assert(data, err)
            local item = data.items[1]
            probe(item.id .. " " .. item.tags[1] .. " " .. tostring(item.tags[2]) .. " " .. item.tags[3] .. " "
                .. tostring(data.next) .. " " .. data.ratio)
        end)
        "#,
        server.url("/api")
    );
    let (_, log) = start_with_probe(&mut h, "web", &script);
    settle(&mut h, &mut answers);
    assert_eq!(*log.borrow(), ["7 a nil c nil 0.5"]);
}

#[test]
fn an_encoded_query_and_basic_credentials_go_out_and_a_base64_body_decodes() {
    let server = TestServer::start(|request| {
        // Header names are case-insensitive; the Base64 credentials are not.
        let basic = request.lines().any(|line| {
            line.split_once(':').is_some_and(|(name, value)| {
                name.eq_ignore_ascii_case("authorization") && value.trim() == "Basic dXNlcjpwYXNz"
            })
        });
        if request.starts_with("GET /search?q=caf%C3%A9%20%26%20co%2F1 ") && basic {
            ok("4pyTIGRvbmU=")
        } else {
            ok("unexpected request")
        }
    });
    let (mut h, mut answers) = with_http(&server);
    let script = format!(
        r#"
        dlmp.async(function()
            local response = dlmp.http.request_await({{ url = "{}?q=" .. dlmp.url_encode("café & co/1"),
                headers = {{ Authorization = "Basic " .. dlmp.base64_encode("user:pass") }} }})
            probe(tostring(dlmp.base64_decode(response.body)))
        end)
        "#,
        server.url("/search")
    );
    let (_, log) = start_with_probe(&mut h, "web", &script);
    settle(&mut h, &mut answers);
    assert_eq!(*log.borrow(), ["\u{2713} done"]);
}

#[test]
fn a_failure_is_nil_and_the_reason() {
    let server = TestServer::start(|_| Reply::Hang);
    let (mut h, mut answers) = with_http(&server);
    let script = format!(
        r#"dlmp.http.request({{ url = "{}", timeout = 0.1 }}, function(r, err) probe(tostring(r) .. " " .. err) end)"#,
        server.url("/")
    );
    let (_, log) = start_with_probe(&mut h, "web", &script);
    settle(&mut h, &mut answers);
    assert_eq!(*log.borrow(), ["nil no response within 0.1 s"]);
}

#[test]
fn a_malformed_request_raises_and_starts_nothing() {
    let server = TestServer::start(|_| ok(""));
    let (mut h, _answers) = with_http(&server);
    let (id, _) = start_with_probe(&mut h, "web", "");
    let raised = eval(
        &mut h,
        id,
        r#"
        local out = {}
        for _, request in ipairs({
            { url = "http://example.com/" },
            { url = "https://example.com/", header = { A = "b" } },
            { url = "https://example.com/", headers = { A = 1 } },
            { url = "https://example.com/", headers = { Host = "x" } },
            { url = "https://example.com/", body = "x" },
            { url = "https://example.com/", method = "POST", body = 1 },
            { url = "https://example.com/", timeout = 61 },
            { method = "GET" },
        }) do
            local ok, err = pcall(dlmp.http.request, request)
            out[#out + 1] = ok and "started" or "raised"
        end
        local ok = pcall(dlmp.http.request_await, { url = "https://example.com/" })
        out[#out + 1] = ok and "suspended" or "raised outside a task"
        return table.concat(out, " ")
        "#,
    );
    assert_eq!(raised, ["raised"; 8].join(" ") + " raised outside a task");
    assert_eq!(h.host.http_pending(), 0);
    assert_eq!(server.accepted.load(Ordering::SeqCst), 0);
}

#[test]
fn a_resource_has_at_most_its_share_of_requests_waiting() {
    let server = TestServer::start(|_| Reply::Hang);
    let (mut h, _answers) = with_http(&server);
    let (id, _) = start_with_probe(&mut h, "web", "");
    let code = format!(
        r#"
        for i = 1, {MAX_PENDING} do assert(dlmp.http.request({{ url = "{url}" }})) end
        local ok, err = dlmp.http.request({{ url = "{url}" }})
        return tostring(ok) .. " " .. err
        "#,
        url = server.url("/")
    );
    assert_eq!(eval(&mut h, id, &code), "nil 16 HTTP requests are already waiting");
    assert_eq!(h.host.http_pending(), MAX_PENDING);
}

#[test]
fn a_stop_aborts_the_requests_and_nothing_is_called_back() {
    let server = TestServer::start(|_| Reply::Hang);
    let (mut h, mut answers) = with_http(&server);
    let script = format!(
        r#"
        dlmp.http.request({{ url = "{url}" }}, function() probe("callback") end)
        dlmp.async(function()
            dlmp.http.request_await({{ url = "{url}" }})
            probe("task")
        end)
        dlmp.http.request({{ url = "{url}" }})
        "#,
        url = server.url("/")
    );
    let (id, log) = start_with_probe(&mut h, "web", &script);
    let deadline = Instant::now() + Duration::from_secs(10);
    while server.requests.lock().unwrap().len() < 3 {
        assert!(Instant::now() < deadline, "the requests never arrived");
        std::thread::sleep(Duration::from_millis(5));
    }
    h.run_in_dispatch(|host| host.stop_resource(id)).0.expect("stops");
    assert_eq!(h.host.http_pending(), 0);
    while server.dropped.load(Ordering::SeqCst) < 3 {
        assert!(Instant::now() < deadline, "the connections stayed open");
        std::thread::sleep(Duration::from_millis(5));
    }
    std::thread::sleep(Duration::from_millis(50));
    let late: Vec<Done> = std::iter::from_fn(|| answers.try_recv().ok()).collect();
    event_dispatch::after_http(&mut h.session, &mut h.host, late);
    assert!(log.borrow().is_empty(), "{:?}", log.borrow());
}

#[test]
fn without_an_http_client_a_request_fails() {
    let mut h = Harness::new();
    let (_, log) = start_with_probe(
        &mut h,
        "web",
        r#"local ok, err = dlmp.http.request({ url = "https://example.com/" }) probe(tostring(ok) .. " " .. err)"#,
    );
    assert_eq!(*log.borrow(), ["nil this server makes no HTTP requests"]);
}
