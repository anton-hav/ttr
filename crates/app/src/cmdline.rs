//! The command line: a floating window at the top, with completion of commands and arguments.

use ratatui::{
    Frame,
    crossterm::event::{KeyCode, KeyEvent, KeyModifiers},
    layout::Rect,
    style::{Color, Style, Stylize},
    text::{Line, Span},
    widgets::{Block, Clear, Paragraph},
};
use ttr_ui::{TextInput, fit, fuzzy_rank};

use crate::keymap::{Arg, COMMANDS, Command, find_command};

const WIDTH: u16 = 72;
const VISIBLE_ROWS: usize = 10;
/// How far the name column goes in the list, of the inner width.
const NAME_WIDTH: usize = 26;

/// What completion can offer besides commands.
#[derive(Debug, Default, Clone)]
pub struct Context {
    /// Every task as `collection/task`.
    pub tasks: Vec<String>,
    pub collections: Vec<String>,
    /// Every script of the scripts folder.
    pub scripts: Vec<String>,
    /// Commands that do nothing here and now, left out of the list.
    pub hidden: Vec<&'static str>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    pub label: String,
    /// What replaces the word typed; `None` for a hint, which only says something.
    pub insert: Option<String>,
    pub detail: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum CmdlineAction {
    None,
    Cancel,
    Run(String),
}

#[derive(Debug)]
pub struct Cmdline {
    input: TextInput,
    context: Context,
    /// Byte offset of the word the suggestions replace.
    start: usize,
    suggestions: Vec<Suggestion>,
    /// Nothing until the user chooses: `Enter` then runs what is typed.
    selected: Option<usize>,
}

impl Cmdline {
    /// The command line with `text` already typed.
    pub fn with_text(context: Context, text: &str) -> Self {
        let mut cmdline = Self {
            input: TextInput::new(text),
            context,
            start: 0,
            suggestions: Vec::new(),
            selected: None,
        };
        cmdline.update();
        cmdline
    }

    fn update(&mut self) {
        let (start, suggestions) = suggest(self.input.value(), &self.context);
        self.start = start;
        self.suggestions = suggestions;
        self.selected = None;
    }

    pub fn paste(&mut self, text: &str) {
        self.input.insert_str(text);
        self.update();
    }

    pub fn on_key(&mut self, key: KeyEvent) -> CmdlineAction {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Esc => return CmdlineAction::Cancel,
            KeyCode::Enter => {
                self.accept();
                return CmdlineAction::Run(self.input.value().trim().to_owned());
            }
            KeyCode::Tab => {
                if self.selected.is_none() {
                    self.selected = (!self.suggestions.is_empty()).then_some(0);
                }
                self.accept();
            }
            KeyCode::Down => self.choose(1),
            KeyCode::Char('n' | 'j') if ctrl => self.choose(1),
            KeyCode::Up | KeyCode::BackTab => self.choose(-1),
            KeyCode::Char('p' | 'k') if ctrl => self.choose(-1),
            KeyCode::Backspace if self.input.is_empty() => return CmdlineAction::Cancel,
            _ => {
                if self.input.handle_key(key) {
                    self.update();
                }
            }
        }
        CmdlineAction::None
    }

    /// Moves the choice around the list.
    fn choose(&mut self, step: isize) {
        let len = self.suggestions.len() as isize;
        if len == 0 {
            return;
        }
        self.selected = Some(match self.selected {
            None if step > 0 => 0,
            None => (len - 1) as usize,
            Some(i) => (i as isize + step).rem_euclid(len) as usize,
        });
    }

    /// Puts the chosen suggestion into the text, and goes on with what comes after it.
    fn accept(&mut self) {
        let Some(chosen) = self.selected.and_then(|i| self.suggestions.get(i)) else {
            return;
        };
        let Some(insert) = &chosen.insert else {
            return;
        };
        let text = format!("{}{insert}", &self.input.value()[..self.start]);
        self.input.set(text);
        self.update();
    }

