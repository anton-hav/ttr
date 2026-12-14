//! The system clipboard. Failures are not errors for the caller: without a clipboard (no
//! display, SSH) the editor just uses its internal register.

pub(crate) use system::{copy, paste};

#[cfg(not(test))]
mod system {
    use std::sync::{Mutex, OnceLock};

    use arboard::Clipboard;

    /// On X11 the content lives as long as the instance, so it stays for the whole run.
    fn instance() -> &'static Mutex<Option<Clipboard>> {
        static INSTANCE: OnceLock<Mutex<Option<Clipboard>>> = OnceLock::new();
        INSTANCE.get_or_init(|| Mutex::new(Clipboard::new().ok()))
    }

    pub fn copy(text: &str) {
        if let Ok(mut clipboard) = instance().lock()
            && let Some(clipboard) = clipboard.as_mut()
        {
            let _ = clipboard.set_text(text);
        }
    }

    pub fn paste() -> Option<String> {
        instance().lock().ok()?.as_mut()?.get_text().ok()
    }
}

/// Tests must not touch the developer's clipboard.
#[cfg(test)]
mod system {
    pub fn copy(_text: &str) {}

    pub fn paste() -> Option<String> {
        None
    }
}
