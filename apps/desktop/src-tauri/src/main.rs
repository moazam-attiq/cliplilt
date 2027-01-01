//! ClipLilt's menu bar app on the Mac and tray app on Windows.

// Without this, Windows opens a console window next to the app.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod history;
#[cfg(target_os = "macos")]
mod iphone;
mod pairing;
mod window;

use std::error::Error;
use std::io;
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::Arc;

use cliplilt_clipboard::SystemClipboard;
use cliplilt_core::{ClipSync, Devices, History};
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{App, AppHandle, Manager, RunEvent, State, Wry};
use tauri_plugin_autostart::ManagerExt;

/// Debug builds keep to themselves, so they can run next to the installed app.
const DEV: bool = cfg!(debug_assertions);
/// How history names copies made on this computer.
const SOURCE: &str = if cfg!(target_os = "macos") {
    "This Mac"
} else {
    "This PC"
};
const DATABASE: &str = if DEV { "dev.sqlite" } else { "cliplilt.sqlite" };
/// Used for linking an iPhone or a computer, one at a time.
const SETUP_PORT: u16 = if DEV { 18766 } else { 8766 };
const PEER_PORT: u16 = if DEV { 18767 } else { 8767 };

/// Pausing starts here, from the menu or the window, so both always agree.
struct Pause {
    devices: Arc<Devices>,
    check: CheckMenuItem<Wry>,
    status: MenuItem<Wry>,
}

impl Pause {
    fn set(&self, on: bool) -> Result<(), String> {
        let changed = self.devices.set_paused(on);
        let _ = self.check.set_checked(on == changed.is_ok());
        changed.map_err(|e| format!("Could not change Pause: {e}"))?;
        let _ = self.status.set_text(running_text(on));
        Ok(())
    }
}

#[tauri::command]
async fn set_paused(pause: State<'_, Pause>, paused: bool) -> Result<(), String> {
    pause.set(paused)
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_autostart::Builder::new().build())
        .invoke_handler(tauri::generate_handler![
            pairing::overview,
            pairing::new_code,
            pairing::close_setup,
            #[cfg(target_os = "macos")]
            iphone::new_phone,
            set_paused,
            pairing::pair_with,
            pairing::remove,
            pairing::set_enabled,
            history::history,
            history::copy_clip,
            history::clear_history,
        ])
        .setup(|app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            build_menu(app)
        })
        .build(tauri::generate_context!())
        .expect("failed to start ClipLilt")
        .run(|_, event| {
            // Closing a window must not quit the app. Quit sets a code.
            if let RunEvent::ExitRequested {
                api, code: None, ..
            } = event
            {
                api.prevent_exit();
            }
        });
}

fn build_menu(app: &App) -> Result<(), Box<dyn Error>> {
    let started = start(app);
    let running = started.is_ok();
    let paused = started
        .as_ref()
        .is_ok_and(|devices| devices.paused().unwrap_or(true));
    let status_text = match &started {
        Ok(_) => running_text(paused),
        Err(message) => message,
    };

    let item =
        |id: &str, text: &str, enabled| MenuItem::with_id(app, id, text, enabled, None::<&str>);
    let check = |id: &str, text: &str, enabled, checked| {
        CheckMenuItem::with_id(app, id, text, enabled, checked, None::<&str>)
    };
    let status = item("status", status_text, false)?;
    let login_enabled = app.autolaunch().is_enabled().unwrap_or(false);
    let login = check("login", "Start at Login", true, login_enabled)?;

    let menu = Menu::new(app)?;
    menu.append(&status)?;
    let pause = check("pause", "Pause", running, paused)?;
    menu.append(&pause)?;
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&item("open", "Open ClipLilt", running)?)?;
    menu.append(&item("computer", "Link a Computer…", running)?)?;
    #[cfg(target_os = "macos")]
    menu.append(&item("phone", "Link an iPhone…", running)?)?;
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&login)?;
    menu.append(&item("quit", "Quit ClipLilt", true)?)?;

    if let Ok(devices) = started {
        app.manage(Pause {
            devices,
            check: pause.clone(),
            status: status.clone(),
        });
    }

    let tray = TrayIconBuilder::new().tooltip("ClipLilt").menu(&menu);
    #[cfg(target_os = "macos")]
    let tray = tray.icon_templated(tauri::include_image!("icons/tray.png"));
    #[cfg(not(target_os = "macos"))]
    let tray = tray.icon(tauri::include_image!("icons/tray-color.png"));
    tray.on_menu_event(move |app, event| {
        let result = match event.id().as_ref() {
            "quit" => {
                app.exit(0);
                Ok(())
            }
            "login" => toggle_login(app, &login),
            "open" => window::open(app, ""),
            screen @ ("computer" | "phone") => window::open(app, screen),
            // The system has already changed the tick.
            "pause" => app.state::<Pause>().set(pause.is_checked().unwrap_or(true)),
            _ => Ok(()),
        };
        if let Err(message) = result {
            let _ = status.set_text(message);
        }
    })
    .build(app)?;
    Ok(())
}

