//! Every endpoint and error over real HTTPS on a random free port, with a fake clipboard.

mod common;

use std::io::{ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::time::{Duration, Instant};

use cliplilt_core::{MAX_BYTES, Root, Server};
use common::{Device, FakeClipboard, device, device_with, pair, within};
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};
use serde_json::{Value, json};

const HOST: &str = "test-mac.local";
const MIXED: &str = "Hello 👋🏽 👨‍👩‍👧\nاردو متن، کیا حال ہے؟\r\n\ttab \"quotes\" \\ end\n";

struct TestServer {
    addr: SocketAddr,
    mac: Device,
    server: Server,
    tls: Arc<ClientConfig>,
    token: String,
}

fn start_with(clipboard: FakeClipboard) -> TestServer {
    let mac = device_with("Mac", clipboard);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let root = Root::generate().unwrap();
    let server = Server::new(
        HOST,
        addr.port(),
        root,
        mac.devices.clone(),
        mac.sync.clone(),
    );
    run(server.serve(listener).unwrap());

    // Pair the way an iPhone does: certificate over HTTP, then token over HTTPS.
    let (setup, code) = open_setup(&server, Duration::from_secs(60));
    let (status, _, cert) = send(
        TcpStream::connect(setup).unwrap(),
        &get("/setup/root.cer", ""),
    );
    assert_eq!(status, 200);
    let mut roots = RootCertStore::empty();
    roots.add(cert.into()).unwrap();
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let tls = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    let mut s = TestServer {
        addr,
        mac,
        server,
        tls: tls.into(),
        token: String::new(),
    };
    s.token = s.token_from_page(&code);
    s.server.close_setup();
    s
}

fn start() -> TestServer {
    start_with(FakeClipboard::default())
}

fn run<T>(serving: impl Future<Output = T> + Send + 'static) {
    std::thread::spawn(|| {
        tokio::runtime::Runtime::new().unwrap().block_on(serving);
    });
}

fn open_setup(server: &Server, lifetime: Duration) -> (SocketAddr, String) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let (code, serving) = server.open_setup(listener, lifetime).unwrap();
    run(serving);
    (addr, code)
}

fn get(path: &str, headers: &str) -> Vec<u8> {
    format!("GET {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n{headers}\r\n").into()
}

/// Sends raw bytes and returns the status, headers and body.
fn send(mut stream: impl Read + Write, request: &[u8]) -> (u16, String, Vec<u8>) {
    stream.write_all(request).unwrap();
    stream.flush().unwrap();
    let mut response = Vec::new();
    stream.read_to_end(&mut response).unwrap();
    let split = response.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let body = response.split_off(split + 4);
    let head = String::from_utf8(response).unwrap();
    let status = head.split(' ').nth(1).unwrap().parse().unwrap();
    (status, head.to_lowercase(), body)
}

/// Waits for something another thread is about to do.
fn eventually(check: impl Fn() -> bool) -> bool {
    (0..100).any(|_| {
        std::thread::sleep(Duration::from_millis(20));
        check()
    })
}

impl TestServer {
    fn connect(&self) -> StreamOwned<ClientConnection, TcpStream> {
        let stream = TcpStream::connect(self.addr).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let tls = ClientConnection::new(self.tls.clone(), HOST.try_into().unwrap()).unwrap();
        StreamOwned::new(tls, stream)
    }

    fn https(&self, request: &[u8]) -> (u16, String, Vec<u8>) {
        send(self.connect(), request)
    }

    fn setup_page(&self, code: &str) -> (u16, String) {
        let (status, _, body) = self.https(&get(&format!("/setup/{code}"), ""));
        (status, String::from_utf8(body).unwrap())
    }

    fn token_from_page(&self, code: &str) -> String {
        let (status, page) = self.setup_page(code);
        assert_eq!(status, 200);
        let address = format!("https://{HOST}:{}", self.addr.port());
        assert!(page.contains(&format!("{address}/push")));
        let values = page.split("<code>").skip(1);
        let values = values.map(|v| v.split_once("</code>").unwrap().0);
        let token = values.last().unwrap().to_string();
        // The ready-made Shortcuts split this one value at the space.
        assert!(page.contains(&format!(">{address} {token}</code>")));
        token
    }

    fn request_as(
        &self,
        auth: &str,
        method: &str,
        path: &str,
        headers: &str,
        body: &[u8],
    ) -> (u16, Value) {
        let head = format!(
            "{method} {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n{auth}{headers}\r\n"
        );
        let (status, _, body) = self.https(&[head.as_bytes(), body].concat());
        (status, serde_json::from_slice(&body).unwrap())
    }

    fn request(&self, method: &str, path: &str, headers: &str, body: &[u8]) -> (u16, Value) {
        let auth = format!("Authorization: Bearer {}\r\n", self.token);
        self.request_as(&auth, method, path, headers, body)
    }

