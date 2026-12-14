//! Widgets: the vim-like editor, text input, fuzzy picker, ANSI output lines, display width.

pub mod ansi;
mod clipboard;
pub mod editor;
pub mod input;
pub mod picker;
pub mod popup;
mod width;

pub use editor::{Decorations, Editor, EditorMode, Request};
pub use input::TextInput;
pub use picker::{Picker, PickerAction, fuzzy_rank};
pub use popup::{PopupRow, render_popup};
use ratatui::layout::{Constraint, Flex, Layout, Rect};
pub use width::{fit, text_width};

/// Puts text into the system clipboard, if there is one.
pub fn copy_to_clipboard(text: &str) {
    clipboard::copy(text);
}

/// A `width` × `height` rect in the middle of `area`, clipped to it.
pub fn centered(area: Rect, width: u16, height: u16) -> Rect {
    let [area] = Layout::horizontal([Constraint::Length(width)]).flex(Flex::Center).areas(area);
    let [area] = Layout::vertical([Constraint::Length(height)]).flex(Flex::Center).areas(area);
    area
}
