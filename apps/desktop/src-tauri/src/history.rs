//! The History and Devices window.

use std::sync::Arc;

use cliplilt_clipboard::SystemClipboard;
use cliplilt_core::{ClipSync, Clipboard, Devices, History};
use serde_json::{Value, json};
use tauri::{AppHandle, Manager, State, WebviewUrl, WebviewWindowBuilder};

const WINDOW: &str = "history";

pub fn open(app: &AppHandle) -> Result<(), String> {
    if let Some(window) = app.get_webview_window(WINDOW) {
        return window.set_focus().map_err(|e| e.to_string());
    }
    let window = WebviewWindowBuilder::new(app, WINDOW, WebviewUrl::App("history.html".into()))
        .title("History and Devices")
        .inner_size(520.0, 640.0)
        .build()
        .map_err(|e| format!("Could not open the window: {e}"))?;
    window.set_focus().map_err(|e| e.to_string())
}

/// Everything the window shows. It asks again every second.
#[tauri::command]
pub async fn history(
    history: State<'_, Arc<History>>,
    devices: State<'_, Arc<Devices>>,
    sync: State<'_, ClipSync>,
    words: String,
) -> Result<Value, String> {
    let clips = history.search(&words).map_err(|e| e.to_string())?;
    let clips: Vec<_> = clips
        .into_iter()
        .map(|c| json!({"id": c.id, "source": c.source, "preview": c.preview, "at": c.copied_at}))
        .collect();
    let all = devices.all().map_err(|e| e.to_string())?;
    let all: Vec<_> = all
        .into_iter()
        .map(|d| {
            json!({
                "id": d.id, "name": d.name, "kind": d.kind, "at": d.paired_at, "on": d.enabled,
                "connected": sync.connected(&d.id), "off_there": sync.off_there(&d.id),
            })
        })
        .collect();
    let paused = devices.paused().map_err(|e| e.to_string())?;
    Ok(json!({"clips": clips, "devices": all, "paused": paused}))
}

#[tauri::command]
pub async fn copy_clip(history: State<'_, Arc<History>>, id: i64) -> Result<(), String> {
    let text = history.text(id).map_err(|e| e.to_string())?;
    let text = text.ok_or("This clip is no longer in history")?;
    SystemClipboard
        .write(&text)
        .map_err(|_| "Could not write the clipboard".into())
}

#[tauri::command]
pub async fn clear_history(history: State<'_, Arc<History>>) -> Result<(), String> {
    history.clear().map_err(|e| e.to_string())
}
