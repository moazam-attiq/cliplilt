//! The iPhone side, which only the Mac has: its HTTPS server and setup window.

use std::error::Error;
use std::net::TcpListener;
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use cliplilt_clipboard::MacClipboard;
use cliplilt_core::{Devices, History, Root, Server};
use qrcode::QrCode;
use qrcode::render::svg;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent};

use crate::{DEV, SETUP_PORT, listen, secret};

pub const PORT: u16 = if DEV { 18765 } else { 8765 };
const SETUP_LIFETIME: Duration = Duration::from_secs(10 * 60);
const WINDOW: &str = "iphone";

pub struct Iphone {
    server: Server,
    host: String,
    fingerprint: String,
}

impl Iphone {
    pub fn start(
        listener: TcpListener,
        devices: Arc<Devices>,
        history: Arc<History>,
    ) -> Result<Self, String> {
        let host = local_host()?;
        let pem = secret("root", || Ok(Root::generate()?.secret_pem().into()))?;
        let root = Root::from_secret_pem(&pem)
            .map_err(|e| format!("The saved certificate is damaged: {e}"))?;
        let fingerprint = root.fingerprint();
        let server = Server::new(&host, PORT, root, devices, Arc::new(MacClipboard), history);
        let serving = server
            .serve(listener)
            .map_err(|e| format!("Could not start: {e}"))?;
        tauri::async_runtime::spawn(serving);
        let recorder = server.clone();
        std::thread::spawn(move || recorder.record_copies("Mac"));
        Ok(Self {
            server,
            host,
            fingerprint,
        })
    }

    /// Shows the two QR codes. Setup stays open for as long as the window does.
    pub fn open_setup(&self, app: &AppHandle) -> Result<(), String> {
        if let Some(window) = app.get_webview_window(WINDOW) {
            return window.set_focus().map_err(|e| e.to_string());
        }
        let listener = listen(SETUP_PORT, "Close the Pair a Computer window first.")?;
        self.show_codes(app, listener)
            .map_err(|e| format!("Could not open setup: {e}"))
    }

    fn show_codes(&self, app: &AppHandle, listener: TcpListener) -> Result<(), Box<dyn Error>> {
        let (code, serving) = self.server.open_setup(listener, SETUP_LIFETIME)?;
        let host = &self.host;
        let values = serde_json::json!({
            "certificate": qr_svg(&format!("http://{host}:{SETUP_PORT}/setup"))?,
            "connect": qr_svg(&format!("https://{host}:{PORT}/setup/{code}"))?,
            "fingerprint": self.fingerprint,
        });
        let window = WebviewWindowBuilder::new(app, WINDOW, WebviewUrl::App("setup.html".into()))
            .title("Set Up iPhone")
            .inner_size(620.0, 560.0)
            .resizable(false)
            .initialization_script(format!("window.setup = {values}"))
            .build();
        let window = match window {
            Ok(window) => window,
            Err(e) => {
                self.server.close_setup();
                return Err(e.into());
            }
        };
        let server = self.server.clone();
        window.on_window_event(move |event| {
            if let WindowEvent::Destroyed = event {
                server.close_setup();
            }
        });
        window.set_focus()?;
        tauri::async_runtime::spawn(async move {
            serving.await;
            let _ = window.close();
        });
        Ok(())
    }
}

/// This Mac's `.local` name, which keeps working when its IP address changes.
fn local_host() -> Result<String, String> {
    let output = Command::new("/usr/sbin/scutil")
        .args(["--get", "LocalHostName"])
        .output();
    match output {
        Ok(output) if output.status.success() => {
            let name = String::from_utf8_lossy(&output.stdout);
            Ok(format!("{}.local", name.trim().to_lowercase()))
        }
        _ => Err("Could not read this Mac's local name".into()),
    }
}

fn qr_svg(text: &str) -> Result<String, qrcode::types::QrError> {
    let svg = QrCode::new(text)?.render::<svg::Color>().build();
    // Only the drawing is needed, without the XML header.
    Ok(svg[svg.find("<svg").unwrap_or(0)..].to_string())
}
