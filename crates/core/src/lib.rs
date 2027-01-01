//! ClipLilt's logic, kept free of any screen or real clipboard so it can be tested anywhere.

mod certs;
mod devices;
mod discovery;
mod history;
mod identity;
mod nearby;
mod pairing;
mod peer;
mod server;
mod setup;
mod sync;
mod wire;

pub use certs::Root;
pub use devices::{Device, Devices, Peer};
pub use discovery::{Discovery, Found, local_name};
pub use history::{Clip, History};
pub use identity::{Computer, Identity};
pub use server::{MAX_BYTES, Server};
pub use sync::ClipSync;

/// The system clipboard, or a fake one in tests.
pub trait Clipboard: Send + Sync + 'static {
    /// The current text, or `None` if there is no text or it is marked as a password.
    fn read(&self) -> Result<Option<String>, ClipboardError>;
    fn write(&self, text: &str) -> Result<(), ClipboardError>;
    /// A number that changes with every copy, so nothing is read until one happens.
    fn version(&self) -> i64;
}

/// The system refused a clipboard read or write.
#[derive(Debug)]
pub struct ClipboardError;

/// 192 random bits as text, for tokens and one-time codes.
fn random_secret() -> std::io::Result<String> {
    let mut bytes = [0u8; 24];
    getrandom::fill(&mut bytes).map_err(std::io::Error::other)?;
    Ok(to_hex(&bytes))
}

fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
