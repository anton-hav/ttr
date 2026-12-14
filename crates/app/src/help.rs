//! A page in a floating window, with a filter: the keymap, or the help in words.

use std::cell::{Cell, RefCell};

use ratatui::{
    Frame,
    crossterm::event::{KeyCode, KeyEvent, KeyModifiers},
    layout::{Constraint, Flex, Layout, Rect},
    style::{Color, Style, Stylize},
    text::Line,
    widgets::{Block, Clear, Paragraph},
};
use ttr_ui::{TextInput, fit, text_width};

use crate::{
    help_text::TOPICS,
    keymap::{PageLine, help_lines, keymap_lines},
};

const SIZE_PERCENT: u16 = 80;
const PAGE: usize = 10;
const KEY_WIDTH: usize = 20;

#[derive(Debug, PartialEq, Eq)]
pub enum HelpAction {
    None,
    Close,
}

#[derive(Debug)]
pub struct HelpWindow {
    title: &'static str,
    lines: Vec<PageLine>,
    /// In screen rows, as paragraphs wrap to the window's width.
    scroll: Cell<usize>,
    /// A topic to show at the next render, when the rows are known.
    open_at: RefCell<Option<String>>,
    /// The rows at the last render, and where each heading is among them.
    rows: Cell<usize>,
    headings: RefCell<Vec<usize>>,
    filter: TextInput,
    /// `/` was pressed: keys go to the filter.
    filtering: bool,
}

impl HelpWindow {
    fn new(title: &'static str, lines: Vec<PageLine>, open_at: Option<String>) -> Self {
        Self {
            title,
            lines,
            scroll: Cell::new(0),
            open_at: RefCell::new(open_at),
            rows: Cell::new(0),
            headings: RefCell::new(Vec::new()),
            filter: TextInput::default(),
            filtering: false,
        }
    }

    pub fn keymap() -> Self {
        Self::new(" Keymap ", keymap_lines(), None)
    }

    /// The help, at a topic by its name.
    pub fn help(topic: Option<&str>) -> Self {
        let title = topic
            .and_then(|name| TOPICS.iter().find(|t| t.name == name))
            .map(|topic| topic.title.to_owned());
        Self::new(" Help ", help_lines(), title)
    }

    /// What is shown: with a filter, what matches and the headings it is under.
    fn visible(&self) -> Vec<&PageLine> {
        let wanted = self.filter.value().to_lowercase();
        if wanted.is_empty() {
            return self.lines.iter().collect();
        }
        let matches = |text: &str| text.to_lowercase().contains(&wanted);
        let mut shown = Vec::new();
        let mut heading = None;
        for line in &self.lines {
            let found = match line {
                PageLine::Heading(_) => {
                    heading = Some(line);
                    false
                }
                PageLine::Key(keys, text) => matches(keys) || matches(text),
                PageLine::Text(text) => matches(text),
            };
            if found {
                shown.extend(heading.take());
                shown.push(line);
            }
        }
        shown
    }

