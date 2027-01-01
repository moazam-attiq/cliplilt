//! Linking with other computers: its commands, the peer listener and the setup port.

use std::net::TcpListener;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use cliplilt_core::{ClipSync, Computer, Devices, Discovery, Identity};
use serde_json::{Value, json};
use tauri::async_runtime::{self, JoinHandle};
use tauri::{App, Manager, State};

use crate::{DEV, PEER_PORT, SETUP_PORT, listen, secret};

const SERVICE: &str = if DEV {
    "_cliplilt-dev._tcp.local."
} else {
    "_cliplilt._tcp.local."
};
const CODE_LIFETIME: Duration = Duration::from_secs(2 * 60);

pub struct Pairing {
    computer: Computer,
    devices: Arc<Devices>,
    name: String,
    /// `None` if this network or computer does not allow it.
    discovery: Option<Discovery>,
    /// What became of the code on screen. Empty while it still works.
    message: Mutex<String>,
    /// Whatever uses the setup port now. Linking a computer and an iPhone take turns.
    setup: async_runtime::Mutex<Option<JoinHandle<()>>>,
}

pub type Shared<'a> = State<'a, Arc<Pairing>>;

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
    let computer = Computer::new(identity, devices.clone(), sync);
    let serving = computer
        .serve_peers(listener)
        .map_err(|e| format!("Could not start: {e}"))?;
    tauri::async_runtime::spawn(serving);
    let discovery = Discovery::start(&computer, SERVICE, PEER_PORT).ok();
    let pairing = Arc::new(Pairing {
        computer,
        devices,
        name,
        discovery,
        message: Mutex::default(),
        setup: async_runtime::Mutex::default(),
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

impl Pairing {
    fn message(&self) -> MutexGuard<'_, String> {
        self.message.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Ends linking: the code or the QR codes on screen stop working.
    pub async fn close_setup(&self) {
        self.stop(&mut *self.setup.lock().await).await;
    }

    async fn stop(&self, setup: &mut Option<JoinHandle<()>>) {
        if let Some(task) = setup.take() {
            task.abort();
            let _ = task.await; // The port is free once the task has ended.
        }
        self.message().clear();
    }

    /// Ends whatever used the setup port and hands the port to `start`, which returns
    /// what to show and what to run. Once that has run, its message is shown.
    pub async fn use_setup_port<T, F>(
        self: &Arc<Self>,
        start: impl FnOnce(TcpListener) -> Result<(T, F), String>,
    ) -> Result<T, String>
    where
        F: Future<Output = String> + Send + 'static,
    {
        let mut setup = self.setup.lock().await;
        self.stop(&mut setup).await;
        let listener = listen(
            SETUP_PORT,
            "Close the program that uses it, then try again.",
        )?;
        let (value, running) = start(listener)?;
        let shared = self.clone();
        *setup = Some(async_runtime::spawn(async move {
            let message = running.await;
            *shared.message() = message;
        }));
        Ok(value)
    }

    /// Whether others can find this computer by the name ClipLilt gives it.
    pub fn announced(&self) -> bool {
        self.discovery.is_some()
    }

    fn found(&self) -> Vec<cliplilt_core::Found> {
        self.discovery.as_ref().map_or(vec![], Discovery::found)
    }
}

/// What the linking screens show. They ask again every second.
#[tauri::command]
pub async fn overview(pairing: Shared<'_>) -> Result<Value, String> {
    let paired = pairing.devices.computers().map_err(|e| e.to_string())?;
    let found: Vec<_> = pairing
        .found()
        .into_iter()
        .filter(|f| paired.iter().all(|p| p.id != f.id))
        .map(|f| json!({"name": f.name, "address": f.address}))
        .collect();
    Ok(json!({
        "name": pairing.name,
        "message": *pairing.message(),
        "found": found,
        "searching": pairing.discovery.is_some(),
    }))
}

/// Makes a code for another computer. It replaces the one before.
#[tauri::command]
pub async fn new_code(pairing: Shared<'_>) -> Result<String, String> {
    let code = pairing
        .use_setup_port(|listener| {
            let (code, waiting) = pairing
                .computer
                .open_pairing(listener, CODE_LIFETIME)
                .map_err(|e| format!("Could not make a code: {e}"))?;
            let running = async {
                match waiting.await {
                    Some(peer) => format!("Linked with {}", peer.name),
                    None => "This code has expired or was tried 3 times".into(),
                }
            };
            Ok((code, running))
        })
        .await?;
    Ok(code)
}

/// The window left the linking screens.
#[tauri::command]
pub async fn close_setup(pairing: Shared<'_>) -> Result<(), String> {
    pairing.close_setup().await;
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

#[cfg(test)]
mod tests {
    use std::future::{pending, ready};

    use cliplilt_clipboard::SystemClipboard;
    use cliplilt_core::History;

    use super::*;

    fn pairing() -> Arc<Pairing> {
        let memory = ":memory:".as_ref();
        let devices = Arc::new(Devices::open(memory).unwrap());
        let history = Arc::new(History::open(memory).unwrap());
        let clipboard = Arc::new(SystemClipboard);
        let sync = ClipSync::new("Test", clipboard, devices.clone(), history).unwrap();
        let identity = Identity::generate("test", "Test").unwrap();
        Arc::new(Pairing {
            computer: Computer::new(identity, devices.clone(), sync),
            devices,
            name: "Test".into(),
            discovery: None,
            message: Mutex::default(),
            setup: async_runtime::Mutex::default(),
        })
    }

    #[test]
    fn leaving_a_linking_screen_closes_its_port() {
        let open = || listen(SETUP_PORT, "").is_err();
        async_runtime::block_on(async {
            let pairing = pairing();
            let waits = |listener| {
                Ok(((), async move {
                    let _listener: TcpListener = listener;
                    pending::<String>().await
                }))
            };
            pairing.use_setup_port(waits).await.unwrap();
            assert!(open());
            pairing
                .use_setup_port(waits)
                .await
                .expect("the next one takes over");
            assert!(open());
            pairing.close_setup().await;
            assert!(!open());

            // One that ends by itself says why, until the next one starts.
            let ends = |_| Ok(((), ready("expired".to_string())));
            pairing.use_setup_port(ends).await.unwrap();
            while pairing.message().is_empty() {
                std::thread::sleep(Duration::from_millis(5));
            }
            assert_eq!(*pairing.message(), "expired");
            assert!(!open());
            pairing.use_setup_port(waits).await.unwrap();
            assert!(pairing.message().is_empty());
        });
    }
}
