//! iPhone setup. A plain HTTP page offers only the root certificate. The token is
//! shown on an HTTPS page, whose one-time code reaches the phone in a QR code.

use std::io;
use std::net::{SocketAddr, TcpListener};
use std::sync::PoisonError;
use std::time::Duration;

use axum::Router;
use axum::extract::{Path, State};
use axum::http::{StatusCode, header};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::get;
use axum_server::Handle;
use subtle::ConstantTimeEq;

use crate::server::{HEADER_LIMIT, Server, error, respond};

pub(crate) struct Setup {
    code: String,
    /// Created when the phone first opens the page, so a reload shows the same one.
    token: Option<String>,
    http: Handle<SocketAddr>,
}

impl Server {
    /// Opens setup and returns its one-time code, plus a future that serves the
    /// certificate page until `close_setup` is called or `lifetime` has passed.
    pub fn open_setup(
        &self,
        listener: TcpListener,
        lifetime: Duration,
    ) -> io::Result<(String, impl Future<Output = ()> + Send + use<>)> {
        self.close_setup();
        let code = crate::random_secret()?;
        let http = Handle::new();
        *self.setup.lock().unwrap_or_else(PoisonError::into_inner) = Some(Setup {
            code: code.clone(),
            token: None,
            http: http.clone(),
        });

        let server = self.clone();
        let own_code = code.clone();
        let serving = async move {
            let pages = Router::new()
                .route("/setup", get(certificate_page))
                .route("/setup/root.cer", get(root_certificate))
                .with_state(server.clone());
            if let Ok(mut serving) = axum_server::from_tcp(listener) {
                let mut builder = serving.http_builder().http1();
                builder.header_read_timeout(HEADER_LIMIT);
                let serving = serving
                    .handle(http.clone())
                    .serve(pages.into_make_service());
                let _ = tokio::time::timeout(lifetime, serving).await;
            }
            http.shutdown();
            let mut setup = server.setup.lock().unwrap_or_else(PoisonError::into_inner);
            if setup.as_ref().is_some_and(|s| s.code == own_code) {
                *setup = None;
            }
        };
        Ok((code, serving))
    }

    pub fn close_setup(&self) {
        let mut setup = self.setup.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(setup) = setup.take() {
            setup.http.shutdown();
        }
    }

    /// The new phone's token, or `None` if the code is wrong or setup is closed.
    fn token_for(&self, code: &str) -> Result<Option<String>, Box<dyn std::error::Error>> {
        let mut setup = self.setup.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(setup) = setup
            .as_mut()
            .filter(|s| bool::from(s.code.as_bytes().ct_eq(code.as_bytes())))
        else {
            return Ok(None);
        };
        if setup.token.is_none() {
            let token = crate::random_secret()?;
            self.devices.add_phone(&token)?;
            setup.token = Some(token);
        }
        Ok(setup.token.clone())
    }
}

pub(crate) async fn token_page(State(server): State<Server>, Path(code): Path<String>) -> Response {
    match server.token_for(&code) {
        Ok(Some(token)) => {
            let page = include_str!("pages/token.html")
                .replace("{{address}}", &server.address)
                .replace("{{token}}", &token);
            ([(header::CACHE_CONTROL, "no-store")], Html(page)).into_response()
        }
        Ok(None) => respond(error(
            StatusCode::NOT_FOUND,
            "setup is closed, open it again on the computer",
        )),
        Err(_) => respond(error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "could not save this phone",
        )),
    }
}

async fn certificate_page() -> Response {
    let page = Html(include_str!("pages/certificate.html"));
    ([(header::CACHE_CONTROL, "no-store")], page).into_response()
}

async fn root_certificate(State(server): State<Server>) -> Response {
    let kind = [(header::CONTENT_TYPE, "application/x-x509-ca-cert")];
    (kind, server.root.der().to_vec()).into_response()
}