    fn get(&self, action: &str) -> (u16, Value) {
        self.request("GET", &format!("/{action}"), "", b"")
    }

    fn push(&self, body: &[u8]) -> (u16, Value) {
        let length = format!("Content-Length: {}\r\n", body.len());
        self.request("POST", "/push", &length, body)
    }

    fn set(&self, text: &str) {
        *self.mac.clipboard.text.lock().unwrap() = Some(text.into());
    }

    fn text(&self) -> Option<String> {
        self.mac.clipboard.text.lock().unwrap().clone()
    }
}

fn error(message: &str) -> Value {
    json!({"ok": false, "error": message})
}

#[test]
fn ping_answers_with_the_prototype_headers() {
    let s = start();
    let auth = format!("Authorization: {}\r\n", s.token);
    let (status, head, body) = s.https(&get("/ping", &auth));
    assert_eq!((status, body.as_slice()), (200, &b"{\"ok\":true}"[..]));
    assert!(head.contains("content-type: application/json; charset=utf-8"));
    assert!(head.contains("cache-control: no-store"));
}

#[test]
fn text_survives_both_directions() {
    let s = start();
    let sent = json!({"text": MIXED}).to_string();
    let chars = MIXED.chars().count();
    assert_eq!(
        s.push(sent.as_bytes()),
        (200, json!({"ok": true, "chars": chars}))
    );
    assert_eq!(s.text().as_deref(), Some(MIXED));
    assert_eq!(s.get("pull"), (200, json!({"ok": true, "text": MIXED})));
}

