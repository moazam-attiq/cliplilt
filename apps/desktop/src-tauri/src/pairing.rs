//! Pairing with other computers: the window, its commands and the peer listener.

use std::net::TcpListener;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use cliplilt_core::{ClipSync, Computer, Devices, Discovery, Identity};
use serde_json::{Value, json};
use tauri::async_runtime::JoinHandle;
use tauri::{App, AppHandle, Manager, State, WebviewUrl, WebviewWindowBuilder, WindowEvent};

use crate::{DEV, PEER_PORT, SETUP_PORT, listen, secret};

const SERVICE: &str = if DEV {
    "_cliplilt-dev._tcp.local."
} else {
    "_cliplilt._tcp.local."
};
const CODE_LIFETIME: Duration = Duration::from_secs(2 * 60);
const WINDOW: &str = "pair";

pub struct Pairing {
    computer: Computer,
    devices: Arc<Devices>,
    sync: ClipSync,
    name: String,
    /// `None` if this network or computer does not allow it.
    discovery: Option<Discovery>,
    showing: Mutex<Showing>,
}

/// The code on screen, and the task that waits for someone to use it.
#[derive(Default)]
struct Showing {
    code: Option<String>,
    message: String,
    task: Option<JoinHandle<()>>,
}

type Shared<'a> = State<'a, Arc<Pairing>>;

pub fn start(
    app: &App,
    listener: TcpListener,
    devices: Arc<Devices>,
    sync: ClipSync,
) -> Result<(), String> {
    let name = computer_name();
    let id = devices
        .own_id()
        .map_err(|e| format!("Problem with the device list: {e}"))?;
    let pem = secret("computer", || {
        Ok(Identity::generate(&id, &name)?.secret_pem().into())
    })?;
    let identity = Identity::from_secret_pem(&pem, &id, &name)
        .map_err(|e| format!("This computer's saved key is damaged: {e}"))?;
    let computer = Computer::new(identity, devices.clone(), sync.clone());
    let serving = computer
        .serve_peers(listener)
        .map_err(|e| format!("Could not start: {e}"))?;
    tauri::async_runtime::spawn(serving);
    let discovery = Discovery::start(&computer, SERVICE, PEER_PORT).ok();
    let pairing = Arc::new(Pairing {
        computer,
        devices,
        sync,
        name,
        discovery,
        showing: Mutex::default(),
    });
    app.manage(pairing.clone());
    tauri::async_runtime::spawn(async move {
        let find = |id: &str| {
            let found = pairing.found().into_iter().find(|f| f.id == id)?;
            Some(format!("{}:{}", found.address, found.port))
        };
        pairing.computer.stay_connected(PEER_PORT, find).await;
    });
    Ok(())
}

/// Opens the window. It asks for a code itself, and closing it cancels the code.
pub fn open(app: &AppHandle) -> Result<(), String> {
    if let Some(window) = app.get_webview_window(WINDOW) {
        return window.set_focus().map_err(|e| e.to_string());
    }
    let window = WebviewWindowBuilder::new(app, WINDOW, WebviewUrl::App("pair.html".into()))
        .title("Pair a Computer")
        .inner_size(460.0, 700.0)
        .build()
        .map_err(|e| format!("Could not open the window: {e}"))?;
    let pairing = app.state::<Arc<Pairing>>().inner().clone();
    window.on_window_event(move |event| {
        if let WindowEvent::Destroyed = event {
            let showing = std::mem::take(&mut *pairing.showing());
            if let Some(task) = showing.task {
                task.abort();
            }
        }
    });
    window.set_focus().map_err(|e| e.to_string())
}

impl Pairing {
    fn showing(&self) -> MutexGuard<'_, Showing> {
        self.showing.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn found(&self) -> Vec<cliplilt_core::Found> {
        self.discovery.as_ref().map_or(vec![], Discovery::found)
    }
}

/// Everything the window shows. It asks again every second.
#[tauri::command]
pub async fn overview(pairing: Shared<'_>) -> Result<Value, String> {
    let paired = pairing.devices.computers().map_err(|e| e.to_string())?;
    let found: Vec<_> = pairing
        .found()
        .into_iter()
        .filter(|f| paired.iter().all(|p| p.id != f.id))
        .map(|f| json!({"name": f.name, "address": f.address}))
        .collect();
    let paired: Vec<_> = paired
        .into_iter()
        .map(|p| json!({"id": p.id, "name": p.name, "connected": pairing.sync.connected(&p.id)}))
        .collect();
    let showing = pairing.showing();
    Ok(json!({
        "name": pairing.name,
        "code": showing.code,
        "message": showing.message,
        "found": found,
        "searching": pairing.discovery.is_some(),
        "paired": paired,
    }))
}

/// Replaces the code on screen with a new one.
#[tauri::command]
pub async fn new_code(pairing: Shared<'_>) -> Result<(), String> {
    let old = std::mem::take(&mut *pairing.showing());
    if let Some(task) = old.task {
        task.abort();
        let _ = task.await; // The port is free once the task has ended.
    }
    let listener = listen(SETUP_PORT, "Close the Set Up iPhone window first.")?;
    let (code, waiting) = pairing
        .computer
        .open_pairing(listener, CODE_LIFETIME)
        .map_err(|e| format!("Could not make a code: {e}"))?;

    let mut showing = pairing.showing();
    let shared = pairing.inner().clone();
    let task = tauri::async_runtime::spawn(async move {
        let result = waiting.await;
        let mut showing = shared.showing();
        showing.code = None;
        showing.message = match result {
            Some(peer) => format!("Paired with {}.", peer.name),
            None => "This code has expired or was tried 3 times.".into(),
        };
    });
    *showing = Showing {
        code: Some(code),
        message: String::new(),
        task: Some(task),
    };
    Ok(())
}

#[tauri::command]
pub async fn pair_with(
    pairing: Shared<'_>,
    address: String,
    code: String,
) -> Result<String, String> {
    let address = match address.trim() {
        "" => return Err("Choose a computer or type its address".into()),
        address if address.contains(':') => address.to_string(),
        address => format!("{address}:{SETUP_PORT}"),
    };
    let peer = pairing.computer.pair_with(&address, &code).await?;
    Ok(peer.name)
}

#[tauri::command]
pub async fn remove(pairing: Shared<'_>, id: String) -> Result<(), String> {
    pairing.devices.remove(&id).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn set_enabled(pairing: Shared<'_>, id: String, enabled: bool) -> Result<(), String> {
    let changed = pairing.devices.set_enabled(&id, enabled);
    changed.map_err(|e| e.to_string())
}

/// The name people know this computer by.
fn computer_name() -> String {
    #[cfg(target_os = "macos")]
    let name = std::process::Command::new("/usr/sbin/scutil")
        .args(["--get", "ComputerName"])
        .output()
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
        .unwrap_or_default();
    #[cfg(not(target_os = "macos"))]
    let name = std::env::var("COMPUTERNAME").unwrap_or_default();
    if name.is_empty() {
        "Computer".into()
    } else {
        name
    }
}
