//! A centered popup: type to filter a list fuzzily, pick an item. For finding a task.

use nucleo_matcher::{
    Config, Matcher, Utf32Str,
    pattern::{Atom, AtomKind, CaseMatching, Normalization},
};
use ratatui::{
    Frame,
    crossterm::event::{KeyCode, KeyEvent, KeyModifiers},
    layout::Rect,
    style::{Color, Style, Stylize},
    text::Line,
    widgets::{Block, Clear, Paragraph},
};

use crate::{TextInput, centered, fit};

const WIDTH: u16 = 70;
const VISIBLE_ROWS: usize = 12;

#[derive(Debug, PartialEq, Eq)]
pub enum PickerAction {
    None,
    Cancel,
    /// The index of the chosen item in the original list.
    Chosen(usize),
}

/// The indices of `items` matching `query` fuzzily, best first; with no query, all in order.
pub fn fuzzy_rank(query: &str, items: &[String], paths: bool) -> Vec<usize> {
    if query.is_empty() {
        return (0..items.len()).collect();
    }
    let atom = Atom::new(query, CaseMatching::Ignore, Normalization::Never, AtomKind::Fuzzy, false);
    let config = if paths { Config::DEFAULT.match_paths() } else { Config::DEFAULT };
    let mut matcher = Matcher::new(config);
    let mut buffer = Vec::new();
    let mut scored: Vec<(u16, usize)> = items
        .iter()
        .enumerate()
        .filter_map(|(i, item)| {
            Some((atom.score(Utf32Str::new(item, &mut buffer), &mut matcher)?, i))
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    scored.into_iter().map(|(_, i)| i).collect()
}

pub struct Picker {
    title: String,
    items: Vec<String>,
    input: TextInput,
    /// Indices into `items`, best match first.
    matches: Vec<usize>,
    selected: usize,
}

impl Picker {
    pub fn new(title: impl Into<String>, items: Vec<String>) -> Self {
        let matches = (0..items.len()).collect();
        Self { title: title.into(), items, input: TextInput::default(), matches, selected: 0 }
    }

    pub fn on_key(&mut self, key: KeyEvent) -> PickerAction {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let last = self.matches.len().saturating_sub(1);
        match key.code {
            KeyCode::Esc => return PickerAction::Cancel,
            KeyCode::Enter => {
                return self
                    .matches
                    .get(self.selected)
                    .map_or(PickerAction::None, |i| PickerAction::Chosen(*i));
            }
            KeyCode::Down => self.selected = (self.selected + 1).min(last),
            KeyCode::Up => self.selected = self.selected.saturating_sub(1),
            KeyCode::Char('n') if ctrl => self.selected = (self.selected + 1).min(last),
            KeyCode::Char('p') if ctrl => self.selected = self.selected.saturating_sub(1),
            _ => {
                if self.input.handle_key(key) {
                    self.filter();
                }
            }
        }
        PickerAction::None
    }

    pub fn paste(&mut self, text: &str) {
        self.input.insert_str(text);
        self.filter();
    }

    fn filter(&mut self) {
        self.selected = 0;
        self.matches = fuzzy_rank(self.input.value(), &self.items, true);
    }

    pub fn render(&self, frame: &mut Frame) {
        let height = VISIBLE_ROWS as u16 + 4;
        let area = centered(frame.area(), WIDTH, height);
        frame.render_widget(Clear, area);
        let block = Block::bordered()
            .title(format!(" {} ", self.title))
            .border_style(Style::new().fg(Color::Cyan));
        let inner = block.inner(area);
        frame.render_widget(block, area);
        if inner.height < 2 {
            return;
        }
        self.input.render(frame, Rect { height: 1, ..inner }, None, "", true);
        let list = Rect { y: inner.y + 2, height: inner.height - 2, ..inner };
        let rows = usize::from(list.height);
        let first = (self.selected + 1).saturating_sub(rows);
        let width = usize::from(list.width);
        let lines: Vec<Line> = self
            .matches
            .iter()
            .enumerate()
            .skip(first)
            .take(rows)
            .map(|(row, &item)| {
                let text = fit(&self.items[item], width, false);
                if row == self.selected {
                    Line::from(text.black().on_cyan())
                } else {
                    Line::from(text)
                }
            })
            .collect();
        if lines.is_empty() {
            frame.render_widget(Paragraph::new("no matches".dark_gray()), list);
        } else {
            frame.render_widget(Paragraph::new(lines), list);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(picker: &mut Picker, code: KeyCode) -> PickerAction {
        picker.on_key(KeyEvent::new(code, KeyModifiers::NONE))
    }

    fn picker() -> Picker {
        let items = ["reports/monthly_revenue.sql", "reports/top.sql", "admin/locks.sql"];
        Picker::new("Files", items.map(str::to_owned).to_vec())
    }

    fn typed(picker: &mut Picker, text: &str) {
        for c in text.chars() {
            press(picker, KeyCode::Char(c));
        }
    }

    #[test]
    fn empty_query_lists_everything_in_order() {
        let mut p = picker();
        assert_eq!(press(&mut p, KeyCode::Enter), PickerAction::Chosen(0));
        press(&mut p, KeyCode::Down);
        press(&mut p, KeyCode::Down);
        press(&mut p, KeyCode::Down);
        assert_eq!(press(&mut p, KeyCode::Enter), PickerAction::Chosen(2));
        press(&mut p, KeyCode::Up);
        assert_eq!(press(&mut p, KeyCode::Enter), PickerAction::Chosen(1));
    }

    #[test]
    fn filters_fuzzily_by_path() {
        let mut p = picker();
        typed(&mut p, "mrev");
        assert_eq!(press(&mut p, KeyCode::Enter), PickerAction::Chosen(0));
        let mut p = picker();
        typed(&mut p, "lock");
        assert_eq!(press(&mut p, KeyCode::Enter), PickerAction::Chosen(2));
    }

    #[test]
    fn no_matches_choose_nothing() {
        let mut p = picker();
        typed(&mut p, "qqq");
        assert_eq!(press(&mut p, KeyCode::Enter), PickerAction::None);
        assert_eq!(press(&mut p, KeyCode::Esc), PickerAction::Cancel);
    }
}