    pub fn render(&self, frame: &mut Frame) {
        let screen = frame.area();
        let width = WIDTH.min(screen.width);
        let x = screen.x + (screen.width - width) / 2;
        let area = Rect { x, y: screen.y + 1, width, height: 3 }.intersection(screen);
        frame.render_widget(Clear, area);
        let block = Block::bordered().title(" Cmdline ").border_style(Style::new().fg(Color::Cyan));
        let inner = block.inner(area);
        frame.render_widget(block, area);
        if inner.width < 2 || inner.height == 0 {
            return;
        }
        frame.render_widget(Paragraph::new(":".cyan()), Rect { width: 1, ..inner });
        let input = Rect { x: inner.x + 1, width: inner.width - 1, ..inner };
        self.input.render(frame, input, None, "", true);
        self.render_list(frame, area);
    }

    /// The suggestions right below the input.
    fn render_list(&self, frame: &mut Frame, above: Rect) {
        if self.suggestions.is_empty() {
            return;
        }
        let rows = self.suggestions.len().min(VISIBLE_ROWS);
        let height = u16::try_from(rows).unwrap_or(0) + 2;
        let area = Rect { y: above.bottom(), height, ..above }.intersection(frame.area());
        frame.render_widget(Clear, area);
        let block = Block::bordered().border_style(Style::new().fg(Color::DarkGray));
        let inner = block.inner(area);
        frame.render_widget(block, area);
        let width = usize::from(inner.width);
        let name_width = NAME_WIDTH.min(width);
        let first = (self.selected.unwrap_or(0) + 1).saturating_sub(usize::from(inner.height));
        let lines: Vec<Line> = self
            .suggestions
            .iter()
            .enumerate()
            .skip(first)
            .take(usize::from(inner.height))
            .map(|(i, item)| {
                let name = fit(&item.label, name_width, false);
                let rest = width.saturating_sub(name_width + 1);
                let detail = fit(&item.detail, rest, false);
                if self.selected == Some(i) {
                    Line::from(format!("{name} {detail}").black().on_cyan())
                } else if item.insert.is_none() {
                    Line::from(format!("{name} {detail}").dark_gray())
                } else {
                    Line::from(vec![Span::raw(name), Span::raw(" "), detail.dark_gray()])
                }
            })
            .collect();
        frame.render_widget(Paragraph::new(lines), inner);
    }
}

/// Where the word being typed starts, and what could go there.
pub fn suggest(text: &str, context: &Context) -> (usize, Vec<Suggestion>) {
    let Some(end_of_name) = text.find(char::is_whitespace) else {
        return (0, command_suggestions(text, &context.hidden));
    };
    let Some(command) = find_command(&text[..end_of_name]) else {
        return (text.len(), Vec::new());
    };
    let rest = &text[end_of_name..];
    let word_start = text.rfind(char::is_whitespace).map_or(0, |i| i + 1);
    let done = rest.split_whitespace().count() - usize::from(!text.ends_with(char::is_whitespace));
    // A task's or collection's name takes the rest of the line, however many words it has.
    let rest_of_line = command
        .args
        .first()
        .filter(|arg| matches!(arg, Arg::Task | Arg::Collection | Arg::File | Arg::Script));
    let Some(arg) = rest_of_line.or(command.args.get(done)) else {
        return (text.len(), Vec::new());
    };
    let start_of_rest = end_of_name + rest.len() - rest.trim_start().len();
    match arg {
        Arg::Task => (start_of_rest, ranked(&context.tasks, rest.trim_start(), "task")),
        Arg::Collection => {
            (start_of_rest, ranked(&context.collections, rest.trim_start(), "collection"))
        }
        Arg::File => file_suggestions(start_of_rest, rest.trim_start()),
        Arg::Script => (start_of_rest, ranked(&context.scripts, rest.trim_start(), "script")),
        Arg::Word(words) => {
            let words: Vec<String> = words.iter().map(|w| (*w).to_owned()).collect();
            (word_start, ranked(&words, &text[word_start..], ""))
        }
        Arg::Hint(hint) => {
            if !rest.trim().is_empty() {
                return (text.len(), Vec::new());
            }
            let item =
                Suggestion { label: (*hint).to_owned(), insert: None, detail: String::new() };
            (text.len(), vec![item])
        }
    }
}

