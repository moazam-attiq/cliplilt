//! Pairing two computers with an 8-digit code.
//!
//! SPAKE2 turns the code into a strong shared key without sending the code, and
//! each connection allows one guess. Each side then sends its ID, name and
//! certificate fingerprint with an HMAC made from that key.

use std::io;
use std::net::{IpAddr, TcpListener};
use std::time::Duration;

use aws_lc_rs::hmac;
use serde_json::{Value, json};
use spake2::{Ed25519Group, Identity as Side, Password, Spake2};
use tokio::net::TcpStream;
use tokio::time::timeout;

use crate::identity::{MAX_NAME, fingerprint};
use crate::wire::{PROTOCOL, Result, SMALL, Wire, address_of, check_protocol, text};
use crate::{Computer, Peer};

const TRIES: u32 = 3;
const EXCHANGE_LIMIT: Duration = Duration::from_secs(10);
const HOST: &[u8] = b"cliplilt host";
const GUEST: &[u8] = b"cliplilt guest";

impl Computer {
    /// Returns a code to show, and a future that waits for the other computer.
    /// It ends, and closes the port, after one success, 3 tries or `lifetime`.
    /// Drop it to cancel.
    pub fn open_pairing(
        &self,
        listener: TcpListener,
        lifetime: Duration,
    ) -> io::Result<(String, impl Future<Output = Option<Peer>> + Send + use<>)> {
        listener.set_nonblocking(true)?;
        let code = new_code()?;
        let (computer, expected) = (self.clone(), code.clone());
        Ok((code, async move {
            let listener = tokio::net::TcpListener::from_std(listener).ok()?;
            let waiting = computer.wait_for_guest(listener, &expected);
            timeout(lifetime, waiting).await.ok()?
        }))
    }

    /// One guest at a time, so tries cannot be raced.
    async fn wait_for_guest(&self, listener: tokio::net::TcpListener, code: &str) -> Option<Peer> {
        let mut tries = TRIES;
        while tries > 0 {
            let Ok((stream, _)) = listener.accept().await else {
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            };
            let exchange = self.host(stream, code, &mut tries);
            if let Ok(Ok(peer)) = timeout(EXCHANGE_LIMIT, exchange).await {
                return Some(peer);
            }
        }
        None
    }

    async fn host(&self, stream: TcpStream, code: &str, tries: &mut u32) -> Result<Peer> {
        let ip = address_of(&stream)?;
        let mut wire = Wire::accept(stream, SMALL).await?;
        let result = self.host_exchange(&mut wire, ip, code, tries).await;
        match &result {
            Ok(_) => wire.close().await,
            Err(e) => wire.refuse(e).await,
        }
        result
    }

    async fn host_exchange(
        &self,
        wire: &mut Wire<TcpStream>,
        ip: IpAddr,
        code: &str,
        tries: &mut u32,
    ) -> Result<Peer> {
        let start = wire.receive("start").await?;
        check_protocol(&start)?;
        // Counted before answering, so leaving early does not give a free guess.
        *tries -= 1;
        let (state, message) = Spake2::<Ed25519Group>::start_b(
            &Password::new(code),
            &Side::new(GUEST),
            &Side::new(HOST),
        );
        let key = shared_key(state, &start)?;
        wire.send(start_message(&message)).await?;

        let (peer, cert) = self.verified(&wire.receive("confirm").await?, &key, GUEST)?;
        wire.send(self.confirm_message(&key, HOST)).await?;
        self.trust(&peer, &cert, ip)?;
        Ok(peer)
    }

    /// Pairs with the computer at `address` that is showing `code`.
    pub async fn pair_with(&self, address: &str, code: &str) -> Result<Peer> {
        let code: String = code.chars().filter(char::is_ascii_digit).collect();
        if code.len() != 8 {
            return Err("The code has 8 digits".into());
        }
        timeout(EXCHANGE_LIMIT, self.guest_exchange(address, &code))
            .await
            .unwrap_or_else(|_| Err("The other computer did not answer in time".into()))
    }

