//! The app's one window. The end of its address says which screen it shows:
//! nothing for devices and history, `#computer` or `#phone` for linking.

use std::sync::Arc;

use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent};

use crate::pairing::Pairing;

const WINDOW: &str = "main";

pub fn open(app: &AppHandle, screen: &str) -> Result<(), String> {
    show(app, screen).map_err(|e| format!("Could not open the window: {e}"))
}

fn show(app: &AppHandle, screen: &str) -> tauri::Result<()> {
    if let Some(window) = app.get_webview_window(WINDOW) {
        window.eval(format!("location.hash = '{screen}'"))?;
        window.unminimize()?;
        return window.set_focus();
    }
    let page = WebviewUrl::App(format!("index.html#{screen}").into());
    let window = WebviewWindowBuilder::new(app, WINDOW, page)
        .title("ClipLilt")
        .inner_size(920.0, 640.0)
        .min_inner_size(720.0, 520.0)
        .build()?;
    let pairing = app.state::<Arc<Pairing>>().inner().clone();
    window.on_window_event(move |event| {
        if let WindowEvent::Destroyed = event {
            let pairing = pairing.clone();
            tauri::async_runtime::spawn(async move { pairing.close_setup().await });
        }
    });
    window.set_focus()
}
