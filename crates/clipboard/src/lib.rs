//! The real clipboard, as `SystemClipboard`, on Mac and Windows.

#[cfg(target_os = "macos")]
mod mac;
#[cfg(target_os = "macos")]
pub use mac::SystemClipboard;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::SystemClipboard;
