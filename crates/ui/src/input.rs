//! Single-line text input.

use ratatui::{
    Frame,
    crossterm::event::{KeyCode, KeyEvent, KeyModifiers},
    layout::{Position, Rect},
    style::Stylize,
    text::Line,
    widgets::Paragraph,
};

use crate::width;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TextInput {
    value: String,
    /// Cursor position in chars, `0..=len`.
    cursor: usize,
}

impl TextInput {
    pub fn new(value: impl Into<String>) -> Self {
        let value = value.into();
        let cursor = value.chars().count();
        Self { value, cursor }
    }

    pub fn value(&self) -> &str {
        &self.value
    }

    /// Whether the cursor is after the last char, where a completion goes on.
    pub fn at_end(&self) -> bool {
        self.cursor == self.len()
    }

    pub fn is_empty(&self) -> bool {
        self.value.is_empty()
    }

    pub fn set(&mut self, value: impl Into<String>) {
        *self = Self::new(value);
    }

    /// Inserts pasted text at the cursor; line breaks become spaces.
    pub fn insert_str(&mut self, text: &str) {
        // All at once: a paste may be a large JSON.
        let text = text.trim_end_matches(['\r', '\n']).replace(['\r', '\n'], " ");
        self.value.insert_str(self.byte_index(), &text);
        self.cursor += text.chars().count();
    }

    /// Applies an editing key. Returns `false` if the key is not an editing key.
    pub fn handle_key(&mut self, key: KeyEvent) -> bool {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Char('u') if ctrl => {
                self.value = self.value.split_off(self.byte_index());
                self.cursor = 0;
            }
            KeyCode::Char('w') if ctrl => self.delete_word_back(),
            KeyCode::Char('a') if ctrl => self.cursor = 0,
            KeyCode::Char('e') if ctrl => self.cursor = self.len(),
            KeyCode::Char(_) if ctrl => return false,
            KeyCode::Char(c) => {
                self.value.insert(self.byte_index(), c);
                self.cursor += 1;
            }
            KeyCode::Backspace if self.cursor > 0 => {
                self.cursor -= 1;
                self.value.remove(self.byte_index());
            }
            KeyCode::Delete if self.cursor < self.len() => {
                self.value.remove(self.byte_index());
            }
            KeyCode::Left => self.cursor = self.cursor.saturating_sub(1),
            KeyCode::Right => self.cursor = (self.cursor + 1).min(self.len()),
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = self.len(),
            KeyCode::Backspace | KeyCode::Delete => {}
            _ => return false,
        }
        true
    }

    /// Renders the value (masked with `mask` if given), or a dimmed `placeholder` when empty.
    /// With `focused`, the terminal cursor is placed at the input cursor.
    pub fn render(
        &self,
        frame: &mut Frame,
        area: Rect,
        mask: Option<char>,
        placeholder: &str,
        focused: bool,
    ) {
        let text = match mask {
            Some(mask) => mask.to_string().repeat(self.len()),
            None => self.value.clone(),
        };
        // Scroll horizontally so the cursor stays visible.
        let width = usize::from(area.width).max(1);
        let chars: Vec<char> = text.chars().collect();
        let left = width::scroll_to_cursor(&chars, 0, self.cursor, width);
        let line = if text.is_empty() && !focused {
            Line::from(placeholder.to_owned().dark_gray())
        } else {
            Line::from(width::visible(&chars, left, width))
        };
        frame.render_widget(Paragraph::new(line), area);
        if focused {
            // Within the area, whose width fits in u16.
            let x = area.x + width::span_width(&chars, left, self.cursor) as u16;
            frame.set_cursor_position(Position::new(x, area.y));
        }
    }

    fn len(&self) -> usize {
        self.value.chars().count()
    }

    fn byte_index(&self) -> usize {
        self.value.char_indices().nth(self.cursor).map_or(self.value.len(), |(i, _)| i)
    }

    fn delete_word_back(&mut self) {
        let chars: Vec<char> = self.value.chars().collect();
        let mut start = self.cursor;
        while start > 0 && chars[start - 1].is_whitespace() {
            start -= 1;
        }
        while start > 0 && !chars[start - 1].is_whitespace() {
            start -= 1;
        }
        let tail: String = chars[self.cursor..].iter().collect();
        self.value = chars[..start].iter().collect::<String>() + &tail;
        self.cursor = start;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(input: &mut TextInput, code: KeyCode) {
        input.handle_key(KeyEvent::new(code, KeyModifiers::NONE));
    }

    fn ctrl(input: &mut TextInput, c: char) {
        input.handle_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL));
    }

    #[test]
    fn edits_multibyte_text() {
        let mut input = TextInput::new("héllo");
        press(&mut input, KeyCode::Left);
        press(&mut input, KeyCode::Backspace);
        press(&mut input, KeyCode::Char('ł'));
        assert_eq!(input.value(), "hélło");
        press(&mut input, KeyCode::Home);
        press(&mut input, KeyCode::Delete);
        assert_eq!(input.value(), "élło");
        press(&mut input, KeyCode::Backspace);
        assert_eq!(input.value(), "élło");
    }

    #[test]
    fn deletes_word_and_line() {
        let mut input = TextInput::new("select  1 from t");
        ctrl(&mut input, 'w');
        assert_eq!(input.value(), "select  1 from ");
        ctrl(&mut input, 'w');
        ctrl(&mut input, 'w');
        assert_eq!(input.value(), "select  ");
        press(&mut input, KeyCode::Char('x'));
        press(&mut input, KeyCode::Left);
        ctrl(&mut input, 'u');
        assert_eq!(input.value(), "x");
    }

    #[test]
    fn pastes_single_line() {
        let mut input = TextInput::new("ad");
        press(&mut input, KeyCode::Left);
        input.insert_str("b\nc\n");
        assert_eq!(input.value(), "ab cd");
    }

    #[test]
    fn ignores_non_editing_keys() {
        let mut input = TextInput::new("a");
        assert!(!input.handle_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE)));
        assert!(!input.handle_key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL)));
        assert_eq!(input.value(), "a");
    }
}
