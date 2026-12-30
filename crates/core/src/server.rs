use std::io;
use std::net::TcpListener;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::extract::{Request, State};
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::response::Response;
use axum::routing::get;
use axum_server::tls_rustls::RustlsConfig;
use serde_json::{Value, json};

use crate::setup::{Setup, token_page};
use crate::{Clipboard, ClipboardError, Devices, History, Root};

/// Limit for a pushed request body and for pulled text.
pub const MAX_BYTES: usize = 1_000_000;

/// How often to look for a new copy. macOS has no event for it.
const POLL: Duration = Duration::from_millis(250);

type Reply = (StatusCode, Value);

/// The HTTPS server the iPhone Shortcuts talk to.
#[derive(Clone)]
pub struct Server {
    host: Arc<str>,
    /// `https://<host>:<port>`, as the iPhone sees it.
    pub(crate) address: Arc<str>,
    pub(crate) root: Arc<Root>,
    pub(crate) devices: Arc<Devices>,
    pub(crate) setup: Arc<Mutex<Option<Setup>>>,
    clipboard: Arc<dyn Clipboard>,
    history: Arc<History>,
    /// Held while a clip moves between the clipboard and history, so a clip from the
    /// iPhone is saved as such before `record_copies` notices it.
    moving: Arc<Mutex<()>>,
}

impl Server {
    /// `host` is this computer's `.local` name.
    pub fn new(
        host: &str,
        port: u16,
        root: Root,
        devices: Arc<Devices>,
        clipboard: Arc<dyn Clipboard>,
        history: Arc<History>,
    ) -> Self {
        Self {
            host: host.into(),
            address: format!("https://{host}:{port}").into(),
            root: root.into(),
            devices,
            setup: Arc::default(),
            clipboard,
            history,
            moving: Arc::default(),
        }
    }

    /// Saves everything copied on this computer from now on, unless paused.
    /// Never returns, so it needs its own thread.
    pub fn record_copies(&self, source: &str) {
        let mut seen = self.clipboard.version();
        loop {
            std::thread::sleep(POLL);
            let _moving = self.moving.lock().unwrap_or_else(PoisonError::into_inner);
            let version = self.clipboard.version();
            if version == seen {
                continue;
            }
            seen = version;
            // If the setting cannot be read, assume paused.
            if !self.devices.paused().unwrap_or(true)
                && let Ok(Some(text)) = self.clipboard.read()
            {
                // Losing one entry is better than stopping.
                let _ = self.history.add(source, &text);
            }
        }
    }

    /// Serves until the process ends, with a certificate made for this run.
    pub fn serve(
        &self,
        listener: TcpListener,
    ) -> io::Result<impl Future<Output = io::Result<()>> + Send + use<>> {
        let config = self
            .root
            .server_config(&self.host)
            .map_err(|e| io::Error::other(e.to_string()))?;
        let routes = Router::new()
            .route("/setup/{code}", get(token_page))
            .fallback(handle)
            .with_state(self.clone());
        Ok(async move {
            let config = RustlsConfig::from_config(Arc::new(config));
            axum_server::from_tcp_rustls(listener, config)?
                .http1_only()
                .serve(routes.into_make_service())
                .await
        })
    }

    async fn reply(&self, request: Request) -> Reply {
        match self.devices.knows(token(request.headers())) {
            Ok(true) => {}
            Ok(false) => return error(StatusCode::UNAUTHORIZED, "unknown or removed device"),
            Err(_) => {
                return error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "could not read the device list",
                );
            }
        }
        let path = request.uri().path().to_string();
        match (request.method(), path.trim_matches('/')) {
            (&Method::GET, "ping") => (StatusCode::OK, json!({"ok": true})),
            // If the setting cannot be read, assume paused.
            (&Method::GET, "pull") | (&Method::POST, "push")
                if self.devices.paused().unwrap_or(true) =>
            {
                error(StatusCode::SERVICE_UNAVAILABLE, "sync is paused")
            }
            (&Method::GET, "pull") => self.pull().await,
            (&Method::POST, "push") => self.push(request).await,
            (&Method::GET, _) => error(StatusCode::NOT_FOUND, "GET supports ping and pull"),
            (&Method::POST, _) => error(StatusCode::NOT_FOUND, "POST supports push only"),
            _ => error(StatusCode::METHOD_NOT_ALLOWED, "use GET or POST"),
        }
    }

    async fn pull(&self) -> Reply {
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
        let (history, moving) = (self.history.clone(), self.moving.clone());
        match self
            .with_clipboard(move |clipboard| {
                let _moving = moving.lock().unwrap_or_else(PoisonError::into_inner);
                clipboard.write(&text)?;
                // The text did arrive, so a history problem is no reason to fail.
                let _ = history.add("iPhone", &text);
                Ok(())
            })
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

/// The token from `Authorization: Bearer <token>`. The word `Bearer` is optional,
/// so the token can be pasted straight into a Shortcut's header field.
fn token(headers: &HeaderMap) -> &str {
    let value = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .trim();
    value.strip_prefix("Bearer ").unwrap_or(value).trim()
}

async fn handle(State(server): State<Server>, request: Request) -> Response {
    respond(server.reply(request).await)
}

pub(crate) fn respond((status, body): Reply) -> Response {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "application/json; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-store")
        .body(Body::from(body.to_string()))
        .expect("status and headers are valid")
}

pub(crate) fn error(status: StatusCode, message: &str) -> Reply {
    (status, json!({"ok": false, "error": message}))
}