    async fn guest_exchange(&self, address: &str, code: &str) -> Result<Peer> {
        let stream = TcpStream::connect(address)
            .await
            .map_err(|_| "Could not reach the other computer, or its code has expired")?;
        let ip = address_of(&stream)?;
        let mut wire = Wire::connect("/pair", stream, SMALL).await?;
        let (state, message) = Spake2::<Ed25519Group>::start_a(
            &Password::new(code),
            &Side::new(GUEST),
            &Side::new(HOST),
        );
        wire.send(start_message(&message)).await?;
        let start = wire.receive("start").await?;
        check_protocol(&start)?;
        let key = shared_key(state, &start)?;

        wire.send(self.confirm_message(&key, GUEST)).await?;
        let (peer, cert) = self.verified(&wire.receive("confirm").await?, &key, HOST)?;
        self.trust(&peer, &cert, ip)?;
        wire.close().await;
        Ok(peer)
    }

    fn confirm_message(&self, key: &hmac::Key, side: &[u8]) -> Value {
        let details = json!({
            "id": self.identity.id,
            "name": self.identity.name,
            "fingerprint": fingerprint(&self.identity.cert),
        })
        .to_string();
        let mac = hmac::sign(key, &signed_bytes(side, &details));
        json!({"type": "confirm", "details": details, "mac": crate::to_hex(mac.as_ref())})
    }

    /// Checks the HMAC, then returns the other computer and its fingerprint.
    fn verified(&self, confirm: &Value, key: &hmac::Key, side: &[u8]) -> Result<(Peer, String)> {
        let details = text(confirm, "details")?;
        let mac = from_hex(text(confirm, "mac")?)?;
        hmac::verify(key, &signed_bytes(side, details), &mac).map_err(|_| "Wrong code")?;

        let details: Value = serde_json::from_str(details)
            .map_err(|_| "The other computer's details are damaged")?;
        let peer = Peer {
            id: text(&details, "id")?.into(),
            name: text(&details, "name")?.trim().into(),
        };
        let cert = text(&details, "fingerprint")?;
        let valid = (1..=MAX_NAME).contains(&peer.id.len())
            && peer.id.bytes().all(|b| b.is_ascii_alphanumeric())
            && (1..=MAX_NAME).contains(&peer.name.chars().count())
            && !peer.name.chars().any(char::is_control)
            && cert.len() == 64
            && cert.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        if !valid {
            return Err("The other computer's details are damaged".into());
        }
        if peer.id == self.identity.id {
            return Err("This is the same computer".into());
        }
        Ok((peer, cert.into()))
    }

    fn trust(&self, peer: &Peer, cert: &str, ip: IpAddr) -> Result<()> {
        self.devices
            .add_computer(peer, cert)
            .and_then(|_| self.devices.set_address(&peer.id, ip))
            .map_err(|e| format!("Could not save the paired computer: {e}"))
    }
}

fn start_message(message: &[u8]) -> Value {
    json!({"type": "start", "protocol": PROTOCOL, "spake2": crate::to_hex(message)})
}

fn shared_key(state: Spake2<Ed25519Group>, start: &Value) -> Result<hmac::Key> {
    let key = state
        .finish(&from_hex(text(start, "spake2")?)?)
        .map_err(|_| "The other computer sent something unexpected")?;
    Ok(hmac::Key::new(hmac::HMAC_SHA256, &key))
}

/// Includes the side, so a message cannot be sent back to its own author.
fn signed_bytes(side: &[u8], details: &str) -> Vec<u8> {
    [side, b"\n", details.as_bytes()].concat()
}

/// 8 random digits, each code equally likely.
fn new_code() -> io::Result<String> {
    loop {
        let number = getrandom::u32().map_err(io::Error::other)?;
        if number < 4_200_000_000 {
            return Ok(format!("{:08}", number % 100_000_000));
        }
    }
}

fn from_hex(text: &str) -> Result<Vec<u8>> {
    let digits: Option<Vec<u8>> = text.chars().map(|c| Some(c.to_digit(16)? as u8)).collect();
    match digits {
        Some(digits) if digits.len() % 2 == 0 => Ok(digits
            .chunks(2)
            .map(|pair| pair[0] << 4 | pair[1])
            .collect()),
        _ => Err("The other computer sent something unexpected".into()),
    }
}
