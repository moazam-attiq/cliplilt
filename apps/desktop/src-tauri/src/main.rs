//! Menu bar app that runs the clipboard server for the iPhone Shortcuts.

use std::io;
use std::net::TcpListener;
use std::process::Command;
use std::sync::Arc;

use cliplilt_clipboard::MacClipboard;
use cliplilt_core::{Clipboard, Server, load_or_create_token};
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{App, Manager, Wry};
use tauri_plugin_autostart::ManagerExt;

const PORT: u16 = 8765;

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_autostart::Builder::new().build())
        .setup(|app| {
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            build_menu(app)
        })
        .run(tauri::generate_context!())
        .expect("failed to start ClipLilt");
}

fn build_menu(app: &App) -> Result<(), Box<dyn std::error::Error>> {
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
            &item("copy-send", "Copy Send URL", running)?,
            &item("copy-receive", "Copy Receive URL", running)?,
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
                ("pause", Ok((server, _))) => {
                    pause.is_checked().map_err(|e| e.to_string()).map(|on| {
                        server.set_paused(on);
                        let _ = status.set_text(running_text(on));
                    })
                }
                ("copy-send", Ok((_, token))) => copy_url(token, "push"),
                ("copy-receive", Ok((_, token))) => copy_url(token, "pull"),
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

/// Starts the server and returns it with the token, or a message for the menu.
fn start_server(app: &App) -> Result<(Server, String), String> {
    let home = app.path().home_dir().map_err(|e| e.to_string())?;
    let token = load_or_create_token(&home.join(".cliplilt_token"))
        .map_err(|e| format!("Problem with ~/.cliplilt_token: {e}"))?;
    let listener = TcpListener::bind(("0.0.0.0", PORT)).map_err(|e| match e.kind() {
        io::ErrorKind::AddrInUse => {
            format!("Port {PORT} is taken. Quit the other server, then reopen ClipLilt.")
        }
        _ => format!("Cannot use port {PORT}: {e}"),
    })?;
    let server = Server::new(&token, Arc::new(MacClipboard));
    tauri::async_runtime::spawn(server.clone().serve(listener));
    Ok((server, token))
}

fn copy_url(token: &str, action: &str) -> Result<(), String> {
    // The .local name keeps working when the Mac's IP address changes.
    let output = Command::new("/usr/sbin/scutil")
        .args(["--get", "LocalHostName"])
        .output();
    let name = match output {
        Ok(output) if output.status.success() => {
            String::from_utf8_lossy(&output.stdout).trim().to_string()
        }
        _ => return Err("Could not read this Mac's local name".into()),
    };
    MacClipboard
        .write(&format!("http://{name}.local:{PORT}/{token}/{action}"))
        .map_err(|_| "Could not copy the URL".into())
}

/// Turns login startup on or off, then shows the state the system really has.
fn toggle_login(app: &tauri::AppHandle, login: &CheckMenuItem<Wry>) -> Result<(), String> {
    let autolaunch = app.autolaunch();
    let result = match login.is_checked() {
        Ok(true) => autolaunch.enable(),
        _ => autolaunch.disable(),
    };
    let _ = login.set_checked(autolaunch.is_enabled().unwrap_or(false));
    result.map_err(|e| format!("Could not change Start at Login: {e}"))
}
