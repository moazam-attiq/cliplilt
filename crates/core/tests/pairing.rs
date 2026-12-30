//! Two computers pairing and connecting over real sockets on random free ports.

use std::net::TcpListener;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use cliplilt_core::{Computer, Devices, Identity, Peer};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use spake2::{Ed25519Group, Identity as Side, Password, Spake2};
use tokio::net::TcpStream;
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{WebSocketStream, accept_async, client_async};

const MINUTE: Duration = Duration::from_secs(60);

struct Device {
    computer: Computer,
    devices: Arc<Devices>,
}

fn device(name: &str) -> Device {
    let devices = Arc::new(Devices::open(Path::new(":memory:")).unwrap());
    let identity = Identity::generate(&devices.own_id().unwrap(), name).unwrap();
    Device {
        computer: Computer::new(identity, devices.clone()),
        devices,
    }
}

impl Device {
    fn names(&self) -> Vec<String> {
        let computers = self.devices.computers().unwrap();
        computers.into_iter().map(|c| c.name).collect()
    }

    /// Shows a code and returns the address, the code and the waiting task.
    fn show_code(&self, lifetime: Duration) -> (String, String, JoinHandle<Option<Peer>>) {
        let (listener, address) = listen();
        let (code, waiting) = self.computer.open_pairing(listener, lifetime).unwrap();
        (address, code, tokio::spawn(waiting))
    }

    fn serve(&self) -> String {
        let (listener, address) = listen();
        tokio::spawn(self.computer.serve_peers(listener).unwrap());
        address
    }
}

fn listen() -> (TcpListener, String) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    (listener, address)
}

async fn pair(host: &Device, guest: &Device) {
    let (address, code, waiting) = host.show_code(MINUTE);
    guest.computer.pair_with(&address, &code).await.unwrap();
    waiting.await.unwrap().unwrap();
}

/// A code that is certainly wrong.
fn wrong(code: &str) -> String {
    let first = if code.starts_with('0') { '1' } else { '0' };
    format!("{first}{}", &code[1..])
}

/// Pairing ended because the tries ran out, well before the code expired.
async fn ran_out_of_tries(waiting: JoinHandle<Option<Peer>>) -> bool {
    let ended = tokio::time::timeout(Duration::from_secs(5), waiting).await;
    matches!(ended, Ok(Ok(None)))
}

async fn is_closed(address: &str) -> bool {
    TcpStream::connect(address).await.is_err()
}

