//! A form of text fields, some with completion: a script of the scripts folder, or a folder on
//! disk. The collection and item forms are made of it.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use ratatui::{
    Frame,
    crossterm::event::{KeyCode, KeyEvent, KeyModifiers},
    layout::{Position, Rect},
    style::{Color, Modifier, Style, Stylize},
    text::Line,
    widgets::{Block, Clear, Paragraph},
};
use ttr_core::resolve_dir;
use ttr_ui::{PopupRow, TextInput, centered, fit, render_popup, text_width};

use crate::{
    complete::Suggestion,
    env::{EnvAction, EnvEditor, Inherited},
};

const WIDTH: u16 = 80;
const LABEL_WIDTH: usize = 11;

/// What a field completes.
#[derive(Debug, Clone)]
pub enum Kind {
    Text,
    /// One of these scripts, with what each does.
    Script(Vec<(String, String)>),
    /// A folder, a relative one against this one.
    Dir(PathBuf),
    /// Variables, edited in their own window: what the levels before set, and the name of the
    /// level edited.
    Env(Vec<Inherited>, &'static str),
}

#[derive(Debug)]
pub struct Field {
    label: &'static str,
    input: TextInput,
    kind: Kind,
    placeholder: String,
    /// The variables of an [`Kind::Env`] field.
    env: BTreeMap<String, String>,
}

impl Field {
    pub fn new(label: &'static str, value: &str, kind: Kind, placeholder: &str) -> Self {
        Self {
            label,
            input: TextInput::new(value),
            kind,
            placeholder: placeholder.to_owned(),
            env: BTreeMap::new(),
        }
    }

    /// Variables, with those of the levels before for the view.
    pub fn env(
        label: &'static str,
        env: BTreeMap<String, String>,
        inherited: Vec<Inherited>,
        level: &'static str,
    ) -> Self {
        let placeholder = "none: Enter edits them, or paste a .env here";
        Self { env, ..Self::new(label, "", Kind::Env(inherited, level), placeholder) }
    }