fn ranked(items: &[String], typed: &str, detail: &str) -> Vec<Suggestion> {
    fuzzy_rank(typed, items, true)
        .into_iter()
        .map(|i| Suggestion {
            label: items[i].clone(),
            insert: Some(items[i].clone()),
            detail: detail.to_owned(),
        })
        .collect()
}

/// A command matches by its name or its aliases; an alias typed in full comes first, then what
/// starts with the text.
fn command_suggestions(typed: &str, hidden: &[&str]) -> Vec<Suggestion> {
    let shown: Vec<&Command> = COMMANDS.iter().filter(|c| !hidden.contains(&c.name)).collect();
    let targets: Vec<String> = shown
        .iter()
        .map(|c| {
            let mut names = vec![c.name];
            names.extend(c.aliases);
            names.join(" ")
        })
        .collect();
    let mut found: Vec<&Command> =
        fuzzy_rank(typed, &targets, false).into_iter().map(|i| shown[i]).collect();
    let rank = |c: &Command| {
        let names = || std::iter::once(c.name).chain(c.aliases.iter().copied());
        if names().any(|n| n == typed) {
            0
        } else if names().any(|n| n.starts_with(typed)) {
            1
        } else {
            2
        }
    };
    found.sort_by_key(|c| rank(c));
    found
        .into_iter()
        .map(|c| {
            let space = if c.args.is_empty() { "" } else { " " };
            Suggestion {
                label: c.name.to_owned(),
                insert: Some(format!("{}{space}", c.name)),
                detail: c.help.to_owned(),
            }
        })
        .collect()
}