fn running_text(paused: bool) -> &'static str {
    if paused {
        "ClipLilt is paused"
    } else {
        "ClipLilt is running"
    }
}

/// Starts everything, or returns a message for the menu.
fn start(app: &App) -> Result<Arc<Devices>, String> {
    // Ports come first, so a second copy of the app stops here and changes nothing.
    let advice = "Quit the other copy or server, then reopen ClipLilt.";
    let peers = listen(PEER_PORT, advice)?;
    #[cfg(target_os = "macos")]
    let phones = listen(iphone::PORT, advice)?;

    let database = database(app).map_err(|e| format!("Cannot use the app data folder: {e}"))?;
    let devices = Devices::open(&database).map_err(|e| format!("Problem with the devices: {e}"))?;
    let devices = Arc::new(devices);
    let history = History::open(&database).map_err(|e| format!("Problem with the history: {e}"))?;
    let history = Arc::new(history);
    let clipboard = Arc::new(SystemClipboard);
    let sync = ClipSync::new(SOURCE, clipboard, devices.clone(), history.clone())
        .map_err(|e| format!("Problem with the devices: {e}"))?;
    pairing::start(app, peers, devices.clone(), sync.clone())?;
    app.manage(history);
    app.manage(devices.clone());
    app.manage(sync.clone());
    let watching = sync.clone();
    std::thread::spawn(move || watching.watch());
    #[cfg(target_os = "macos")]
    app.manage(iphone::Iphone::start(phones, devices.clone(), sync)?);
    Ok(devices)
}

fn listen(port: u16, advice: &str) -> Result<TcpListener, String> {
    TcpListener::bind(("0.0.0.0", port)).map_err(|e| match e.kind() {
        io::ErrorKind::AddrInUse => format!("Port {port} is taken. {advice}"),
        _ => format!("Cannot use port {port}: {e}"),
    })
}

fn database(app: &App) -> Result<PathBuf, Box<dyn Error>> {
    let folder = app.path().app_data_dir()?;
    std::fs::create_dir_all(&folder)?;
    Ok(folder.join(DATABASE))
}

/// Loads a secret from Keychain or Credential Manager, creating it the first time.
fn secret(
    account: &str,
    create: impl FnOnce() -> Result<String, Box<dyn Error>>,
) -> Result<String, String> {
    let load = || -> Result<String, Box<dyn Error>> {
        let account = format!("{account}{}", if DEV { "-dev" } else { "" });
        let entry = keyring::v1::Entry::new("io.github.moazam-attiq.cliplilt", &account)?;
        match entry.get_password() {
            // Any other error must not replace a key that other devices trust.
            Err(keyring::v1::Error::NoEntry) => {
                let secret = create()?;
                entry.set_password(&secret)?;
                Ok(secret)
            }
            result => Ok(result?),
        }
    };
    load().map_err(|e| format!("Problem with the saved keys: {e}"))
}

/// Turns login startup on or off, then shows the state the system really has.
fn toggle_login(app: &AppHandle, login: &CheckMenuItem<Wry>) -> Result<(), String> {
    let autolaunch = app.autolaunch();
    let result = match login.is_checked() {
        Ok(true) => autolaunch.enable(),
        _ => autolaunch.disable(),
    };
    let _ = login.set_checked(autolaunch.is_enabled().unwrap_or(false));
    result.map_err(|e| format!("Could not change Start at Login: {e}"))
}
