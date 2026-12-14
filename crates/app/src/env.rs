//! The variables editor: one row per variable, with where each comes from. The level being
//! edited, a collection or an item, has its own rows; the levels before it are shown too, so
//! what a task really gets is in view, and setting one of them here overrides it.

use std::{cell::Cell, collections::BTreeMap};

use ratatui::{
    Frame,
    crossterm::event::{KeyCode, KeyEvent, KeyModifiers},
    layout::{Constraint, Flex, Layout, Rect},
    style::{Color, Modifier, Style, Stylize},
    text::{Line, Span},
    widgets::{Block, Clear, Paragraph},
};
use ttr_ui::{TextInput, fit, text_width};

const SIZE_PERCENT: u16 = 80;
const NAME_WIDTH: usize = 28;

/// A variable of a level before the one edited.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inherited {
    pub name: String,
    pub value: String,
    /// The level it comes from: `script`, `collection`.
    pub from: &'static str,
}

#[derive(Debug, PartialEq, Eq)]
pub enum EnvAction {
    None,
    /// Done: the variables are in [`EnvEditor::own`].
    Close,
}

/// What the line at the bottom is typing.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Edit {
    /// `NAME=value`, a new one.
    Add,
    /// The value of this one.
    Value(String),
    Filter,
}

/// A row as shown.
struct Row<'a> {
    name: &'a str,
    value: &'a str,
    /// Set at the level edited.
    own: bool,
    from: &'static str,
    /// What it overrides, from a level before.
    overrides: Option<&'a Inherited>,
}

#[derive(Debug)]
pub struct EnvEditor {
    title: String,
    /// The name of the level edited, for the rows it sets.
    level: &'static str,
    pub own: BTreeMap<String, String>,
    inherited: Vec<Inherited>,
    cursor: usize,
    offset: Cell<usize>,
    filter: String,
    edit: Option<(Edit, TextInput)>,
    message: Option<(String, bool)>,
}

impl EnvEditor {
    pub fn new(
        title: impl Into<String>,
        level: &'static str,
        own: BTreeMap<String, String>,
        inherited: Vec<Inherited>,
    ) -> Self {
        Self {
            title: title.into(),
            level,
            own,
            inherited,
            cursor: 0,
            offset: Cell::new(0),
            filter: String::new(),
            edit: None,
            message: None,
        }
    }