    pub fn on_key(&mut self, key: KeyEvent) -> HelpAction {
        if self.filtering {
            match key.code {
                KeyCode::Esc => {
                    self.filter = TextInput::default();
                    self.filtering = false;
                }
                KeyCode::Enter => self.filtering = false,
                KeyCode::Down | KeyCode::Up => self.scroll_key(key),
                _ => {
                    if self.filter.handle_key(key) {
                        self.scroll.set(0);
                    }
                }
            }
            return HelpAction::None;
        }
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => return HelpAction::Close,
            KeyCode::Char('/') => self.filtering = true,
            _ => self.scroll_key(key),
        }
        HelpAction::None
    }

    fn scroll_key(&mut self, key: KeyEvent) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let last = self.rows.get().saturating_sub(1);
        let at = self.scroll.get();
        let target = match key.code {
            KeyCode::Char('d') if ctrl => at + PAGE,
            KeyCode::Char('u') if ctrl => at.saturating_sub(PAGE),
            KeyCode::PageDown => at + PAGE,
            KeyCode::PageUp => at.saturating_sub(PAGE),
            KeyCode::Char('j') | KeyCode::Down => at + 1,
            KeyCode::Char('k') | KeyCode::Up => at.saturating_sub(1),
            KeyCode::Char('g') | KeyCode::Home => 0,
            KeyCode::Char('G') | KeyCode::End => last,
            // The next heading, the previous one, or the start of this one.
            KeyCode::Char(']') => {
                let headings = self.headings.borrow();
                headings.iter().copied().find(|h| *h > at).unwrap_or(at)
            }
            KeyCode::Char('[') => {
                let headings = self.headings.borrow();
                headings.iter().rev().copied().find(|h| *h < at).unwrap_or(0)
            }
            _ => at,
        };
        self.scroll.set(target.min(last));
    }

    pub fn paste(&mut self, text: &str) {
        if self.filtering {
            self.filter.insert_str(text);
            self.scroll.set(0);
        }
    }

    /// The visible lines as screen rows of this width, remembering where the headings are.
    fn screen_rows(&self, width: usize) -> Vec<Line<'static>> {
        let mut rows = Vec::new();
        let mut headings = Vec::new();
        let mut open_at = self.open_at.borrow_mut();
        for line in self.visible() {
            match line {
                PageLine::Heading(title) => {
                    // An empty row between topics, except at the very top.
                    if !rows.is_empty() {
                        rows.push(Line::default());
                    }
                    if open_at.as_deref() == Some(title.as_str()) {
                        self.scroll.set(rows.len());
                        *open_at = None;
                    }
                    headings.push(rows.len());
                    rows.push(Line::from(title.clone().cyan().bold()));
                }
                PageLine::Key(keys, text) => rows.push(Line::from(vec![
                    fit(keys, KEY_WIDTH, false).yellow(),
                    "  ".into(),
                    text.clone().into(),
                ])),
                PageLine::Text(text) => {
                    rows.extend(wrapped(text, width).into_iter().map(Line::from));
                }
            }
        }
        self.rows.set(rows.len());
        *self.headings.borrow_mut() = headings;
        rows
    }

    pub fn render(&self, frame: &mut Frame) {
        let area = popup_area(frame.area());
        frame.render_widget(Clear, area);
        let block = Block::bordered()
            .title(self.title)
            .title_bottom(" j k scroll · ] [ next, previous topic · / filter · Esc close ")
            .border_style(Style::new().fg(Color::Cyan));
        let inner = block.inner(area);
        frame.render_widget(block, area);
        if inner.height < 2 {
            return;
        }
        let filter = Rect { height: 1, ..inner };
        if self.filtering || !self.filter.is_empty() {
            frame.render_widget(Paragraph::new("/".cyan()), Rect { width: 1, ..filter });
            let input = Rect { x: filter.x + 1, width: filter.width.saturating_sub(1), ..filter };
            self.filter.render(frame, input, None, "", self.filtering);
        }
        let body = Rect { y: inner.y + 1, height: inner.height - 1, ..inner };
        let rows = self.screen_rows(usize::from(body.width));
        self.scroll.set(self.scroll.get().min(rows.len().saturating_sub(1)));
        let shown: Vec<Line> =
            rows.into_iter().skip(self.scroll.get()).take(usize::from(body.height)).collect();
        frame.render_widget(Paragraph::new(shown), body);
    }
}

/// A paragraph as rows of `width`, breaking between words. The rows of a list's item line up.
fn wrapped(text: &str, width: usize) -> Vec<String> {
    let indent = if text.starts_with("- ") { "  " } else { "" };
    let width = width.max(indent.len() + 1);
    let mut rows = Vec::new();
    let mut row = String::new();
    for word in text.split(' ') {
        let needed = text_width(&row) + usize::from(!row.is_empty()) + text_width(word);
        if !row.is_empty() && needed > width {
            rows.push(std::mem::take(&mut row));
            row.push_str(indent);
            row.push_str(word);
            continue;
        }
        if !row.is_empty() {
            row.push(' ');
        }
        row.push_str(word);
    }
    rows.push(row);
    rows
}

