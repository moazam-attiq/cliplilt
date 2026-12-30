//! A device with a fake clipboard, shared by the tests.
#![allow(dead_code)] // No test file uses all of it.

use std::net::TcpListener;
use std::path::Path;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cliplilt_core::{ClipSync, Clipboard, ClipboardError, Computer, Devices, History, Identity};

#[derive(Default)]
pub struct FakeClipboard {
    pub text: Mutex<Option<String>>,
    pub version: AtomicI64,
    pub broken: bool,
}

impl Clipboard for FakeClipboard {
    fn read(&self) -> Result<Option<String>, ClipboardError> {
        if self.broken {
            return Err(ClipboardError);
        }
        Ok(self.text.lock().unwrap().clone())
    }

    fn write(&self, text: &str) -> Result<(), ClipboardError> {
        if self.broken {
            return Err(ClipboardError);
        }
        *self.text.lock().unwrap() = Some(text.into());
        self.version.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    fn version(&self) -> i64 {
        self.version.load(Ordering::SeqCst)
    }
}

pub struct Device {
    pub computer: Computer,
    pub devices: Arc<Devices>,
    pub history: Arc<History>,
    pub clipboard: Arc<FakeClipboard>,
    pub sync: ClipSync,
}

pub fn device(name: &str) -> Device {
    device_with(name, FakeClipboard::default())
}

pub fn device_with(name: &str, clipboard: FakeClipboard) -> Device {
    let devices = Arc::new(Devices::open(Path::new(":memory:")).unwrap());
    let identity = Identity::generate(&devices.own_id().unwrap(), name).unwrap();
    device_from(identity, devices, clipboard)
}

pub fn device_from(identity: Identity, devices: Arc<Devices>, clipboard: FakeClipboard) -> Device {
    let history = Arc::new(History::open(Path::new(":memory:")).unwrap());
    let clipboard = Arc::new(clipboard);
    let sync = ClipSync::new("here", clipboard.clone(), devices.clone(), history.clone()).unwrap();
    Device {
        computer: Computer::new(identity, devices.clone(), sync.clone()),
        devices,
        history,
        clipboard,
        sync,
    }
}

impl Device {
    /// Starts noticing copies, like the running app.
    pub fn watch(self) -> Self {
        let sync = self.sync.clone();
        std::thread::spawn(move || sync.watch());
        self
    }

    pub fn copy(&self, text: &str) {
        self.clipboard.write(text).unwrap();
    }

    pub fn text(&self) -> String {
        self.clipboard.read().unwrap().unwrap_or_default()
    }

    /// Source and text of every saved clip, newest first.
    pub fn saved(&self) -> Vec<(String, String)> {
        let clips = self.history.search("").unwrap();
        clips.into_iter().map(|c| (c.source, c.preview)).collect()
    }

    pub fn serve(&self) -> String {
        let (listener, address) = listen();
        tokio::spawn(self.computer.serve_peers(listener).unwrap());
        address
    }

    pub fn sees(&self, other: &Device) -> bool {
        self.sync.connected(&other.devices.own_id().unwrap())
    }
}

pub fn listen() -> (TcpListener, String) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    (listener, address)
}

pub async fn pair(host: &Device, guest: &Device) {
    let (listener, address) = listen();
    let minute = Duration::from_secs(60);
    let (code, waiting) = host.computer.open_pairing(listener, minute).unwrap();
    let waiting = tokio::spawn(waiting);
    guest.computer.pair_with(&address, &code).await.unwrap();
    waiting.await.unwrap().unwrap();
}

/// Waits up to `limit` for something to become true.
pub async fn within(limit: Duration, check: impl Fn() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < limit {
        if check() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    check()
}