    fn is_env(&self) -> bool {
        matches!(self.kind, Kind::Env(..))
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum FormAction {
    None,
    Cancel,
    /// The values of the fields, in order.
    Save(Vec<String>),
}

#[derive(Debug)]
pub struct Form {
    title: String,
    fields: Vec<Field>,
    focus: usize,
    /// Lines under the fields: what is inherited, and such.
    hint: Vec<String>,
    /// The suggestion chosen with Ctrl+n / Ctrl+p.
    chosen: Option<usize>,
    /// The variables window of the focused field, while open.
    env_editor: Option<EnvEditor>,
    pub error: Option<String>,
}

impl Form {
    pub fn new(title: impl Into<String>, fields: Vec<Field>, hint: Vec<String>) -> Self {
        Self {
            title: title.into(),
            fields,
            focus: 0,
            hint,
            chosen: None,
            env_editor: None,
            error: None,
        }
    }

    pub fn focus(mut self, field: usize) -> Self {
        self.focus = field.min(self.fields.len() - 1);
        self
    }

    /// The variables of the first variables field.
    pub fn env(&self) -> BTreeMap<String, String> {
        self.fields.iter().find(|f| f.is_env()).map(|f| f.env.clone()).unwrap_or_default()
    }

    pub fn paste(&mut self, text: &str) {
        if self.fields[self.focus].is_env() && self.env_editor.is_none() {
            self.open_env();
        }
        if let Some(editor) = &mut self.env_editor {
            return editor.paste(text);
        }
        self.fields[self.focus].input.insert_str(text);
        self.chosen = None;
    }

    fn open_env(&mut self) {
        let field = &self.fields[self.focus];
        if let Kind::Env(inherited, level) = &field.kind {
            let title = format!("{} · variables", self.title);
            self.env_editor =
                Some(EnvEditor::new(title, level, field.env.clone(), inherited.clone()));
        }
    }

    /// What the focused field could become.
    fn suggestions(&self) -> Vec<Suggestion> {
        let field = &self.fields[self.focus];
        let typed = field.input.value();
        let found = match &field.kind {
            Kind::Text | Kind::Env(..) => Vec::new(),
            Kind::Script(scripts) => {
                let items = scripts
                    .iter()
                    .map(|(path, does)| Suggestion {
                        value: path.clone(),
                        detail: does.clone(),
                        mark: "≡",
                    })
                    .collect();
                crate::complete::ranked(typed, items, true)
            }
            Kind::Dir(base) => {
                let (folder, names) = folders_matching(typed, base);
                names
                    .into_iter()
                    .map(|name| Suggestion {
                        value: format!("{folder}{name}/"),
                        detail: "folder".into(),
                        mark: "/",
                    })
                    .collect()
            }
        };
        // Done: what is typed is the only one.
        if found.len() == 1 && found[0].value == typed { Vec::new() } else { found }
    }

    pub fn on_key(&mut self, key: KeyEvent) -> FormAction {
        if let Some(editor) = &mut self.env_editor {
            if editor.on_key(key) == EnvAction::Close {
                self.fields[self.focus].env = std::mem::take(&mut editor.own);
                self.env_editor = None;
            }
            return FormAction::None;
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let last = self.fields.len() - 1;
        let env = self.fields[self.focus].is_env();
        match key.code {
            KeyCode::Enter | KeyCode::Char(_) if env && !ctrl => self.open_env(),
            KeyCode::Esc => return FormAction::Cancel,
            KeyCode::Char('s') if ctrl => return self.submit(),
            KeyCode::Char('n' | 'j') if ctrl => self.choose(1),
            KeyCode::Char('p' | 'k') if ctrl => self.choose(-1),
            KeyCode::Enter if self.focus == last => return self.submit(),
            KeyCode::Right if self.fields[self.focus].input.at_end() && self.accept() => {}
            KeyCode::Enter | KeyCode::Down => self.move_focus(1),
            KeyCode::Tab => {
                if !self.accept() {
                    self.move_focus(1);
                }
            }
            KeyCode::BackTab | KeyCode::Up => self.move_focus(-1),
            _ => {
                if self.fields[self.focus].input.handle_key(key) {
                    self.error = None;
                    self.chosen = None;
                }
            }
        }
        FormAction::None
    }

    fn move_focus(&mut self, step: isize) {
        let len = self.fields.len() as isize;
        self.focus = (self.focus as isize + step).rem_euclid(len) as usize;
        self.chosen = None;
    }

    fn choose(&mut self, step: isize) {
        let len = self.suggestions().len() as isize;
        if len == 0 {
            return;
        }
        // The first is shown before any choice.
        let at = self.chosen.unwrap_or(0) as isize;
        self.chosen = Some((at + step).rem_euclid(len) as usize);
    }

    /// Puts the chosen suggestion, or the first, into the field. Returns whether it changed.
    fn accept(&mut self) -> bool {
        let suggestions = self.suggestions();
        let Some(taken) = suggestions.get(self.chosen.unwrap_or(0)) else {
            return false;
        };
        self.chosen = None;
        let input = &mut self.fields[self.focus].input;
        if input.value() == taken.value {
            return false;
        }
        input.set(taken.value.clone());
        self.error = None;
        true
    }

    fn submit(&mut self) -> FormAction {
        FormAction::Save(self.fields.iter().map(|f| f.input.value().trim().to_owned()).collect())
    }

    /// Puts the cursor on a field, as the error is about it.
    pub fn fail(&mut self, field: usize, error: String) {
        self.focus = field.min(self.fields.len() - 1);
        self.error = Some(error);
    }

    /// The rest of the chosen suggestion after the typed text, dimmed. Returns where the list
    /// of suggestions goes: under the cursor.
    fn render_ghost(&self, frame: &mut Frame, input: Rect) -> Option<Position> {
        let field = &self.fields[self.focus];
        let suggestions = self.suggestions();
        let item = suggestions.get(self.chosen.unwrap_or(0))?;
        let typed = field.input.value();
        let used = u16::try_from(text_width(typed)).unwrap_or(u16::MAX);
        if !field.input.at_end() || used >= input.width {
            return None;
        }
        let ghost = item.value.strip_prefix(typed).unwrap_or_default().to_owned();
        let area = Rect { x: input.x + used, width: input.width - used, ..input };
        let style = Style::new().fg(Color::DarkGray).add_modifier(Modifier::ITALIC);
        frame.render_widget(Paragraph::new(Line::styled(ghost, style)), area);
        Some(Position::new(input.x + used, input.y))
    }

    pub fn render(&self, frame: &mut Frame) {
        let rows = self.fields.len() + 1 + self.hint.len() + 1;
        let height = u16::try_from(rows).unwrap_or(u16::MAX) + 2;
        let area = centered(frame.area(), WIDTH, height);
        frame.render_widget(Clear, area);
        let block = Block::bordered()
            .title(format!(" {} ", self.title))
            .title_bottom(
                " Tab takes the suggestion, else next field · Ctrl+n Ctrl+p choose · Ctrl+s save · Esc cancel ",
            )
            .border_style(Style::new().fg(Color::Cyan));
        let inner = block.inner(area);
        frame.render_widget(block, area);
        if inner.width <= LABEL_WIDTH as u16 + 1 {
            return;
        }
        let input_x = inner.x + LABEL_WIDTH as u16;
        let input_width = inner.width - LABEL_WIDTH as u16;
        let mut y = inner.y;
        let mut anchor = None;
        for (i, field) in self.fields.iter().enumerate() {
            if y >= inner.bottom() {
                return;
            }
            let label = fit(field.label, LABEL_WIDTH, false);
            let label = if self.focus == i { label.cyan().bold() } else { label.into() };
            frame.render_widget(Paragraph::new(label), Rect { y, height: 1, ..inner });
            let input = Rect { x: input_x, y, width: input_width, height: 1 };
            if field.is_env() {
                let summary = crate::env::summary(&field.env, usize::from(input_width));
                let line = if summary.is_empty() {
                    Line::from(field.placeholder.clone().dark_gray())
                } else {
                    Line::from(summary)
                };
                frame.render_widget(Paragraph::new(line), input);
            } else {
                field.input.render(frame, input, None, &field.placeholder, self.focus == i);
                if self.focus == i {
                    anchor = self.render_ghost(frame, input);
                }
            }
            y += 1;
        }
        let width = usize::from(inner.width);
        let mut lines = vec![Line::default()];
        lines.extend(self.hint.iter().map(|h| Line::from(fit(h, width, false).dark_gray())));
        lines.push(match &self.error {
            Some(error) => Line::from(fit(error, width, false).red()),
            None => Line::default(),
        });
        let rest = Rect { y, height: inner.bottom().saturating_sub(y), ..inner };
        frame.render_widget(Paragraph::new(lines), rest);
        if let Some(anchor) = anchor {
            let suggestions = self.suggestions();
            let rows: Vec<PopupRow> = suggestions
                .iter()
                .map(|s| PopupRow { mark: s.mark, label: &s.value, detail: &s.detail })
                .collect();
            render_popup(frame, anchor, &rows, self.chosen.unwrap_or(0));
        }
        if let Some(editor) = &self.env_editor {
            editor.render(frame);
        }
    }
}

/// The folder part of what is typed, as typed, and the names of its subfolders starting with the
/// rest, in order. Hidden ones only if a `.` is typed.
fn folders_matching(typed: &str, base: &Path) -> (String, Vec<String>) {
    let (folder, start) = match typed.rfind(['/', std::path::MAIN_SEPARATOR]) {
        Some(i) => typed.split_at(i + 1),
        None => ("", typed),
    };
    let Ok(entries) = std::fs::read_dir(resolve_dir(folder, base)) else {
        return (folder.to_owned(), Vec::new());
    };
    let mut names: Vec<String> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.path().is_dir())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| {
            name.starts_with(start) && (start.starts_with('.') || !name.starts_with('.'))
        })
        .collect();
    names.sort();
    (folder.to_owned(), names)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(form: &mut Form, code: KeyCode) -> FormAction {
        form.on_key(KeyEvent::new(code, KeyModifiers::NONE))
    }

    fn ctrl(form: &mut Form, c: char) -> FormAction {
        form.on_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL))
    }