    /// Every variable the level sees, by name: its own, and the levels before it that it
    /// doesn't override; the last of those wins.
    fn rows(&self) -> Vec<Row<'_>> {
        let mut rows: BTreeMap<&str, Row> = BTreeMap::new();
        for (i, inherited) in self.inherited.iter().enumerate() {
            let overrides = self.inherited[..i].iter().rev().find(|b| b.name == inherited.name);
            rows.insert(
                &inherited.name,
                Row {
                    name: &inherited.name,
                    value: &inherited.value,
                    own: false,
                    from: inherited.from,
                    overrides,
                },
            );
        }
        for (name, value) in &self.own {
            let before = self.inherited.iter().rev().find(|i| &i.name == name);
            rows.insert(name, Row { name, value, own: true, from: self.level, overrides: before });
        }
        let wanted = self.filter.to_lowercase();
        rows.into_values()
            .filter(|r| {
                wanted.is_empty()
                    || r.name.to_lowercase().contains(&wanted)
                    || r.value.to_lowercase().contains(&wanted)
            })
            .collect()
    }

    fn selected_name(&self) -> Option<String> {
        self.rows().get(self.cursor).map(|r| r.name.to_owned())
    }

    fn select(&mut self, name: &str) {
        if let Some(i) = self.rows().iter().position(|r| r.name == name) {
            self.cursor = i;
        }
    }

    fn clamp(&mut self) {
        self.cursor = self.cursor.min(self.rows().len().saturating_sub(1));
    }

    /// Adds the variables of a text like a `.env` file. Says how many.
    pub fn paste(&mut self, text: &str) {
        if let Some((_, input)) = &mut self.edit {
            return input.insert_str(text);
        }
        // Terminals paste line breaks as \r.
        let found: Vec<(String, String)> =
            text.split(['\r', '\n']).filter_map(assignment).collect();
        let Some((last, _)) = found.last().cloned() else {
            self.message = Some(("no NAME=value lines in what was pasted".into(), true));
            return;
        };
        let count = found.len();
        self.own.extend(found);
        self.filter.clear();
        self.select(&last);
        self.message = Some((format!("{count} variables pasted"), false));
    }

    pub fn on_key(&mut self, key: KeyEvent) -> EnvAction {
        if self.edit.is_some() {
            self.on_edit_key(key);
            return EnvAction::None;
        }
        self.message = None;
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let last = self.rows().len().saturating_sub(1);
        match key.code {
            KeyCode::Esc if !self.filter.is_empty() => {
                self.filter.clear();
                self.clamp();
            }
            KeyCode::Esc | KeyCode::Char('q') => return EnvAction::Close,
            KeyCode::Char('s') if ctrl => return EnvAction::Close,
            KeyCode::Char('j') | KeyCode::Down => self.cursor = (self.cursor + 1).min(last),
            KeyCode::Char('k') | KeyCode::Up => self.cursor = self.cursor.saturating_sub(1),
            KeyCode::Char('g') | KeyCode::Home => self.cursor = 0,
            KeyCode::Char('G') | KeyCode::End => self.cursor = last,
            KeyCode::Char('a' | 'o') => self.edit = Some((Edit::Add, TextInput::default())),
            KeyCode::Char('/') => {
                self.edit = Some((Edit::Filter, TextInput::new(self.filter.clone())));
            }
            KeyCode::Enter | KeyCode::Char('e' | 'i') => {
                let Some(row) = self
                    .rows()
                    .into_iter()
                    .nth(self.cursor)
                    .map(|r| (r.name.to_owned(), r.value.to_owned()))
                else {
                    self.edit = Some((Edit::Add, TextInput::default()));
                    return EnvAction::None;
                };
                self.edit = Some((Edit::Value(row.0), TextInput::new(row.1)));
            }
            KeyCode::Char('D' | 'x') | KeyCode::Delete => {
                let Some(name) = self.selected_name() else {
                    return EnvAction::None;
                };
                if self.own.remove(&name).is_some() {
                    let back = if self.inherited.iter().any(|i| i.name == name) {
                        format!("{name} is the inherited value again")
                    } else {
                        format!("{name} deleted")
                    };
                    self.message = Some((back, false));
                    self.clamp();
                } else {
                    let text =
                        format!("{name} comes from a level before: it can only be overridden here");
                    self.message = Some((text, true));
                }
            }
            _ => {}
        }
        EnvAction::None
    }

    fn on_edit_key(&mut self, key: KeyEvent) {
        let Some((edit, input)) = &mut self.edit else {
            return;
        };
        match key.code {
            KeyCode::Esc => {
                if *edit == Edit::Filter {
                    self.filter.clear();
                }
                self.edit = None;
            }
            KeyCode::Enter => {
                let text = input.value().to_owned();
                match edit.clone() {
                    Edit::Filter => {
                        self.filter = text;
                        self.cursor = 0;
                    }
                    Edit::Value(name) => {
                        self.own.insert(name.clone(), text.trim().to_owned());
                        self.select(&name);
                    }
                    Edit::Add => match assignment(&text) {
                        Some((name, value)) => {
                            self.own.insert(name.clone(), value);
                            self.filter.clear();
                            self.select(&name);
                        }
                        None => {
                            self.message = Some(("type NAME=value".into(), true));
                            return;
                        }
                    },
                }
                self.edit = None;
            }
            _ => {
                input.handle_key(key);
                if *edit == Edit::Filter {
                    self.filter = input.value().to_owned();
                    self.cursor = 0;
                }
            }
        }
    }

    pub fn render(&self, frame: &mut Frame) {
        let [area] = Layout::horizontal([Constraint::Percentage(SIZE_PERCENT)])
            .flex(Flex::Center)
            .areas(frame.area());
        let [area] =
            Layout::vertical([Constraint::Percentage(SIZE_PERCENT)]).flex(Flex::Center).areas(area);
        frame.render_widget(Clear, area);
        let own = self.own.len();
        let block = Block::bordered()
            .title(format!(" {} · {own} set here ", self.title))
            .title_bottom(" a add · Enter change · D delete · / filter · paste a .env · Esc done ")
            .border_style(Style::new().fg(Color::Cyan));
        let inner = block.inner(area);
        frame.render_widget(block, area);
        if inner.height < 3 {
            return;
        }
        let width = usize::from(inner.width);
        let rows = self.rows();
        let name_width =
            rows.iter().map(|r| text_width(r.name)).max().unwrap_or(4).clamp(4, NAME_WIDTH);
        let from_width = 10;
        let value_width = width.saturating_sub(name_width + from_width + 4);
        let height = usize::from(inner.height) - 2;
        let mut offset = self.offset.get();
        if self.cursor < offset {
            offset = self.cursor;
        } else if self.cursor >= offset + height {
            offset = self.cursor + 1 - height;
        }
        self.offset.set(offset);
        let mut lines = vec![Line::from(vec![
            format!(" {} ", fit("NAME", name_width, false)).dark_gray(),
            format!("{} ", fit("VALUE", value_width, false)).dark_gray(),
            fit("FROM", from_width, false).dark_gray(),
        ])];
        if rows.is_empty() {
            let text = if self.filter.is_empty() {
                "No variables: a adds one, or paste NAME=value lines"
            } else {
                "Nothing matches the filter: Esc clears it"
            };
            lines.push(Line::from(format!(" {text}").dark_gray()));
        }
        for (i, row) in rows.iter().enumerate().skip(offset).take(height) {
            let mut value = row.value.to_owned();
            if let Some(before) = row.overrides {
                value.push_str(&format!("   (over {}: {})", before.from, before.value));
            }
            let from =
                if row.overrides.is_some() { format!("{} ↑", row.from) } else { row.from.into() };
            let style = if row.own { Style::new() } else { Style::new().fg(Color::DarkGray) };
            let mut line = Line::from(vec![
                Span::styled(
                    format!(" {} ", fit(row.name, name_width, false)),
                    style.add_modifier(Modifier::BOLD),
                ),
                Span::styled(format!("{} ", fit(&value, value_width, false)), style),
                Span::styled(
                    fit(&from, from_width, false),
                    if row.own { Style::new().fg(Color::Cyan) } else { style },
                ),
            ]);
            if i == self.cursor {
                line = line.patch_style(Style::new().bg(Color::Indexed(238)));
            }
            lines.push(line);
        }
        let list = Rect { height: inner.height - 1, ..inner };
        frame.render_widget(Paragraph::new(lines), list);
        let bottom = Rect { y: inner.bottom() - 1, height: 1, ..inner };
        match &self.edit {
            Some((edit, input)) => {
                let label = match edit {
                    Edit::Add => " NAME=value: ".to_owned(),
                    Edit::Value(name) => format!(" {name}=",),
                    Edit::Filter => " /".to_owned(),
                };
                let label_width = u16::try_from(text_width(&label)).unwrap_or(0).min(bottom.width);
                frame.render_widget(Paragraph::new(label.cyan()), bottom);
                let rest =
                    Rect { x: bottom.x + label_width, width: bottom.width - label_width, ..bottom };
                input.render(frame, rest, None, "", true);
            }
            None => {
                let line = match &self.message {
                    Some((text, true)) => Line::from(format!(" {text}").red()),
                    Some((text, false)) => Line::from(format!(" {text}").green()),
                    None if !self.filter.is_empty() => {
                        Line::from(format!(" /{}", self.filter).cyan())
                    }
                    None => Line::from(
                        " Gray rows come from a level before; changing one overrides it here"
                            .dark_gray(),
                    ),
                };
                frame.render_widget(Paragraph::new(line), bottom);
            }
        }
    }
}

