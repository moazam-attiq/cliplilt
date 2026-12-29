//! ClipLilt's logic, kept free of any screen or real clipboard so it can be tested anywhere.

mod server;
mod token;

pub use server::{MAX_BYTES, Server};
pub use token::load_or_create_token;

/// The system clipboard, or a fake one in tests.
pub trait Clipboard: Send + Sync + 'static {
    /// The current text, or `None` if there is no text or it is marked as a password.
    fn read(&self) -> Result<Option<String>, ClipboardError>;
    fn write(&self, text: &str) -> Result<(), ClipboardError>;
}

/// The system refused a clipboard read or write.
#[derive(Debug)]
pub struct ClipboardError;
