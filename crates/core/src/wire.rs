//! Small JSON messages over a WebSocket, shared by pairing and peer connections.

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_tungstenite::tungstenite::{Message, protocol::WebSocketConfig};
use tokio_tungstenite::{WebSocketStream, accept_async_with_config, client_async_with_config};

pub(crate) const PROTOCOL: u64 = 1;

/// Errors are messages for the user.
pub(crate) type Result<T> = std::result::Result<T, String>;

pub(crate) struct Wire<S>(WebSocketStream<S>);

impl<S: AsyncRead + AsyncWrite + Unpin> Wire<S> {
    pub(crate) async fn connect(path: &str, stream: S) -> Result<Self> {
        client_async_with_config(format!("ws://cliplilt{path}"), stream, limits())
            .await
            .map(|(socket, _)| Self(socket))
            .map_err(|_| "The other computer refused the connection. It may be unpaired.".into())
    }

    pub(crate) async fn accept(stream: S) -> Result<Self> {
        accept_async_with_config(stream, limits())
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
        let message = match self.0.next().await {
            Some(Ok(Message::Text(text))) => serde_json::from_str::<Value>(&text).ok(),
            Some(Ok(Message::Close(_)) | Err(_)) | None => {
                return Err("The connection was lost".into());
            }
            Some(Ok(_)) => None,
        };
        let message = message.ok_or("The other computer sent something unexpected")?;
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
}

/// No message is large yet, so nobody can make this computer hold much data.
fn limits() -> Option<WebSocketConfig> {
    Some(
        WebSocketConfig::default()
            .max_message_size(Some(4096))
            .max_frame_size(Some(4096)),
    )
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
