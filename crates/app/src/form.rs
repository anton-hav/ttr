//! A form of text fields, some with completion: a script of the scripts folder, or a folder on
//! disk; some open a window of their own: the variables, the scripts of `package.json`. The
//! collection and item forms are made of it.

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
    /// Scripts of the `package.json` in the folder of the form's directory field, against this
    /// one, chosen in a list; the value is their names, by commas.
    Package(PathBuf),
}

/// The list of a `package.json`'s scripts, each chosen or not.
#[derive(Debug)]
struct Checklist {
    /// Name, command, chosen.
    items: Vec<(String, String, bool)>,
    cursor: usize,
    /// Where the file is, for the title.
    file: String,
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

    fn is_package(&self) -> bool {
        matches!(self.kind, Kind::Package(..))
    }
}

/// The names of a [`Kind::Package`] value.
pub fn package_names(value: &str) -> Vec<String> {
    value.split(',').map(str::trim).filter(|n| !n.is_empty()).map(String::from).collect()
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
    /// The `package.json` list of the focused field, while open.
    checklist: Option<Checklist>,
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
            checklist: None,
            error: None,
        }
    }

    /// Opens the list of the `package.json` scripts, in the folder the directory field says.
    fn open_checklist(&mut self) {
        let Kind::Package(base) = &self.fields[self.focus].kind else {
            return;
        };
        let dir_value = self
            .fields
            .iter()
            .find(|f| matches!(f.kind, Kind::Dir(_)))
            .map(|f| f.input.value().trim().to_owned())
            .unwrap_or_default();
        let dir = resolve_dir(&dir_value, base);
        let scripts = crate::package::scripts(&dir);
        let chosen = package_names(self.fields[self.focus].input.value());
        if scripts.is_empty() && chosen.is_empty() {
            self.error = Some(format!("no scripts in {}", dir.join("package.json").display()));
            return;
        }
        let mut items: Vec<(String, String, bool)> = scripts
            .iter()
            .map(|(name, command)| {
                let what = if crate::package::is_hook(name, &scripts) {
                    format!("hook · {command}")
                } else {
                    command.clone()
                };
                (name.clone(), what, chosen.contains(name))
            })
            .collect();
        for name in chosen {
            if !items.iter().any(|(n, _, _)| *n == name) {
                items.push((name, "not in package.json".into(), true));
            }
        }
        let file = dir.join("package.json").display().to_string();
        self.checklist = Some(Checklist { items, cursor: 0, file });
    }

    fn on_checklist_key(&mut self, key: KeyEvent) {
        let Some(list) = &mut self.checklist else {
            return;
        };
        let len = list.items.len();
        match key.code {
            KeyCode::Char('j') | KeyCode::Down if len > 0 => list.cursor = (list.cursor + 1) % len,
            KeyCode::Char('k') | KeyCode::Up if len > 0 => {
                list.cursor = (list.cursor + len - 1) % len;
            }
            KeyCode::Char(' ') | KeyCode::Char('x') => {
                if let Some(item) = list.items.get_mut(list.cursor) {
                    item.2 = !item.2;
                }
            }
            KeyCode::Char('a') => {
                let all = list.items.iter().all(|i| i.2);
                list.items.iter_mut().for_each(|i| i.2 = !all);
            }
            KeyCode::Enter => {
                let names: Vec<&str> =
                    list.items.iter().filter(|i| i.2).map(|i| i.0.as_str()).collect();
                let value = names.join(", ");
                self.fields[self.focus].input.set(value);
                self.checklist = None;
                self.error = None;
            }
            KeyCode::Esc => self.checklist = None,
            _ => {}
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
            Kind::Text | Kind::Env(..) | Kind::Package(_) => Vec::new(),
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
        if self.checklist.is_some() {
            self.on_checklist_key(key);
            return FormAction::None;
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let last = self.fields.len() - 1;
        let env = self.fields[self.focus].is_env();
        let package = self.fields[self.focus].is_package();
        match key.code {
            KeyCode::Enter | KeyCode::Char(_) if env && !ctrl => self.open_env(),
            KeyCode::Enter | KeyCode::Char(' ') if package => self.open_checklist(),
            KeyCode::Backspace | KeyCode::Delete if package => {
                self.fields[self.focus].input.set(String::new());
            }
            KeyCode::Char(_) if package && !ctrl => {}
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
            if field.is_package() {
                let value = field.input.value();
                let line = if value.is_empty() {
                    Line::from(field.placeholder.clone().dark_gray())
                } else {
                    Line::from(fit(value, usize::from(input_width), false))
                };
                let line = if self.focus == i { line.cyan() } else { line };
                frame.render_widget(Paragraph::new(line), input);
            } else if field.is_env() {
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
        if let Some(list) = &self.checklist {
            render_checklist(frame, list);
        }
    }
}

fn render_checklist(frame: &mut Frame, list: &Checklist) {
    let rows = list.items.len().max(1);
    let height = u16::try_from(rows).unwrap_or(u16::MAX).saturating_add(2).min(frame.area().height);
    let area = centered(frame.area(), WIDTH - 4, height);
    frame.render_widget(Clear, area);
    let block = Block::bordered()
        .title(format!(" {} ", list.file))
        .title_bottom(" Space chooses · a all · Enter takes · Esc cancels ")
        .border_style(Style::new().fg(Color::Cyan));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let width = usize::from(inner.width);
    let name_width = list.items.iter().map(|i| text_width(&i.0)).max().unwrap_or(0).min(width / 2);
    // Scrolled so the cursor shows.
    let shown = usize::from(inner.height).max(1);
    let top = list.cursor.saturating_sub(shown - 1);
    let lines: Vec<Line> = list
        .items
        .iter()
        .enumerate()
        .skip(top)
        .take(shown)
        .map(|(i, (name, what, chosen))| {
            let mark = if *chosen { "[x] " } else { "[ ] " };
            let name = fit(name, name_width, false);
            let rest = width.saturating_sub(4 + name_width + 2);
            let line = Line::from(vec![
                mark.into(),
                name.into(),
                "  ".into(),
                fit(what, rest, false).dark_gray(),
            ]);
            if i == list.cursor { line.reversed() } else { line }
        })
        .collect();
    frame.render_widget(Paragraph::new(lines), inner);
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

    #[test]
    fn package_scripts_are_chosen_in_a_list() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("web")).unwrap();
        std::fs::write(
            dir.path().join("web/package.json"),
            r#"{"scripts": {"dev": "vite", "build": "vite build", "predev": "x"}}"#,
        )
        .unwrap();
        let fields = vec![
            Field::new("Name", "web", Kind::Text, ""),
            Field::new("Directory", "", Kind::Dir(dir.path().into()), ""),
            Field::new("Package", "gone", Kind::Package(dir.path().into()), ""),
        ];
        let mut f = Form::new("t", fields, Vec::new()).focus(2);
        // No package.json where the directory is: nothing but what was chosen.
        press(&mut f, KeyCode::Enter);
        let names: Vec<&str> =
            f.checklist.as_ref().unwrap().items.iter().map(|i| i.0.as_str()).collect();
        assert_eq!(names, ["gone"]);
        press(&mut f, KeyCode::Esc);
        f.focus = 1;
        typed(&mut f, "web");
        f.focus = 2;
        press(&mut f, KeyCode::Enter);
        let list = f.checklist.as_ref().unwrap();
        let names: Vec<&str> = list.items.iter().map(|i| i.0.as_str()).collect();
        assert_eq!(names, ["build", "dev", "predev", "gone"]);
        assert!(list.items[2].1.starts_with("hook"));
        // build chosen, gone unchosen.
        press(&mut f, KeyCode::Char(' '));
        for _ in 0..3 {
            press(&mut f, KeyCode::Char('j'));
        }
        press(&mut f, KeyCode::Char(' '));
        press(&mut f, KeyCode::Enter);
        assert!(f.checklist.is_none());
        // Typing doesn't change it; Backspace empties it.
        typed(&mut f, "zz");
        assert_eq!(f.fields[2].input.value(), "build");
        assert_eq!(package_names("dev, build ,"), ["dev", "build"]);
        press(&mut f, KeyCode::Backspace);
        assert_eq!(f.fields[2].input.value(), "");
    }
}