    fn typed(form: &mut Form, text: &str) {
        for c in text.chars() {
            press(form, KeyCode::Char(c));
        }
    }

    fn form(base: &Path) -> Form {
        let scripts = ["web/dev.sh", "web/build.sh", "db/seed.sh"]
            .map(|s| (s.to_owned(), String::new()))
            .to_vec();
        Form::new(
            "Item",
            vec![
                Field::new("Script", "", Kind::Script(scripts), ""),
                Field::new("Name", "", Kind::Text, ""),
                Field::new("Directory", "", Kind::Dir(base.to_owned()), ""),
            ],
            vec![],
        )
    }

    #[test]
    fn completes_scripts_fuzzily() {
        let base = tempfile::tempdir().unwrap();
        let mut f = form(base.path());
        typed(&mut f, "wbuild");
        press(&mut f, KeyCode::Tab);
        assert_eq!(f.fields[0].input.value(), "web/build.sh");
        // Complete: Tab goes on.
        press(&mut f, KeyCode::Tab);
        assert_eq!(f.focus, 1);
        press(&mut f, KeyCode::Up);
        f.fields[0].input.set("");
        ctrl(&mut f, 'n');
        press(&mut f, KeyCode::Tab);
        assert_eq!(f.fields[0].input.value(), "web/build.sh");
        // → at the end takes it too.
        f.fields[0].input.set("db/s");
        press(&mut f, KeyCode::Right);
        assert_eq!(f.fields[0].input.value(), "db/seed.sh");
    }

