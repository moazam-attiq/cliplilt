//! The Windows clipboard.

use clipboard_win::{formats::CF_UNICODETEXT, raw};
use cliplilt_core::{Clipboard, ClipboardError};

/// Any app can hold the clipboard, so opening it is tried for about 250 ms.
const ATTEMPTS: usize = 50;

/// Password managers add this format to clips that no other app should keep.
const EXCLUDED: &str = "ExcludeClipboardContentFromMonitorProcessing";
/// These hold a number, where 0 means the clip must not be kept or sent.
const ALLOWED: [&str; 2] = ["CanIncludeInClipboardHistory", "CanUploadToCloudClipboard"];

pub struct SystemClipboard;

impl Clipboard for SystemClipboard {
    fn read(&self) -> Result<Option<String>, ClipboardError> {
        // Stays open until the end, so the checks and the text are from one clip.
        let _open = open()?;
        if !raw::is_format_avail(CF_UNICODETEXT) || opted_out() {
            return Ok(None);
        }
        let mut text = Vec::new();
        raw::get_string(&mut text).map_err(|_| ClipboardError)?;
        String::from_utf8(text)
            .map(Some)
            .map_err(|_| ClipboardError)
    }

    fn write(&self, text: &str) -> Result<(), ClipboardError> {
        let _open = open()?;
        raw::set_string(text).map_err(|_| ClipboardError)
    }

    fn version(&self) -> i64 {
        raw::seq_num().map_or(0, |number| number.get().into())
    }
}

fn open() -> Result<clipboard_win::Clipboard, ClipboardError> {
    clipboard_win::Clipboard::new_attempts(ATTEMPTS).map_err(|_| ClipboardError)
}

/// Microsoft's formats for keeping a clip away from apps like this one.
fn opted_out() -> bool {
    let present = |name| {
        let format = raw::register_format(name)?.get();
        raw::is_format_avail(format).then_some(format)
    };
    present(EXCLUDED).is_some()
        || ALLOWED.into_iter().filter_map(present).any(|format| {
            let mut value = Vec::new();
            // If the number cannot be read, assume the clip is private.
            raw::get_vec(format, &mut value).is_err() || value.iter().take(4).all(|b| *b == 0)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Puts text on the clipboard together with one of the formats above.
    fn write_with(format: &str, value: u32) {
        let _open = open().unwrap();
        raw::set_string("example password").unwrap();
        let format = raw::register_format(format).unwrap().get();
        raw::set_without_clear(format, &value.to_le_bytes()).unwrap();
    }

    /// One test, because every test here would share the real clipboard. It
    /// replaces what is on it.
    #[test]
    fn text_survives_and_private_clips_read_as_none() {
        let clipboard = SystemClipboard;
        for text in [
            "👋🏽 👨‍👩‍👧 emoji",
            "اردو متن، کیا حال ہے؟",
            "one\ntwo\r\nthree\n\n\ttab\n",
        ] {
            let before = clipboard.version();
            clipboard.write(text).unwrap();
            assert_eq!(clipboard.read().unwrap().as_deref(), Some(text));
            let after = clipboard.version();
            assert_ne!(before, after);
            clipboard.read().unwrap();
            assert_eq!(clipboard.version(), after, "reading is not a new copy");
        }

        for (format, value, private) in [
            (EXCLUDED, 1, true),
            (ALLOWED[0], 0, true),
            (ALLOWED[1], 0, true),
            (ALLOWED[0], 1, false),
        ] {
            write_with(format, value);
            let text = clipboard.read().unwrap();
            assert_eq!(text.is_none(), private, "{format} = {value}");
        }

        {
            let _open = open().unwrap();
            raw::empty().unwrap();
        }
        assert_eq!(clipboard.read().unwrap(), None);
    }
}
