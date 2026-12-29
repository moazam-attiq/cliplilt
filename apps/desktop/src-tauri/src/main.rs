//! Menu bar app that runs the clipboard server for the iPhone Shortcuts.

use std::error::Error;
use std::io;
use std::net::TcpListener;
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use cliplilt_clipboard::MacClipboard;
use cliplilt_core::{Devices, Root, Server};
use qrcode::QrCode;
use qrcode::render::svg;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{App, AppHandle, Manager, RunEvent, WebviewUrl, WebviewWindowBuilder, Wry};
use tauri_plugin_autostart::ManagerExt;

/// Debug builds keep to themselves, so they can run next to the installed app.
const DEV: bool = cfg!(debug_assertions);
const PORT: u16 = if DEV { 18765 } else { 8765 };
const SETUP_PORT: u16 = if DEV { 18766 } else { 8766 };
const DATABASE: &str = if DEV { "dev.sqlite" } else { "cliplilt.sqlite" };
const KEYCHAIN_ACCOUNT: &str = if DEV { "root-dev" } else { "root" };

const SETUP_LIFETIME: Duration = Duration::from_secs(10 * 60);
const SETUP_WINDOW: &str = "setup";

/// What the setup window needs besides the server.
#[derive(Clone)]
struct Running {
    server: Server,
    host: String,
    fingerprint: String,
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_autostart::Builder::new().build())
        .setup(|app| {
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            build_menu(app)
        })
        .build(tauri::generate_context!())
        .expect("failed to start ClipLilt")
        .run(|_, event| {
            // Closing the setup window must not quit the app. Quit sets a code.
            if let RunEvent::ExitRequested {
                api, code: None, ..
            } = event
            {
                api.prevent_exit();
            }
        });
}

fn build_menu(app: &App) -> Result<(), Box<dyn Error>> {
    let started = start_server(app);
    let running = started.is_ok();
    let status_text = started
        .as_ref()
        .map_or_else(|message| message.clone(), |_| running_text(false));

    let item =
        |id: &str, text: &str, enabled| MenuItem::with_id(app, id, text, enabled, None::<&str>);
    let check = |id: &str, text: &str, enabled, checked| {
        CheckMenuItem::with_id(app, id, text, enabled, checked, None::<&str>)
    };
    let status = item("status", &status_text, false)?;
    let pause = check("pause", "Pause", running, false)?;
    let login_enabled = app.autolaunch().is_enabled().unwrap_or(false);
    let login = check("login", "Start at Login", true, login_enabled)?;
    let menu = Menu::with_items(
        app,
        &[
            &status,
            &pause,
            &PredefinedMenuItem::separator(app)?,
            &item("setup", "Set Up iPhone…", running)?,
            &PredefinedMenuItem::separator(app)?,
            &login,
            &item("quit", "Quit ClipLilt", true)?,
        ],
    )?;

    TrayIconBuilder::new()
        .icon_templated(tauri::include_image!("icons/tray.png"))
        .tooltip("ClipLilt")
        .menu(&menu)
        .on_menu_event(move |app, event| {
            let result = match (event.id().as_ref(), &started) {
                ("quit", _) => {
                    app.exit(0);
                    Ok(())
                }
                ("login", _) => toggle_login(app, &login),
                ("pause", Ok(running)) => pause.is_checked().map_err(|e| e.to_string()).map(|on| {
                    running.server.set_paused(on);
                    let _ = status.set_text(running_text(on));
                }),
                ("setup", Ok(running)) => {
                    open_setup(app, running).map_err(|e| format!("Could not open setup: {e}"))
                }
                _ => Ok(()),
            };
            if let Err(message) = result {
                let _ = status.set_text(message);
            }
        })
        .build(app)?;
    Ok(())
}

fn running_text(paused: bool) -> String {
    if paused {
        "ClipLilt is paused".into()
    } else {
        format!("ClipLilt is running on port {PORT}")
    }
}

/// Starts the server, or returns a message for the menu.
fn start_server(app: &App) -> Result<Running, String> {
    // Taken first, so a second copy of the app stops here and changes nothing.
    let listener = listen(PORT)?;
    let host = local_host()?;
    let root = load_root().map_err(|e| format!("Problem with the Keychain: {e}"))?;
    let devices = open_devices(app).map_err(|e| format!("Problem with the device list: {e}"))?;
    let fingerprint = root.fingerprint();
    let server = Server::new(&host, PORT, root, devices, Arc::new(MacClipboard));
    let serving = server
        .serve(listener)
        .map_err(|e| format!("Could not start: {e}"))?;
    tauri::async_runtime::spawn(serving);
    Ok(Running {
        server,
        host,
        fingerprint,
    })
}

fn listen(port: u16) -> Result<TcpListener, String> {
    TcpListener::bind(("0.0.0.0", port)).map_err(|e| match e.kind() {
        io::ErrorKind::AddrInUse => {
            format!("Port {port} is taken. Quit the other server, then reopen ClipLilt.")
        }
        _ => format!("Cannot use port {port}: {e}"),
    })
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

/// Loads the root certificate and its key from the Keychain, creating them once.
fn load_root() -> Result<Root, Box<dyn Error>> {
    let entry = keyring::v1::Entry::new("io.github.moazam-attiq.cliplilt", KEYCHAIN_ACCOUNT)?;
    match entry.get_password() {
        Ok(pem) => Root::from_secret_pem(&pem),
        // Any other error must not replace a root the iPhone already trusts.
        Err(keyring::v1::Error::NoEntry) => {
            let root = Root::generate()?;
            entry.set_password(root.secret_pem())?;
            Ok(root)
        }
        Err(e) => Err(e.into()),
    }
}

fn open_devices(app: &App) -> Result<Devices, Box<dyn Error>> {
    let folder = app.path().app_data_dir()?;
    std::fs::create_dir_all(&folder)?;
    Ok(Devices::open(&folder.join(DATABASE))?)
}

/// Shows the two QR codes. Setup stays open for as long as the window does.
fn open_setup(app: &AppHandle, running: &Running) -> Result<(), Box<dyn Error>> {
    if let Some(window) = app.get_webview_window(SETUP_WINDOW) {
        return Ok(window.set_focus()?);
    }
    let (code, serving) = running
        .server
        .open_setup(listen(SETUP_PORT)?, SETUP_LIFETIME)?;
    let host = &running.host;
    let values = serde_json::json!({
        "certificate": qr_svg(&format!("http://{host}:{SETUP_PORT}/setup"))?,
        "connect": qr_svg(&format!("https://{host}:{PORT}/setup/{code}"))?,
        "fingerprint": running.fingerprint,
    });
    let window = WebviewWindowBuilder::new(app, SETUP_WINDOW, WebviewUrl::App("setup.html".into()))
        .title("Set Up iPhone")
        .inner_size(620.0, 560.0)
        .resizable(false)
        .initialization_script(format!("window.setup = {values}"))
        .build();
    let window = match window {
        Ok(window) => window,
        Err(e) => {
            running.server.close_setup();
            return Err(e.into());
        }
    };
    let server = running.server.clone();
    window.on_window_event(move |event| {
        if let tauri::WindowEvent::Destroyed = event {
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

fn qr_svg(text: &str) -> Result<String, qrcode::types::QrError> {
    let svg = QrCode::new(text)?.render::<svg::Color>().build();
    // Only the drawing is needed, without the XML header.
    Ok(svg[svg.find("<svg").unwrap_or(0)..].to_string())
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