fn popup_area(screen: Rect) -> Rect {
    let [area] =
        Layout::horizontal([Constraint::Percentage(SIZE_PERCENT)]).flex(Flex::Center).areas(screen);
    let [area] =
        Layout::vertical([Constraint::Percentage(SIZE_PERCENT)]).flex(Flex::Center).areas(area);
    area
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(help: &mut HelpWindow, code: KeyCode) -> HelpAction {
        help.on_key(KeyEvent::new(code, KeyModifiers::NONE))
    }

    fn filter_by(help: &mut HelpWindow, text: &str) {
        press(help, KeyCode::Char('/'));
        for c in text.chars() {
            press(help, KeyCode::Char(c));
        }
    }

    fn laid_out(help: &HelpWindow) {
        help.screen_rows(60);
    }

    #[test]
    fn the_two_pages_are_different() {
        let (keymap, help) = (HelpWindow::keymap(), HelpWindow::help(None));
        assert!(keymap.lines.iter().all(|l| !matches!(l, PageLine::Text(_))));
        assert!(help.lines.iter().all(|l| !matches!(l, PageLine::Key(..))));
    }

    #[test]
    fn filter_keeps_matches_and_their_headings() {
        let mut keymap = HelpWindow::keymap();
        let all = keymap.visible().len();
        filter_by(&mut keymap, "previous field");
        let shown = keymap.visible();
        assert!(shown.len() < all);
        assert_eq!(shown[0], &PageLine::Heading("Forms".into()));
        assert!(matches!(shown[1], PageLine::Key(keys, _) if keys.starts_with("↓")));
        assert_eq!(shown.len(), 2);
    }

    #[test]
    fn filter_finds_paragraphs_of_the_help() {
        let mut help = HelpWindow::help(None);
        filter_by(&mut help, "SIGKILL");
        let shown = help.visible();
        assert!(matches!(shown[0], PageLine::Heading(title) if title == "Running and stopping"));
        assert!(matches!(shown[1], PageLine::Text(text) if text.contains("SIGKILL")));
    }

    #[test]
    fn typing_in_the_filter_is_not_a_command() {
        let mut help = HelpWindow::keymap();
        filter_by(&mut help, "q");
        assert_eq!(press(&mut help, KeyCode::Char('q')), HelpAction::None);
        // Esc leaves the filter first, and then the window.
        assert_eq!(press(&mut help, KeyCode::Esc), HelpAction::None);
        assert_eq!(help.filter.value(), "");
        assert_eq!(press(&mut help, KeyCode::Esc), HelpAction::Close);
    }

    #[test]
    fn scrolls_within_bounds() {
        let mut help = HelpWindow::help(None);
        laid_out(&help);
        press(&mut help, KeyCode::Char('k'));
        assert_eq!(help.scroll.get(), 0);
        press(&mut help, KeyCode::Char('G'));
        let last = help.rows.get() - 1;
        assert_eq!(help.scroll.get(), last);
        press(&mut help, KeyCode::Down);
        assert_eq!(help.scroll.get(), last);
    }

    #[test]
    fn goes_between_topics_and_opens_at_one() {
        let mut help = HelpWindow::help(None);
        laid_out(&help);
        let headings = help.headings.borrow().clone();
        assert_eq!(headings.len(), TOPICS.len());
        press(&mut help, KeyCode::Char(']'));
        assert_eq!(help.scroll.get(), headings[1]);
        press(&mut help, KeyCode::Char(']'));
        assert_eq!(help.scroll.get(), headings[2]);
        press(&mut help, KeyCode::Char('['));
        assert_eq!(help.scroll.get(), headings[1]);

        let opened = HelpWindow::help(Some("output"));
        laid_out(&opened);
        let at = TOPICS.iter().position(|t| t.name == "output").unwrap();
        assert_eq!(opened.scroll.get(), headings[at]);
    }

    #[test]
    fn wraps_between_words_and_lines_up_list_items() {
        assert_eq!(wrapped("one two three", 8), ["one two", "three"]);
        assert_eq!(wrapped("- one two three", 8), ["- one", "  two", "  three"]);
        // A word longer than the row has it to itself.
        assert_eq!(wrapped("a verylongword b", 5), ["a", "verylongword", "b"]);
        assert_eq!(wrapped("", 5), [""]);
    }
}