#[tokio::test(flavor = "multi_thread")]
async fn right_code_pairs_both_sides_and_closes_the_port() {
    let (mac, pc) = (device("Mac"), device("PC"));
    let (address, code, waiting) = mac.show_code(MINUTE);
    assert!(code.len() == 8 && code.bytes().all(|b| b.is_ascii_digit()));

    let spaced = format!(" {} {} ", &code[..4], &code[4..]);
    let host = pc.computer.pair_with(&address, &spaced).await.unwrap();
    let guest = waiting.await.unwrap().unwrap();
    assert_eq!((host.name.as_str(), guest.name.as_str()), ("Mac", "PC"));
    assert_eq!(mac.devices.computers().unwrap(), [guest]);
    assert_eq!(pc.devices.computers().unwrap(), [host]);
    assert!(is_closed(&address).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn paired_computers_connect_both_ways() {
    let (mac, pc) = (device("Mac"), device("PC"));
    pair(&mac, &pc).await;
    let (mac_address, pc_address) = (mac.serve(), pc.serve());
    for _ in 0..2 {
        assert_eq!(pc.computer.connect(&mac_address).await.unwrap().name, "Mac");
        assert_eq!(mac.computer.connect(&pc_address).await.unwrap().name, "PC");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn trust_survives_reopening_the_database() {
    let path = std::env::temp_dir().join(format!("cliplilt-pair-{}.sqlite", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let pc = device("PC");
    let devices = Arc::new(Devices::open(&path).unwrap());
    let identity = Identity::generate(&devices.own_id().unwrap(), "Mac").unwrap();
    let mac = Device {
        computer: Computer::new(identity, devices.clone()),
        devices,
    };
    pair(&mac, &pc).await;
    let saved = mac.devices.computers().unwrap();
    drop(mac);
    assert_eq!(Devices::open(&path).unwrap().computers().unwrap(), saved);
    std::fs::remove_file(&path).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn three_wrong_codes_end_pairing_and_save_nothing() {
    let (mac, pc) = (device("Mac"), device("PC"));
    let (address, code, waiting) = mac.show_code(MINUTE);
    for _ in 0..3 {
        let result = pc.computer.pair_with(&address, &wrong(&code)).await;
        assert_eq!(result.unwrap_err(), "Wrong code");
    }
    assert!(ran_out_of_tries(waiting).await);
    assert!(is_closed(&address).await);
    assert!(pc.computer.pair_with(&address, &code).await.is_err());
    assert!(mac.names().is_empty() && pc.names().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_right_code_still_works_after_two_mistakes() {
    let (mac, pc) = (device("Mac"), device("PC"));
    let (address, code, waiting) = mac.show_code(MINUTE);
    for _ in 0..2 {
        assert!(
            pc.computer
                .pair_with(&address, &wrong(&code))
                .await
                .is_err()
        );
    }
    // A typo in the length is caught here and costs no try.
    assert!(pc.computer.pair_with(&address, "1234567").await.is_err());
    pc.computer.pair_with(&address, &code).await.unwrap();
    assert!(waiting.await.unwrap().is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn leaving_before_the_answer_is_checked_still_costs_a_try() {
    let mac = device("Mac");
    let (address, _, waiting) = mac.show_code(MINUTE);
    for _ in 0..3 {
        let mut socket = raw_client(&address).await;
        socket.send(start(1)).await.unwrap();
        let reply = read(&mut socket).await;
        assert_eq!(reply["type"], "start");
    }
    assert!(ran_out_of_tries(waiting).await);
    assert!(is_closed(&address).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn code_expires() {
    let (mac, pc) = (device("Mac"), device("PC"));
    let (address, code, waiting) = mac.show_code(Duration::from_millis(100));
    assert_eq!(waiting.await.unwrap(), None);
    assert!(is_closed(&address).await);
    assert!(pc.computer.pair_with(&address, &code).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn cancelling_closes_the_port() {
    let (address, _, waiting) = device("Mac").show_code(MINUTE);
    waiting.abort();
    assert!(waiting.await.unwrap_err().is_cancelled());
    assert!(is_closed(&address).await);
}

/// Someone between the two computers changes one of the guest's details.
#[tokio::test(flavor = "multi_thread")]
async fn changed_details_are_rejected() {
    for field in ["name", "fingerprint"] {
        let (mac, pc) = (device("Mac"), device("PC"));
        let (address, code, _waiting) = mac.show_code(MINUTE);
        let (listener, middle) = listen();
        listener.set_nonblocking(true).unwrap();
        let listener = tokio::net::TcpListener::from_std(listener).unwrap();
        tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut guest = accept_async(stream).await.unwrap();
            let mut host = raw_client(&address).await;
            while let Some(Ok(message)) = guest.next().await {
                let mut message: Value = serde_json::from_str(message.to_text().unwrap()).unwrap();
                if message["type"] == "confirm" {
                    let details = message["details"].as_str().unwrap();
                    let mut details: Value = serde_json::from_str(details).unwrap();
                    details[field] = json!("ab".repeat(32));
                    message["details"] = json!(details.to_string());
                }
                host.send(Message::text(message.to_string())).await.unwrap();
                let Some(Ok(reply)) = host.next().await else {
                    return;
                };
                guest.send(reply).await.unwrap();
            }
        });
        let result = pc.computer.pair_with(&middle, &code).await;
        assert_eq!(result.unwrap_err(), "Wrong code", "{field}");
        assert!(mac.names().is_empty() && pc.names().is_empty());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn unknown_and_removed_computers_are_refused() {
    let (mac, pc, stranger) = (device("Mac"), device("PC"), device("Stranger"));
    pair(&mac, &pc).await;
    let (mac_address, pc_address) = (mac.serve(), pc.serve());
    assert!(stranger.computer.connect(&mac_address).await.is_err());
    pc.computer.connect(&mac_address).await.unwrap();

    let id = &mac.devices.computers().unwrap()[0].id;
    mac.devices.remove(id).unwrap();
    // The PC still trusts the Mac, but the Mac refuses it in both directions.
    assert_eq!(pc.names(), ["Mac"]);
    assert!(pc.computer.connect(&mac_address).await.is_err());
    assert!(mac.computer.connect(&pc_address).await.is_err());

    pair(&mac, &pc).await;
    pc.computer.connect(&mac_address).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_computer_cannot_pair_with_itself() {
    let mac = device("Mac");
    let (address, code, _waiting) = mac.show_code(MINUTE);
    let result = mac.computer.pair_with(&address, &code).await;
    assert_eq!(result.unwrap_err(), "This is the same computer");
    assert!(mac.names().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn another_version_gets_a_clear_error_and_costs_no_try() {
    let (mac, pc) = (device("Mac"), device("PC"));
    let (address, code, waiting) = mac.show_code(MINUTE);
    for _ in 0..4 {
        let mut socket = raw_client(&address).await;
        socket.send(start(2)).await.unwrap();
        let reply = read(&mut socket).await;
        assert_eq!(reply["type"], "error");
        assert!(
            reply["error"]
                .as_str()
                .unwrap()
                .contains("different ClipLilt versions")
        );
    }
    pc.computer.pair_with(&address, &code).await.unwrap();
    assert!(waiting.await.unwrap().is_some());
}

async fn raw_client(address: &str) -> WebSocketStream<TcpStream> {
    let stream = TcpStream::connect(address).await.unwrap();
    client_async("ws://cliplilt/pair", stream).await.unwrap().0
}

fn start(protocol: u32) -> Message {
    let (_, message) = Spake2::<Ed25519Group>::start_a(
        &Password::new("00000000"),
        &Side::new(b"cliplilt guest"),
        &Side::new(b"cliplilt host"),
    );
    let hex: String = message.iter().map(|b| format!("{b:02x}")).collect();
    Message::text(json!({"type": "start", "protocol": protocol, "spake2": hex}).to_string())
}

async fn read(socket: &mut WebSocketStream<TcpStream>) -> Value {
    let message = socket.next().await.unwrap().unwrap();
    serde_json::from_str(message.to_text().unwrap()).unwrap()
}