    #[test]
    fn variables_have_a_window_of_their_own() {
        let base = tempfile::tempdir().unwrap();
        let inherited = vec![Inherited { name: "A".into(), value: "1".into(), from: "collection" }];
        let mut f =
            Form::new("Item", vec![Field::env("Env", BTreeMap::new(), inherited, "item")], vec![]);
        // Pasting a .env on the field opens the window with it.
        f.paste("B=2\nC=3\n");
        assert!(f.env_editor.is_some());
        press(&mut f, KeyCode::Esc);
        assert!(f.env_editor.is_none());
        assert_eq!(f.env().len(), 2);
        press(&mut f, KeyCode::Enter);
        press(&mut f, KeyCode::Char('a'));
        typed(&mut f, "D=4");
        press(&mut f, KeyCode::Enter);
        press(&mut f, KeyCode::Esc);
        assert_eq!(f.env()["D"], "4");
        assert_eq!(ctrl(&mut f, 's'), FormAction::Save(vec![String::new()]));
        drop(base);
    }

    #[test]
    fn completes_folders_and_saves_the_values() {
        let base = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(base.path().join("frontend/src")).unwrap();
        let mut f = form(base.path()).focus(2);
        typed(&mut f, "fr");
        press(&mut f, KeyCode::Tab);
        assert_eq!(f.fields[2].input.value(), "frontend/");
        press(&mut f, KeyCode::Tab);
        assert_eq!(f.fields[2].input.value(), "frontend/src/");
        let saved = ctrl(&mut f, 's');
        assert_eq!(
            saved,
            FormAction::Save(vec![String::new(), String::new(), "frontend/src/".into()])
        );
        f.fail(0, "no".into());
        assert_eq!((f.focus, f.error.as_deref()), (0, Some("no")));
        assert_eq!(press(&mut f, KeyCode::Esc), FormAction::Cancel);
    }
}
