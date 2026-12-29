use std::io;
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::extract::{Request, State};
use axum::http::{Method, StatusCode, header};
use axum::response::Response;
use serde_json::{Value, json};
use subtle::ConstantTimeEq;

use crate::{Clipboard, ClipboardError};

/// Limit for a pushed request body and for pulled text.
pub const MAX_BYTES: usize = 1_000_000;

type Reply = (StatusCode, Value);

/// The HTTP server the iPhone Shortcuts talk to.
#[derive(Clone)]
pub struct Server {
    token: Arc<str>,
    clipboard: Arc<dyn Clipboard>,
    paused: Arc<AtomicBool>,
}

impl Server {
    pub fn new(token: &str, clipboard: Arc<dyn Clipboard>) -> Self {
        Self {
            token: token.into(),
            clipboard,
            paused: Arc::default(),
        }
    }

    pub fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Ordering::Relaxed);
    }

    /// Serves until the process ends. Must be called inside a tokio runtime.
    pub async fn serve(self, listener: TcpListener) -> io::Result<()> {
        listener.set_nonblocking(true)?;
        let listener = tokio::net::TcpListener::from_std(listener)?;
        axum::serve(listener, Router::new().fallback(handle).with_state(self)).await
    }

    async fn reply(&self, request: Request) -> Reply {
        let path = request.uri().path().trim_matches('/').to_string();
        let action = match path.split_once('/') {
            Some((token, action))
                if !action.contains('/')
                    && bool::from(token.as_bytes().ct_eq(self.token.as_bytes())) =>
            {
                action
            }
            _ => return error(StatusCode::NOT_FOUND, "wrong token or path"),
        };
        match (request.method(), action) {
            (&Method::GET, "ping") => (StatusCode::OK, json!({"ok": true})),
            (&Method::GET, "pull") => self.pull().await,
            (&Method::POST, "push") => self.push(request).await,
            (&Method::GET, _) => error(StatusCode::NOT_FOUND, "GET supports ping and pull"),
            (&Method::POST, _) => error(StatusCode::NOT_FOUND, "POST supports push only"),
            _ => error(StatusCode::METHOD_NOT_ALLOWED, "use GET or POST"),
        }
    }

    async fn pull(&self) -> Reply {
        if self.paused.load(Ordering::Relaxed) {
            return error(StatusCode::SERVICE_UNAVAILABLE, "sync is paused");
        }
        match self.with_clipboard(|clipboard| clipboard.read()).await {
            Err(ClipboardError) => error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "could not read the clipboard",
            ),
            Ok(Some(text)) if text.len() > MAX_BYTES => {
                error(StatusCode::PAYLOAD_TOO_LARGE, "text is over 1 MB")
            }
            Ok(Some(text)) if !text.is_empty() => {
                (StatusCode::OK, json!({"ok": true, "text": text}))
            }
            Ok(_) => error(StatusCode::NOT_FOUND, "Mac clipboard has no text"),
        }
    }

    async fn push(&self, request: Request) -> Reply {
        if self.paused.load(Ordering::Relaxed) {
            return error(StatusCode::SERVICE_UNAVAILABLE, "sync is paused");
        }
        let size = request.headers().get(header::CONTENT_LENGTH);
        let Some(size) = size.and_then(|v| v.to_str().ok()?.parse::<usize>().ok()) else {
            return error(StatusCode::LENGTH_REQUIRED, "Content-Length missing");
        };
        if size > MAX_BYTES {
            return error(StatusCode::PAYLOAD_TOO_LARGE, "text is over 1 MB");
        }
        let Ok(body) = to_bytes(request.into_body(), MAX_BYTES).await else {
            return error(StatusCode::BAD_REQUEST, "body is incomplete");
        };
        let mut body = match serde_json::from_slice(&body) {
            Ok(Value::Object(body)) => body,
            Ok(_) => return error(StatusCode::BAD_REQUEST, "body is not a JSON object"),
            Err(_) => return error(StatusCode::BAD_REQUEST, "body is not valid JSON"),
        };
        let text = match body.remove("text") {
            Some(Value::String(text)) if !text.is_empty() => text,
            Some(_) => {
                return error(StatusCode::BAD_REQUEST, "'text' is empty or not a string");
            }
            None => {
                let keys: Vec<_> = body.keys().collect();
                let message = format!("key 'text' missing, got {keys:?}");
                return error(StatusCode::BAD_REQUEST, &message);
            }
        };
        let chars = text.chars().count();
        match self
            .with_clipboard(move |clipboard| clipboard.write(&text))
            .await
        {
            Ok(()) => (StatusCode::OK, json!({"ok": true, "chars": chars})),
            Err(ClipboardError) => error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "could not write the clipboard",
            ),
        }
    }

    /// Clipboard calls can block on another app, so they stay off the async threads.
    async fn with_clipboard<T: Send + 'static>(
        &self,
        run: impl FnOnce(&dyn Clipboard) -> Result<T, ClipboardError> + Send + 'static,
    ) -> Result<T, ClipboardError> {
        let clipboard = self.clipboard.clone();
        tokio::task::spawn_blocking(move || run(&*clipboard))
            .await
            .unwrap_or(Err(ClipboardError))
    }
}

async fn handle(State(server): State<Server>, request: Request) -> Response {
    let (status, body) = server.reply(request).await;
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "application/json; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-store")
        .body(Body::from(body.to_string()))
        .expect("status and headers are valid")
}

fn error(status: StatusCode, message: &str) -> Reply {
    (status, json!({"ok": false, "error": message}))
}
