//! Every endpoint and error, over a real socket on a random free port, with a fake clipboard.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cliplilt_core::{Clipboard, ClipboardError, MAX_BYTES, Server};
use serde_json::{Value, json};

const TOKEN: &str = "test-token-0123456789";
const MIXED: &str = "Hello 👋🏽 👨‍👩‍👧\nاردو متن، کیا حال ہے؟\r\n\ttab \"quotes\" \\ end\n";

#[derive(Default)]
struct FakeClipboard {
    text: Mutex<Option<String>>,
    broken: bool,
}

impl Clipboard for FakeClipboard {
    fn read(&self) -> Result<Option<String>, ClipboardError> {
        if self.broken {
            return Err(ClipboardError);
        }
        Ok(self.text.lock().unwrap().clone())
    }

    fn write(&self, text: &str) -> Result<(), ClipboardError> {
        if self.broken {
            return Err(ClipboardError);
        }
        *self.text.lock().unwrap() = Some(text.into());
        Ok(())
    }
}

struct TestServer {
    addr: SocketAddr,
    clipboard: Arc<FakeClipboard>,
    server: Server,
}

fn start_with(clipboard: FakeClipboard) -> TestServer {
    let clipboard = Arc::new(clipboard);
    let server = Server::new(TOKEN, clipboard.clone());
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let serving = server.clone().serve(listener);
    std::thread::spawn(|| tokio::runtime::Runtime::new().unwrap().block_on(serving));
    TestServer {
        addr,
        clipboard,
        server,
    }
}

fn start() -> TestServer {
    start_with(FakeClipboard::default())
}

impl TestServer {
    /// Sends raw bytes and returns the status, headers and JSON body.
    fn send(&self, request: &[u8]) -> (u16, String, Value) {
        let mut stream = TcpStream::connect(self.addr).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        stream.write_all(request).unwrap();
        let mut response = Vec::new();
        stream.read_to_end(&mut response).unwrap();
        let response = String::from_utf8(response).unwrap();
        let (head, body) = response.split_once("\r\n\r\n").unwrap();
        let status = head.split(' ').nth(1).unwrap().parse().unwrap();
        let body = serde_json::from_str(body).unwrap();
        (status, head.to_lowercase(), body)
    }

    fn request(&self, method: &str, path: &str, headers: &str, body: &[u8]) -> (u16, Value) {
        let head =
            format!("{method} {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n{headers}\r\n");
        let (status, _, body) = self.send(&[head.as_bytes(), body].concat());
        (status, body)
    }

    fn get(&self, action: &str) -> (u16, Value) {
        self.request("GET", &format!("/{TOKEN}/{action}"), "", b"")
    }

    fn push(&self, body: &[u8]) -> (u16, Value) {
        let length = format!("Content-Length: {}\r\n", body.len());
        self.request("POST", &format!("/{TOKEN}/push"), &length, body)
    }

    fn set(&self, text: &str) {
        *self.clipboard.text.lock().unwrap() = Some(text.into());
    }

    fn text(&self) -> Option<String> {
        self.clipboard.text.lock().unwrap().clone()
    }
}

fn error(message: &str) -> Value {
    json!({"ok": false, "error": message})
}

#[test]
fn ping_answers_with_the_prototype_headers() {
    let request = format!("GET /{TOKEN}/ping HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n");
    let (status, head, body) = start().send(request.as_bytes());
    assert_eq!((status, body), (200, json!({"ok": true})));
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
fn wrong_token_or_path_is_404() {
    let s = start();
    s.set("secret");
    let expected = (404, error("wrong token or path"));
    let paths = [
        "/".to_string(),
        "/pull".to_string(),
        format!("/{TOKEN}"),
        format!("/{TOKEN}/pull/extra"),
        format!("/{TOKEN}x/pull"),
        format!("/{}/pull", &TOKEN[1..]),
        "/test-token-012345678X/pull".to_string(),
    ];
    for path in paths {
        assert_eq!(s.request("GET", &path, "", b""), expected, "{path}");
    }
    let body = br#"{"text": "x"}"#;
    let length = format!("Content-Length: {}\r\n", body.len());
    assert_eq!(s.request("POST", "/wrong/push", &length, body), expected);
    assert_eq!(s.text().as_deref(), Some("secret"));
}

#[test]
fn query_and_extra_slashes_are_ignored() {
    let s = start();
    let path = format!("//{TOKEN}/ping/?a=b");
    assert_eq!(s.request("GET", &path, "", b"").0, 200);
}

#[test]
fn wrong_action_or_method_is_refused() {
    let s = start();
    assert_eq!(s.get("push"), (404, error("GET supports ping and pull")));
    let post = s.request(
        "POST",
        &format!("/{TOKEN}/pull"),
        "Content-Length: 0\r\n",
        b"",
    );
    assert_eq!(post, (404, error("POST supports push only")));
    let put = s.request(
        "PUT",
        &format!("/{TOKEN}/push"),
        "Content-Length: 0\r\n",
        b"",
    );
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
    let path = format!("/{TOKEN}/push");
    let expected = (411, error("Content-Length missing"));
    assert_eq!(s.request("POST", &path, "", b""), expected);
    let chunked = "Transfer-Encoding: chunked\r\n";
    assert_eq!(s.request("POST", &path, chunked, b"0\r\n\r\n"), expected);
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
    let push = s.request("POST", &format!("/{TOKEN}/push"), &length, b"");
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
fn paused_sync_is_503_until_resumed() {
    let s = start();
    s.set("before");
    s.server.set_paused(true);
    assert_eq!(s.get("pull"), (503, error("sync is paused")));
    assert_eq!(s.push(br#"{"text": "x"}"#), (503, error("sync is paused")));
    assert_eq!(s.text().as_deref(), Some("before"));
    assert_eq!(s.get("ping").0, 200);

    s.server.set_paused(false);
    assert_eq!(s.get("pull").0, 200);
}
