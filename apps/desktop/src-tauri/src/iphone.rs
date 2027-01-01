//! The iPhone side: its HTTPS server and setup.

use std::error::Error;
use std::net::TcpListener;
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use cliplilt_core::{ClipSync, Devices, Root, Server, local_name};
use qrcode::QrCode;
use qrcode::render::svg;
use serde_json::{Value, json};
use tauri::State;

use crate::pairing::Shared;
use crate::{DEV, SETUP_PORT, secret};

const MAC: bool = cfg!(target_os = "macos");
pub const PORT: u16 = if DEV { 18765 } else { 8765 };
const SETUP_LIFETIME: Duration = Duration::from_secs(10 * 60);

pub struct Iphone {
    server: Server,
    host: String,
    fingerprint: String,
}

impl Iphone {
    pub fn start(
        listener: TcpListener,
        devices: Arc<Devices>,
        sync: ClipSync,
    ) -> Result<Self, String> {
        let host = local_host(&devices)?;
        let pem = secret("root", || Ok(Root::generate()?.secret_pem().into()))?;
        let root = Root::from_secret_pem(&pem)
            .map_err(|e| format!("The saved certificate is damaged: {e}"))?;
        let fingerprint = root.fingerprint();
        let server = Server::new(&host, PORT, root, devices, sync);
        let serving = server
            .serve(listener)
            .map_err(|e| format!("Could not start: {e}"))?;
        tauri::async_runtime::spawn(serving);
        Ok(Self {
            server,
            host,
            fingerprint,
        })
    }
}

/// Closes setup when it is dropped, however it ends.
struct Open(Server);

impl Drop for Open {
    fn drop(&mut self) {
        self.0.close_setup();
    }
}

/// Opens setup and returns its two QR codes.
#[tauri::command]
pub async fn new_phone(iphone: State<'_, Iphone>, pairing: Shared<'_>) -> Result<Value, String> {
    if !MAC && !pairing.announced() {
        return Err("An iPhone can't find this PC on the network. Reopen ClipLilt".into());
    }
    let failed = |e: &dyn Error| format!("Could not open setup: {e}");
    pairing
        .use_setup_port(|listener| {
            let (code, serving) = iphone
                .server
                .open_setup(listener, SETUP_LIFETIME)
                .map_err(|e| failed(&e))?;
            let open = Open(iphone.server.clone());
            let host = &iphone.host;
            let qr = |address: String| qr_svg(&address).map_err(|e| failed(&e));
            let codes = json!({
                "certificate": qr(format!("http://{host}:{SETUP_PORT}/setup"))?,
                "connect": qr(format!("https://{host}:{PORT}/setup/{code}"))?,
                "fingerprint": iphone.fingerprint,
            });
            let running = async move {
                let _open = open;
                serving.await;
                "These codes have expired".into()
            };
            Ok((codes, running))
        })
        .await
}

/// A `.local` name, which keeps working when the IP address changes. A Mac has its
/// own. Windows may not answer to one, so a PC uses the name ClipLilt announces.
fn local_host(devices: &Devices) -> Result<String, String> {
    if !MAC {
        let id = devices.own_id();
        return id
            .map(|id| local_name(&id))
            .map_err(|e| format!("Problem with the device list: {e}"));
    }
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
