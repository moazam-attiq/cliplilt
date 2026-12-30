//! The real Mac clipboard.
#![cfg(target_os = "macos")]

use std::sync::Mutex;

use cliplilt_core::{Clipboard, ClipboardError};
use objc2::rc::autoreleasepool;
use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString};
use objc2_foundation::NSString;

/// Password managers add this type to clips that no other app should keep.
const CONCEALED: &str = "org.nspasteboard.ConcealedType";

/// NSPasteboard is not documented as thread-safe, so calls take turns.
static LOCK: Mutex<()> = Mutex::new(());

pub struct MacClipboard;

impl Clipboard for MacClipboard {
    fn read(&self) -> Result<Option<String>, ClipboardError> {
        let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        autoreleasepool(|_| Ok(read(&NSPasteboard::generalPasteboard())))
    }

    fn write(&self, text: &str) -> Result<(), ClipboardError> {
        let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        autoreleasepool(|_| write(&NSPasteboard::generalPasteboard(), text))
    }

    fn version(&self) -> i64 {
        let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        autoreleasepool(|_| NSPasteboard::generalPasteboard().changeCount() as i64)
    }
}

fn read(pasteboard: &NSPasteboard) -> Option<String> {
    loop {
        let version = pasteboard.changeCount();
        let types = pasteboard.types()?;
        if types.containsObject(&NSString::from_str(CONCEALED)) {
            return None;
        }
        // SAFETY: a constant string provided by AppKit.
        let data = pasteboard.dataForType(unsafe { NSPasteboardTypeString });
        // If another copy landed in between, the check above was for the old clip.
        if pasteboard.changeCount() == version {
            return data.map(|d| String::from_utf8_lossy(&d.to_vec()).into_owned());
        }
    }
}

fn write(pasteboard: &NSPasteboard, text: &str) -> Result<(), ClipboardError> {
    pasteboard.clearContents();
    // SAFETY: a constant string provided by AppKit.
    let written =
        pasteboard.setString_forType(&NSString::from_str(text), unsafe { NSPasteboardTypeString });
    if written { Ok(()) } else { Err(ClipboardError) }
}

/// These use private pasteboards, so the user's clipboard is never touched.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_survives_a_round_trip() {
        let pasteboard = NSPasteboard::pasteboardWithUniqueName();
        for text in [
            "👋🏽 👨‍👩‍👧 emoji",
            "اردو متن، کیا حال ہے؟",
            "one\ntwo\r\nthree\n\n\ttab\n",
        ] {
            write(&pasteboard, text).unwrap();
            assert_eq!(read(&pasteboard).as_deref(), Some(text));
        }
    }

    #[test]
    fn no_text_reads_as_none() {
        let pasteboard = NSPasteboard::pasteboardWithUniqueName();
        pasteboard.clearContents();
        assert_eq!(read(&pasteboard), None);
        let png = NSString::from_str("public.png");
        assert!(pasteboard.setString_forType(&NSString::from_str("not text"), &png));
        assert_eq!(read(&pasteboard), None);
    }

    #[test]
    fn concealed_clips_read_as_none() {
        let pasteboard = NSPasteboard::pasteboardWithUniqueName();
        write(&pasteboard, "example password").unwrap();
        let concealed = NSString::from_str(CONCEALED);
        assert!(pasteboard.setString_forType(&NSString::from_str(""), &concealed));
        assert_eq!(read(&pasteboard), None);

        write(&pasteboard, "normal again").unwrap();
        assert_eq!(read(&pasteboard).as_deref(), Some("normal again"));
    }
}