/// `NAME=value` from a line of a `.env` file: `export` and quotes go, comments and blank lines
/// give nothing.
pub fn assignment(line: &str) -> Option<(String, String)> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let line = line.strip_prefix("export ").unwrap_or(line);
    let (name, value) = line.split_once('=')?;
    let name = name.trim();
    if name.is_empty() || name.contains(char::is_whitespace) {
        return None;
    }
    let value = value.trim();
    let unquoted = ['"', '\'']
        .iter()
        .find_map(|q| value.strip_prefix(*q).and_then(|v| v.strip_suffix(*q)))
        .unwrap_or(value);
    Some((name.to_owned(), unquoted.to_owned()))
}

/// A short account of variables for a form's field: `PORT=3000, NODE_ENV=dev, … (5)`.
pub fn summary(env: &BTreeMap<String, String>, width: usize) -> String {
    if env.is_empty() {
        return String::new();
    }
    let all = env.iter().map(|(n, v)| format!("{n}={v}")).collect::<Vec<_>>().join(", ");
    let count = format!("  ({})", env.len());
    format!("{}{count}", fit(&all, width.saturating_sub(count.len()), false).trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(editor: &mut EnvEditor, code: KeyCode) -> EnvAction {
        editor.on_key(KeyEvent::new(code, KeyModifiers::NONE))
    }

    fn typed(editor: &mut EnvEditor, text: &str) {
        for c in text.chars() {
            press(editor, KeyCode::Char(c));
        }
    }

    fn editor() -> EnvEditor {
        let own = BTreeMap::from([("PORT".to_owned(), "4000".to_owned())]);
        let inherited = vec![
            Inherited { name: "PORT".into(), value: "3000".into(), from: "script" },
            Inherited { name: "NODE_ENV".into(), value: "test".into(), from: "script" },
            Inherited { name: "NODE_ENV".into(), value: "development".into(), from: "collection" },
        ];
        EnvEditor::new("web/dev", "item", own, inherited)
    }

    #[test]
    fn shows_every_level_with_the_winner() {
        let e = editor();
        let rows = e.rows();
        let shown: Vec<(&str, &str, bool, &str)> =
            rows.iter().map(|r| (r.name, r.value, r.own, r.from)).collect();
        assert_eq!(
            shown,
            [("NODE_ENV", "development", false, "collection"), ("PORT", "4000", true, "item")]
        );
        assert_eq!(rows[1].overrides.unwrap().value, "3000");
    }

    #[test]
    fn adds_changes_overrides_and_deletes() {
        let mut e = editor();
        typed(&mut e, "a");
        typed(&mut e, "DEBUG=1");
        press(&mut e, KeyCode::Enter);
        assert_eq!(e.own["DEBUG"], "1");
        // Changing an inherited row sets it here.
        press(&mut e, KeyCode::Char('g'));
        press(&mut e, KeyCode::Char('j'));
        assert_eq!(e.selected_name().as_deref(), Some("NODE_ENV"));
        press(&mut e, KeyCode::Enter);
        for _ in 0.."development".len() {
            press(&mut e, KeyCode::Backspace);
        }
        typed(&mut e, "production");
        press(&mut e, KeyCode::Enter);
        assert_eq!(e.own["NODE_ENV"], "production");
        // Deleting it brings the inherited value back; an inherited one can't go.
        press(&mut e, KeyCode::Char('D'));
        assert!(!e.own.contains_key("NODE_ENV"));
        press(&mut e, KeyCode::Char('D'));
        assert!(e.message.as_ref().unwrap().1);
        assert_eq!(press(&mut e, KeyCode::Esc), EnvAction::Close);
    }

    #[test]
    fn filters_by_name_or_value() {
        let mut e = editor();
        typed(&mut e, "/devel");
        assert_eq!(e.rows().len(), 1);
        press(&mut e, KeyCode::Enter);
        assert_eq!(e.rows()[0].name, "NODE_ENV");
        assert_eq!(press(&mut e, KeyCode::Esc), EnvAction::None);
        assert_eq!(e.rows().len(), 2);
    }

    #[test]
    fn pastes_a_dot_env() {
        let mut e = editor();
        e.paste(
            "# db\nexport DB_HOST=localhost\nDB_PASS='a b=c'\n\nnot a variable\nDB_NAME=\"app\"\n",
        );
        assert_eq!(e.own["DB_HOST"], "localhost");
        assert_eq!(e.own["DB_PASS"], "a b=c");
        assert_eq!(e.own["DB_NAME"], "app");
        assert_eq!(e.own.len(), 4);
        assert_eq!(e.message.as_ref().unwrap().0, "3 variables pasted");
    }

    #[test]
    fn summarizes_for_a_field() {
        let env =
            BTreeMap::from([("A".to_owned(), "1".to_owned()), ("B".to_owned(), "2".to_owned())]);
        assert_eq!(summary(&env, 40), "A=1, B=2  (2)");
        assert_eq!(summary(&BTreeMap::new(), 40), "");
        assert!(summary(&env, 9).ends_with("(2)"));
    }
}