/// The folders starting with what is typed, which goes on to the end of the line.
fn file_suggestions(start: usize, typed: &str) -> (usize, Vec<Suggestion>) {
    let (folder, name) = match typed.rfind(['/', std::path::MAIN_SEPARATOR]) {
        Some(i) => typed.split_at(i + 1),
        None => ("", typed),
    };
    let expanded = crate::expand_home(if folder.is_empty() { "." } else { folder });
    let Ok(entries) = std::fs::read_dir(expanded) else {
        return (start, Vec::new());
    };
    let mut names: Vec<String> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.path().is_dir())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|entry| {
            entry.starts_with(name) && (name.starts_with('.') || !entry.starts_with('.'))
        })
        .collect();
    names.sort();
    let items = names
        .into_iter()
        .map(|entry| Suggestion {
            label: format!("{entry}/"),
            insert: Some(format!("{folder}{entry}/")),
            detail: String::new(),
        })
        .collect();
    (start, items)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn context() -> Context {
        Context {
            tasks: vec!["web/dev server".into(), "web/build".into(), "api/run".into()],
            collections: vec!["web".into(), "api".into()],
            scripts: vec!["web/dev.sh".into(), "common/setup.sh".into()],
            hidden: Vec::new(),
        }
    }

    fn labels(text: &str) -> Vec<String> {
        suggest(text, &context()).1.into_iter().map(|s| s.label).collect()
    }

    fn press(cmdline: &mut Cmdline, code: KeyCode) -> CmdlineAction {
        cmdline.on_key(KeyEvent::new(code, KeyModifiers::NONE))
    }

    fn typed(cmdline: &mut Cmdline, text: &str) {
        for c in text.chars() {
            press(cmdline, KeyCode::Char(c));
        }
    }

    #[test]
    fn lists_every_command_at_first() {
        assert_eq!(labels("").len(), COMMANDS.len());
    }

    #[test]
    fn matches_names_and_aliases() {
        assert_eq!(labels("q")[0], "quit");
        assert_eq!(labels("ra")[0], "runall");
        assert_eq!(labels("rs")[0], "restart");
        assert_eq!(labels("zzzz"), Vec::<String>::new());
    }

    #[test]
    fn tasks_and_collections_take_the_rest_of_the_line() {
        assert_eq!(labels("run "), ["web/dev server", "web/build", "api/run"]);
        assert_eq!(labels("run web/dev s"), ["web/dev server"]);
        assert_eq!(labels("runall a"), ["api"]);
        assert_eq!(suggest("stop  we", &context()).0, "stop  ".len());
        let mut cmdline = Cmdline::with_text(context(), "");
        typed(&mut cmdline, "run wbuild");
        press(&mut cmdline, KeyCode::Tab);
        assert_eq!(cmdline.input.value(), "run web/build");
    }

    #[test]
    fn a_hint_says_but_inserts_nothing() {
        let (_, items) = suggest("width ", &context());
        assert_eq!(items[0].insert, None);
        assert!(labels("width 40").is_empty());
        let mut cmdline = Cmdline::with_text(context(), "width ");
        press(&mut cmdline, KeyCode::Tab);
        assert_eq!(cmdline.input.value(), "width ");
    }

    #[test]
    fn completes_folders() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("data")).unwrap();
        std::fs::write(dir.path().join("dat.txt"), "").unwrap();
        let typed = format!("datadir {}/da", dir.path().display());
        let (start, items) = suggest(&typed, &context());
        assert_eq!(start, "datadir ".len());
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].insert, Some(format!("{}/data/", dir.path().display())));
    }

    #[test]
    fn completes_scripts() {
        assert_eq!(labels("edit setup"), ["common/setup.sh"]);
        assert_eq!(labels("add w"), ["web/dev.sh"]);
    }

    #[test]
    fn leaves_out_what_does_nothing_here() {
        let context = Context { hidden: vec!["stopall", "run"], ..context() };
        let found: Vec<String> = suggest("", &context).1.into_iter().map(|s| s.label).collect();
        assert_eq!(found.len(), COMMANDS.len() - 2);
        assert!(!found.contains(&"run".to_owned()));
    }

    #[test]
    fn completes_help_topics() {
        assert_eq!(labels("help incl"), ["include"]);
    }

    #[test]
    fn enter_runs_what_is_typed_unless_something_was_chosen() {
        let mut cmdline = Cmdline::with_text(context(), "");
        typed(&mut cmdline, "q");
        assert_eq!(press(&mut cmdline, KeyCode::Enter), CmdlineAction::Run("q".into()));
        let mut cmdline = Cmdline::with_text(context(), "");
        typed(&mut cmdline, "stopa");
        press(&mut cmdline, KeyCode::Down);
        assert_eq!(press(&mut cmdline, KeyCode::Enter), CmdlineAction::Run("stopall".into()));
    }

    #[test]
    fn the_choice_goes_around_the_list() {
        let mut cmdline = Cmdline::with_text(context(), "runall ");
        press(&mut cmdline, KeyCode::Up);
        assert_eq!(cmdline.selected, Some(1));
        press(&mut cmdline, KeyCode::Down);
        assert_eq!(cmdline.selected, Some(0));
        cmdline.on_key(KeyEvent::new(KeyCode::Char('k'), KeyModifiers::CONTROL));
        assert_eq!(cmdline.selected, Some(1));
    }

    #[test]
    fn leaves_when_asked() {
        let mut cmdline = Cmdline::with_text(context(), "");
        assert_eq!(press(&mut cmdline, KeyCode::Backspace), CmdlineAction::Cancel);
        typed(&mut cmdline, "x");
        assert_eq!(press(&mut cmdline, KeyCode::Esc), CmdlineAction::Cancel);
    }
}
