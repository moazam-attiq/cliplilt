//! Small JSON messages over a WebSocket, shared by pairing and peer connections.

use std::net::IpAddr;

use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::{Message, protocol::WebSocketConfig};
use tokio_tungstenite::{WebSocketStream, accept_async_with_config, client_async_with_config};

/// Version 2 added the counter and clips.
pub(crate) const PROTOCOL: u64 = 2;

/// Message limits, so nobody can make this computer hold much data. Strangers can
/// send only small messages.
pub(crate) const SMALL: usize = 4096;
/// A clip of 1 MB grows to 6 MB if JSON has to escape every character.
pub(crate) const CLIP: usize = 6 * crate::MAX_BYTES + SMALL;

/// Errors are messages for the user.
pub(crate) type Result<T> = std::result::Result<T, String>;

pub(crate) struct Wire<S>(WebSocketStream<S>);

impl<S: AsyncRead + AsyncWrite + Unpin> Wire<S> {
    pub(crate) async fn connect(path: &str, stream: S, limit: usize) -> Result<Self> {
        client_async_with_config(format!("ws://cliplilt{path}"), stream, limits(limit))
            .await
            .map(|(socket, _)| Self(socket))
            .map_err(|_| "The other computer refused the connection. It may be unpaired.".into())
    }

    pub(crate) async fn accept(stream: S, limit: usize) -> Result<Self> {
        accept_async_with_config(stream, limits(limit))
            .await
            .map(Self)
            .map_err(|e| e.to_string())
    }

    pub(crate) async fn send(&mut self, message: Value) -> Result<()> {
        self.0
            .send(Message::text(message.to_string()))
            .await
            .map_err(|_| "The connection was lost".into())
    }

    /// Waits for a message of this type. The other side's error becomes ours.
    pub(crate) async fn receive(&mut self, kind: &str) -> Result<Value> {
        let message = loop {
            let Some(Ok(message)) = self.0.next().await else {
                return Err("The connection was lost".into());
            };
            if let Some(message) = decode(message)? {
                break message;
            }
        };
        if message["type"] == "error" {
            return Err(text(&message, "error")?.chars().take(200).collect());
        }
        if message["type"] != kind {
            return Err("The other computer sent something unexpected".into());
        }
        Ok(message)
    }

    /// Reports an error to the other side, if it is still listening.
    pub(crate) async fn refuse(&mut self, error: &str) {
        let _ = self.send(json!({"type": "error", "error": error})).await;
        self.close().await;
    }

    pub(crate) async fn close(&mut self) {
        let _ = self.0.close(None).await;
    }

    /// Halves that work at the same time, so two large clips cannot block each other.
    #[allow(clippy::type_complexity)]
    pub(crate) fn split(
        self,
    ) -> (
        SplitSink<WebSocketStream<S>, Message>,
        SplitStream<WebSocketStream<S>>,
    ) {
        self.0.split()
    }
}

/// The JSON in a message, or `None` for a sign of life.
pub(crate) fn decode(message: Message) -> Result<Option<Value>> {
    match message {
        Message::Text(text) => serde_json::from_str(&text)
            .map(Some)
            .map_err(|_| "The other computer sent something unexpected".into()),
        Message::Ping(_) | Message::Pong(_) => Ok(None),
        Message::Close(_) => Err("The connection was lost".into()),
        _ => Err("The other computer sent something unexpected".into()),
    }
}

fn limits(size: usize) -> Option<WebSocketConfig> {
    Some(
        WebSocketConfig::default()
            .max_message_size(Some(size))
            .max_frame_size(Some(size)),
    )
}

pub(crate) fn address_of(stream: &TcpStream) -> Result<IpAddr> {
    let address = stream.peer_addr();
    address
        .map(|a| a.ip())
        .map_err(|_| "The connection was lost".into())
}

/// Counters stay far below the point where adding one could overflow.
const COUNTERS: std::ops::Range<u64> = 0..1 << 53;

/// A sign of life that also tells the highest counter. Version 0.1.0 ignores it.
pub(crate) fn ping(counter: u64) -> Message {
    Message::Ping(counter.to_be_bytes().to_vec().into())
}

pub(crate) fn pinged(message: &Message) -> Option<u64> {
    let Message::Ping(bytes) = message else {
        return None;
    };
    let counter = u64::from_be_bytes(bytes.as_ref().try_into().ok()?);
    COUNTERS.contains(&counter).then_some(counter)
}

pub(crate) fn counter(message: &Value) -> Result<u64> {
    message["counter"]
        .as_u64()
        .filter(|counter| COUNTERS.contains(counter))
        .ok_or_else(|| "The other computer left out 'counter'".into())
}

pub(crate) fn text<'a>(message: &'a Value, key: &str) -> Result<&'a str> {
    message[key]
        .as_str()
        .ok_or_else(|| format!("The other computer left out '{key}'"))
}

pub(crate) fn check_protocol(message: &Value) -> Result<()> {
    if message["protocol"] == PROTOCOL {
        Ok(())
    } else {
        Err("The two computers have different ClipLilt versions. Update both.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ping_carries_only_sensible_counters() {
        for counter in [0, 41, COUNTERS.end - 1] {
            assert_eq!(pinged(&ping(counter)), Some(counter));
        }
        assert_eq!(pinged(&ping(COUNTERS.end)), None);
        assert_eq!(pinged(&ping(u64::MAX)), None);
        // Version 0.1.0 sends empty ones.
        assert_eq!(pinged(&Message::Ping(Default::default())), None);
    }
}