#[test]
fn escaped_unicode_is_decoded() {
    let s = start();
    assert_eq!(s.push(br#"{"text": "\ud83d\udc4b \u0627\n"}"#).0, 200);
    assert_eq!(s.text().as_deref(), Some("👋 ا\n"));
}

#[test]
fn pull_without_text_is_404() {
    let s = start();
    assert_eq!(s.get("pull"), (404, error("Mac clipboard has no text")));
    s.set("");
    assert_eq!(s.get("pull"), (404, error("Mac clipboard has no text")));
}

#[test]
fn unknown_device_is_401() {
    let s = start();
    s.set("secret");
    let expected = (401, error("unknown or removed device"));
    let nearly = &s.token[1..];
    let headers = [
        String::new(),
        "Authorization: \r\n".into(),
        "Authorization: Bearer wrong\r\n".into(),
        format!("Authorization: Bearer {nearly}\r\n"),
        format!("Authorization: Bearer {}0\r\n", s.token),
        format!("X-Token: {}\r\n", s.token),
    ];
    let body = br#"{"text": "x"}"#;
    let length = format!("Content-Length: {}\r\n", body.len());
    for auth in headers {
        for path in ["/pull", "/ping", "/unknown"] {
            assert_eq!(
                s.request_as(&auth, "GET", path, "", b""),
                expected,
                "{path}"
            );
        }
        assert_eq!(
            s.request_as(&auth, "POST", "/push", &length, body),
            expected
        );
    }
    // The old address, with the token in the path, no longer works.
    let old = format!("/{}/pull", s.token);
    assert_eq!(s.request_as("", "GET", &old, "", b""), expected);
    assert_eq!(s.text().as_deref(), Some("secret"));
}

/// Otherwise anyone on the network could use up all connections.
#[test]
fn strangers_cannot_hold_connections_open() {
    let s = start();
    let started = Instant::now();
    let unfinished = [
        "",
        "GET /ping HTTP/1.1\r\nHost: x\r\n",
        "GET /ping HTTP/1.1\r\nHost: x\r\n\r\n",
        "POST /push HTTP/1.1\r\nHost: x\r\nContent-Length: 9\r\n\r\n",
    ];
    let mut open = unfinished.map(|request| {
        let mut stream = s.connect();
        stream.write_all(request.as_bytes()).unwrap();
        stream.flush().unwrap();
        stream
    });
    for (stream, request) in open.iter_mut().zip(unfinished) {
        let ended = stream.read_to_end(&mut Vec::new());
        let still_open = ended.is_err_and(|e| e.kind() == ErrorKind::WouldBlock);
        assert!(!still_open, "{request:?}");
    }
    assert!(started.elapsed() < Duration::from_secs(9));
}

#[test]
fn plain_http_gets_nothing() {
    let s = start();
    s.set("secret");
    let mut stream = TcpStream::connect(s.addr).unwrap();
    let auth = format!("Authorization: Bearer {}\r\n", s.token);
    stream.write_all(&get("/pull", &auth)).unwrap();
    let mut response = Vec::new();
    let _ = stream.read_to_end(&mut response);
    assert!(!response.starts_with(b"HTTP"));
    assert!(!response.windows(6).any(|w| w == b"secret"));
}

#[test]
fn certificate_page_offers_only_the_certificate() {
    let s = start();
    let (setup, code) = open_setup(&s.server, Duration::from_secs(60));
    let fetch = |path: &str| send(TcpStream::connect(setup).unwrap(), &get(path, ""));
    let (status, _, page) = fetch("/setup");
    let page = String::from_utf8(page).unwrap();
    assert_eq!(status, 200);
    assert!(page.contains("/setup/root.cer"));
    assert!(!page.contains(&code) && !page.contains("https://"));
    for path in ["/pull", "/ping", "/", &format!("/setup/{code}")] {
        assert_eq!(fetch(path).0, 404, "{path}");
    }
}

#[test]
fn setup_code_works_only_while_setup_is_open() {
    let s = start();
    let (setup, code) = open_setup(&s.server, Duration::from_secs(60));
    assert_eq!(s.setup_page("wrong").0, 404);
    let token = s.token_from_page(&code);
    assert_eq!(s.token_from_page(&code), token, "a reload keeps the token");
    assert_ne!(token, s.token, "each phone gets its own token");

    s.server.close_setup();
    assert_eq!(s.setup_page(&code).0, 404);
    assert!(eventually(|| TcpStream::connect(setup).is_err()));

    // Both phones stay paired.
    let auth = format!("Authorization: Bearer {token}\r\n");
    assert_eq!(s.request_as(&auth, "GET", "/ping", "", b"").0, 200);
    assert_eq!(s.get("ping").0, 200);
}

#[test]
fn setup_expires() {
    let s = start();
    let (setup, code) = open_setup(&s.server, Duration::from_millis(300));
    assert_eq!(s.setup_page(&code).0, 200);
    assert!(eventually(|| s.setup_page(&code).0 == 404));
    assert!(eventually(|| TcpStream::connect(setup).is_err()));
}

#[test]
fn query_and_extra_slashes_are_ignored() {
    let s = start();
    assert_eq!(s.request("GET", "//ping/?a=b", "", b"").0, 200);
}

#[test]
fn wrong_action_or_method_is_refused() {
    let s = start();
    assert_eq!(s.get("push"), (404, error("GET supports ping and pull")));
    let post = s.request("POST", "/pull", "Content-Length: 0\r\n", b"");
    assert_eq!(post, (404, error("POST supports push only")));
    let put = s.request("PUT", "/push", "Content-Length: 0\r\n", b"");
    assert_eq!(put, (405, error("use GET or POST")));
}

#[test]
fn bad_bodies_are_400() {
    let s = start();
    s.set("before");
    let empty = "'text' is empty or not a string";
    let cases: [(&[u8], &str); 8] = [
        (b"", "body is not valid JSON"),
        (b"{\"text\": ", "body is not valid JSON"),
        (b"{\"text\": \"\xff\"}", "body is not valid JSON"),
        (b"[\"text\"]", "body is not a JSON object"),
        (b"{\"txt\": \"x\"}", "key 'text' missing, got [\"txt\"]"),
        (b"{\"text\": \"\"}", empty),
        (b"{\"text\": 5}", empty),
        (b"{\"text\": null}", empty),
    ];
    for (body, message) in cases {
        assert_eq!(s.push(body), (400, error(message)));
    }
    assert_eq!(s.text().as_deref(), Some("before"));
}

#[test]
fn push_without_a_length_is_411() {
    let s = start();
    let expected = (411, error("Content-Length missing"));
    assert_eq!(s.request("POST", "/push", "", b""), expected);
    let chunked = "Transfer-Encoding: chunked\r\n";
    assert_eq!(s.request("POST", "/push", chunked, b"0\r\n\r\n"), expected);
}

#[test]
fn size_limits_are_413() {
    let s = start();
    let wrapper = json!({"text": ""}).to_string().len();
    let largest = "a".repeat(MAX_BYTES - wrapper);
    let body = json!({"text": largest}).to_string();
    assert_eq!(body.len(), MAX_BYTES);
    assert_eq!(s.push(body.as_bytes()).0, 200);
    assert_eq!(s.text(), Some(largest));

    // Refused from the header alone, before any body is sent.
    let length = format!("Content-Length: {}\r\n", MAX_BYTES + 1);
    let push = s.request("POST", "/push", &length, b"");
    assert_eq!(push, (413, error("text is over 1 MB")));

    s.set(&"a".repeat(MAX_BYTES));
    assert_eq!(s.get("pull").0, 200);
    s.set(&"a".repeat(MAX_BYTES + 1));
    assert_eq!(s.get("pull"), (413, error("text is over 1 MB")));
}

#[test]
fn clipboard_failure_is_500() {
    let s = start_with(FakeClipboard {
        broken: true,
        ..Default::default()
    });
    assert_eq!(s.get("pull"), (500, error("could not read the clipboard")));
    let push = s.push(br#"{"text": "x"}"#);
    assert_eq!(push, (500, error("could not write the clipboard")));
}

#[test]
fn a_switched_off_phone_is_403_and_others_keep_working() {
    let mut s = start();
    s.set("secret");
    let (_, code) = open_setup(&s.server, Duration::from_secs(60));
    let second = s.token_from_page(&code);
    let phones = s.mac.devices.all().unwrap();
    s.mac.devices.set_enabled(&phones[0].id, false).unwrap();

    // The list does not say which token belongs to which phone.
    let first = std::mem::replace(&mut s.token, second);
    let (off, on) = match s.get("pull").0 {
        403 => (s.token.clone(), first),
        _ => (first, s.token.clone()),
    };
    s.token = off;
    let refused = (
        403,
        error("sync with this iPhone is turned off on the computer"),
    );
    assert_eq!(s.get("pull"), refused);
    assert_eq!(s.push(br#"{"text": "x"}"#), refused);
    assert_eq!(s.get("ping").0, 200);
    assert_eq!(s.text().as_deref(), Some("secret"));
    let off = std::mem::replace(&mut s.token, on);
    assert_eq!(s.get("pull").0, 200);

    s.token = off;
    s.mac.devices.set_enabled(&phones[0].id, true).unwrap();
    assert_eq!(s.push(br#"{"text": "x"}"#).0, 200);
}

#[test]
fn paused_sync_is_503_until_resumed() {
    let s = start();
    s.set("before");
    s.mac.devices.set_paused(true).unwrap();
    assert_eq!(s.get("pull"), (503, error("sync is paused")));
    assert_eq!(s.push(br#"{"text": "x"}"#), (503, error("sync is paused")));
    assert_eq!(s.text().as_deref(), Some("before"));
    assert_eq!(s.get("ping").0, 200);

    s.mac.devices.set_paused(false).unwrap();
    assert_eq!(s.get("pull").0, 200);
}

#[test]
fn a_removed_phone_is_401_and_others_keep_working() {
    let mut s = start();
    let (_, code) = open_setup(&s.server, Duration::from_secs(60));
    let second = s.token_from_page(&code);
    let phones = s.mac.devices.all().unwrap();
    assert_eq!(phones.len(), 2);
    assert!(phones.iter().all(|d| d.kind == "phone"));

    s.mac.devices.remove(&phones[0].id).unwrap();
    let first = std::mem::replace(&mut s.token, second);
    let mut statuses = [s.get("ping").0, 0];
    s.token = first;
    statuses[1] = s.get("ping").0;
    statuses.sort();
    assert_eq!(statuses, [200, 401]);
}

#[test]
fn history_has_every_copy_once_and_nothing_from_a_pause() {
    let s = start();
    s.set("copied before the app started");
    let sync = s.mac.sync.clone();
    std::thread::spawn(move || sync.watch());
    // Long enough for the recorder to look at least twice.
    let settle = || std::thread::sleep(Duration::from_millis(700));
    let clips = || s.mac.saved();
    let clip = |source: &str, text: &str| (source.to_string(), text.to_string());

    settle();
    s.mac.copy("from the Mac");
    settle();
    assert_eq!(s.push(br#"{"text": "from the phone"}"#).0, 200);
    settle();
    let expected = [
        clip("iPhone", "from the phone"),
        clip("here", "from the Mac"),
    ];
    assert_eq!(clips(), expected);

    s.mac.devices.set_paused(true).unwrap();
    s.mac.copy("private");
    assert_eq!(s.push(br#"{"text": "refused"}"#).0, 503);
    settle();
    s.mac.devices.set_paused(false).unwrap();
    settle();
    assert_eq!(clips(), expected, "a copy made while paused stays out");
}

#[tokio::test(flavor = "multi_thread")]
async fn text_from_the_phone_also_reaches_a_paired_computer() {
    let s = tokio::task::spawn_blocking(start).await.unwrap();
    let pc = device("PC").watch();
    pair(&s.mac, &pc).await;
    pc.computer.connect(&s.mac.serve()).await.unwrap();
    assert!(within(Duration::from_secs(4), || s.mac.sees(&pc)).await);

    let s = tokio::task::spawn_blocking(move || {
        assert_eq!(s.push(br#"{"text": "from the phone"}"#).0, 200);
        s
    });
    let s = s.await.unwrap();
    assert!(within(Duration::from_secs(4), || pc.text() == "from the phone").await);
    assert_eq!(s.mac.saved()[0].0, "iPhone");
    assert_eq!(pc.saved()[0].0, "Mac");
}
