//! The application: the tasks and files windows on the left, the editor and the output on the
//! right, and what keys and commands do.

use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, HashMap},
    io::Stdout,
    path::PathBuf,
    sync::{Arc, mpsc},
    time::{Duration, Instant, SystemTime},
};

use ratatui::{
    Frame, Terminal,
    backend::CrosstermBackend,
    crossterm::event::{
        Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent,
        MouseEventKind,
    },
    layout::{Constraint, Layout, Position, Rect},
    style::{Color, Modifier, Style, Stylize},
    text::{Line, Span},
    widgets::{Block, Clear, Paragraph},
};
use ttr_core::{
    CollectionDef, Collections, Exit, ItemDef, Output, Place, RunEvent, ScriptDir, Settings, Spec,
    collections::{effective, env_line},
    name_problem, resolve_dir, runner, scripts,
    taskfile::{self, Dialect, MARK, Marker},
};
use ttr_ui::{
    Decorations, Editor, EditorMode, Picker, PickerAction, PopupRow, Request, TextInput, fit,
    render_popup, text_width,
};

use crate::{
    cmdline::{Cmdline, CmdlineAction, Context as CmdlineContext},
    complete::{Found, Sources, complete, path_commands},
    env::{EnvAction, EnvEditor, Inherited},
    files::Files,
    form::{Field, Form, FormAction, Kind, package_names},
    help::{HelpAction, HelpWindow},
    help_text::TOPIC_NAMES,
    keymap::{Binding, COMMANDS, Target, WINDOW_KEYS, group_at},
    layout::{Change, Divider, MIN, MIN_LEFT, Sizes},
    model::{Collection, Key, Model, Part, PartStatus, Row, Status, Task},
    powershell::Catalog,
    terminal::Calm,
    view::{self, Marks, Selection, SelectionKind, Shape},
};

const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
/// Where the window sizes are kept, in the data directory.
const LAYOUT_FILE: &str = "layout.toml";
/// Events handled before the screen is drawn again, so a flood of output can't freeze it.
const EVENTS_PER_FRAME: usize = 2000;
/// How often the files are read again, for changes made outside of ttr.
const RESCAN: Duration = Duration::from_secs(2);
/// The editor saves this long after the typing stops.
const AUTOSAVE: Duration = Duration::from_secs(1);

/// Everything the main loop reacts to.
pub enum AppEvent {
    Terminal(Event),
    Run(RunEvent),
    Tick,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pane {
    Tasks,
    Files,
    Editor,
    Output,
}

enum Mode {
    Normal,
    /// After the leader key (Space): the keys pressed since, inside `keymap::LEADER`.
    Leader(Vec<char>),
    /// After `Ctrl+w`: window keys, with a count typed so far.
    Window(Option<u16>),
    Command(Cmdline),
    Form(Form, FormFor),
    Prompt(PromptFor, TextInput),
    Confirm(ConfirmFor),
    Picker(Picker, PickFor),
    /// The variables of a collection or task, edited straight away.
    Env(EnvEditor, Key),
    Help(HelpWindow),
    Search(TextInput),
}

/// What a form edits.
#[derive(Debug, Clone)]
enum FormFor {
    NewCollection,
    Collection(String),
    /// A new item of this collection.
    NewItem(String),
    Item(String, String),
}

#[derive(Debug, Clone)]
enum PromptFor {
    /// A new script in this folder.
    NewScript(String),
    RenameScript(String),
    /// A copy of this script.
    DuplicateScript(String),
    Rename(Key),
}

#[derive(Debug, Clone)]
enum ConfirmFor {
    Delete(Key),
    DeleteScript(String),
    Quit,
    /// Editing a script that runs in other tasks: these.
    EditRunning(HeldEdit, Vec<String>),
}

/// What a picker chooses.
#[derive(Debug, Clone)]
enum PickFor {
    /// A task, by these full names.
    Task(Vec<String>),
    /// A script to open.
    Script(Vec<String>),
    /// The collection to add the script to.
    AddTo(String, Vec<String>),
}

struct Message {
    text: String,
    error: bool,
}

/// A tab of the editor: a script, and the task it was opened for, whose output shows under it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Tab {
    script: String,
    task: Option<Key>,
}

/// An edit held until the user says it may go on while the script runs elsewhere.
#[derive(Debug, Clone)]
enum HeldEdit {
    Key(KeyEvent),
    Paste(String),
}

/// The list offering scripts after `# include:`.
struct Completion {
    found: Found,
    selected: usize,
}

impl Completion {
    /// What shows after the cursor: the rest of the chosen item.
    fn ghost(&self) -> String {
        self.found.ghost(&self.found.items[self.selected])
    }

    fn chosen(&self) -> &str {
        &self.found.items[self.selected].value
    }
}

/// A script open in the editor.
struct Editing {
    script: String,
    editor: Editor,
    /// The editor's version when last saved.
    saved: u64,
    /// When the text last changed, for the autosave.
    changed: Option<Instant>,
    completion: Option<Completion>,
    /// The user said it may be edited while other tasks run it.
    edit_running: bool,
}

impl Editing {
    fn modified(&self) -> bool {
        self.editor.version() != self.saved
    }
}

/// Where things were drawn, for the mouse and for scrolling by pages.
#[derive(Default, Clone, Copy)]
struct Areas {
    /// Everything but the status line.
    main: Rect,
    /// The columns.
    left: Rect,
    right: Rect,
    tasks: Rect,
    files: Rect,
    editor: Rect,
    output: Rect,
    /// The first row shown in the tasks window.
    tasks_offset: usize,
}

pub struct App {
    model: Model,
    settings: Settings,
    place: Place,
    scripts: ScriptDir,
    files: Files,
    /// When the collections file was last read or written, to see changes made outside.
    collections_time: Option<SystemTime>,
    /// The folder ttr was started in: where tasks without a directory run.
    base: PathBuf,
    cursor: usize,
    focus: Pane,
    mode: Mode,
    message: Option<Message>,
    /// The script of the editor's tab in front.
    editing: Option<Editing>,
    /// The other tabs, saved when they went to the back.
    parked: Vec<Editing>,
    /// The tabs, in the order shown.
    tabs: Vec<Tab>,
    /// Which of them is in front, while the editor is open.
    active_tab: usize,
    /// The programs of `PATH`, for completion, read once.
    commands: Option<Vec<String>>,
    /// What PowerShell has, for completing `.ps1` scripts, made when first needed.
    powershell: Option<Catalog>,
    wrap: bool,
    zoom: bool,
    sizes: Sizes,
    /// The border the mouse drags.
    dragging: Option<Divider>,
    /// The text searched for in the output, lowercase.
    search: Option<String>,
    next_run: u64,
    notify: runner::Notify,
    /// Since when every task is being stopped to quit.
    quitting: Option<Instant>,
    quit: bool,
    started: Instant,
    last_scan: Instant,
    areas: Cell<Areas>,
    /// The output's rows at the last render: where they are, and the line and column each starts
    /// at, for the mouse.
    output_rows: RefCell<(Rect, Vec<(usize, usize)>)>,
    /// Where a mouse selection in the output started.
    mouse_anchor: Option<(usize, usize)>,
    /// What was copied last.
    copied: Option<String>,
}

fn modified_time(path: &std::path::Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

impl App {
    pub fn new(
        settings: Settings,
        place: Place,
        base: PathBuf,
        events: mpsc::Sender<AppEvent>,
        notice: Option<String>,
    ) -> Self {
        let notify: runner::Notify = Arc::new(move |event| {
            let _ = events.send(AppEvent::Run(event));
        });
        let mut app = Self {
            model: Model::default(),
            sizes: Sizes::load(&place.dir.join(LAYOUT_FILE), settings.tasks_width),
            dragging: None,
            settings,
            scripts: place.scripts(),
            place,
            files: Files::default(),
            collections_time: None,
            base,
            cursor: 0,
            focus: Pane::Tasks,
            mode: Mode::Normal,
            message: notice.map(|text| Message { text, error: false }),
            editing: None,
            parked: Vec::new(),
            tabs: Vec::new(),
            active_tab: 0,
            commands: None,
            powershell: None,
            wrap: false,
            zoom: false,
            search: None,
            next_run: 1,
            notify,
            quitting: None,
            quit: false,
            started: Instant::now(),
            last_scan: Instant::now(),
            areas: Cell::new(Areas::default()),
            output_rows: RefCell::new((Rect::default(), Vec::new())),
            mouse_anchor: None,
            copied: None,
        };
        app.load_collections();
        app.files.scan(&app.scripts);
        app
    }

    pub fn run(
        mut self,
        terminal: &mut Terminal<Calm<CrosstermBackend<Stdout>>>,
        events: mpsc::Receiver<AppEvent>,
    ) -> color_eyre::Result<()> {
        loop {
            terminal.draw(|frame| self.render(frame))?;
            let Ok(event) = events.recv() else {
                break;
            };
            self.on_event(event);
            for event in events.try_iter().take(EVENTS_PER_FRAME) {
                self.on_event(event);
            }
            if self.quit {
                break;
            }
        }
        self.save_editor();
        self.save_layout();
        // Whatever still runs goes with ttr.
        for (_, _, task) in self.model.tasks() {
            if let (true, Some(pid)) = (task.status.is_running(), task.pid) {
                runner::stop(pid, true);
            }
        }
        Ok(())
    }

    fn on_event(&mut self, event: AppEvent) {
        match event {
            AppEvent::Terminal(Event::Key(key)) if key.kind != KeyEventKind::Release => {
                self.on_key(key);
            }
            AppEvent::Terminal(Event::Paste(text)) => self.on_paste(&text),
            AppEvent::Terminal(Event::Mouse(mouse)) => self.on_mouse(mouse),
            AppEvent::Terminal(_) => {}
            AppEvent::Run(RunEvent::Output { run, text }) => {
                if let Some((c, t)) = self.model.find_run(run) {
                    let Task { output, parts, .. } = &mut self.model.collections[c].tasks[t];
                    output.push_with(&text, MARK, |line| on_marker(parts, line));
                }
            }
            AppEvent::Run(RunEvent::Exited { run, exit }) => self.on_exit(run, exit),
            AppEvent::Tick => self.on_tick(),
        }
    }

    fn on_tick(&mut self) {
        let timeout = Duration::from_secs(self.settings.stop_timeout_secs);
        for collection in &mut self.model.collections {
            for task in &mut collection.tasks {
                if let (Some(since), Some(pid)) = (task.stopping, task.pid)
                    && since.elapsed() >= timeout
                {
                    runner::stop(pid, true);
                    task.stopping = Some(Instant::now());
                }
            }
        }
        if self
            .editing
            .as_ref()
            .is_some_and(|e| e.changed.is_some_and(|at| at.elapsed() >= AUTOSAVE))
        {
            self.save_editor();
        }
        if self.last_scan.elapsed() >= RESCAN {
            self.rescan();
        }
        if self.powershell.as_ref().is_some_and(Catalog::changed) {
            self.update_completion();
        }
        if let Some(since) = self.quitting {
            let running = self.model.tasks().any(|(_, _, t)| t.status.is_running());
            // Past the timeout the kills have gone out; a moment more for them to land.
            if !running || since.elapsed() >= timeout + Duration::from_secs(1) {
                self.quit = true;
            }
        }
    }

    fn on_exit(&mut self, run: u64, exit: Exit) {
        let Some((c, t)) = self.model.find_run(run) else {
            return;
        };
        let name = self.model.full_name(c, t);
        let task = &mut self.model.collections[c].tasks[t];
        let took = match task.status {
            Status::Running { since } => since.elapsed(),
            _ => Duration::ZERO,
        };
        let stopped = task.stopping.is_some();
        task.status = if stopped {
            Status::Stopped { took }
        } else if exit.success() {
            Status::Done { took }
        } else {
            Status::Failed { exit: Some(exit), took }
        };
        for part in &mut task.parts {
            part.status = match part.status {
                PartStatus::Running { since } if stopped => {
                    PartStatus::Stopped { took: since.elapsed() }
                }
                PartStatus::Running { since } if exit.success() => {
                    PartStatus::Done { took: since.elapsed() }
                }
                PartStatus::Running { since } => {
                    let code = match exit {
                        Exit::Code(code) => Some(code),
                        _ => None,
                    };
                    PartStatus::Failed { code, took: since.elapsed() }
                }
                PartStatus::Waiting => PartStatus::Skipped,
                done => done,
            };
        }
        task.pid = None;
        task.stopping = None;
        let took = view::duration(took);
        let (note, message, error) = match task.status {
            Status::Stopped { .. } => (
                format!("\x1b[33m■ stopped after {took}\x1b[0m"),
                format!("■ {name} stopped"),
                false,
            ),
            Status::Done { .. } => (
                format!("\x1b[32m✓ {exit} after {took}\x1b[0m"),
                format!("✓ {name} done in {took}"),
                false,
            ),
            _ => (
                format!("\x1b[31m✗ {exit} after {took}\x1b[0m"),
                format!("✗ {name} failed: {exit} after {took}"),
                true,
            ),
        };
        task.output.note(&note);
        if std::mem::take(&mut task.restart) {
            self.start(c, t);
        } else if self.quitting.is_none() {
            self.message = Some(Message { text: message, error });
        }
    }

    // ---- collections ----

    fn load_collections(&mut self) {
        let file = self.place.collections_file();
        let defs = match Collections::load(&file) {
            Ok(defs) => defs,
            Err(e) => {
                self.error(e.to_string());
                Collections::default()
            }
        };
        self.collections_time = modified_time(&file);
        let at = self.selected().map(|row| self.model.key(row));
        let mut model = Model::load(defs, &self.scripts, self.settings.max_lines);
        model.read_packages(&self.base, self.settings.max_lines);
        model.adopt(std::mem::take(&mut self.model));
        self.model = model;
        match at.and_then(|key| self.model.row_of(&key)) {
            Some(row) => self.select_row(row),
            None => self.clamp_cursor(),
        }
    }

    fn save_collections(&mut self) {
        let file = self.place.collections_file();
        match self.model.defs().save(&file) {
            Ok(()) => self.collections_time = modified_time(&file),
            Err(e) => self.error(e.to_string()),
        }
    }

    /// Reads the files again: the collections if their file changed, the scripts always.
    fn rescan(&mut self) {
        self.last_scan = Instant::now();
        self.files.scan(&self.scripts);
        if modified_time(&self.place.collections_file()) != self.collections_time {
            self.load_collections();
        } else {
            self.model.read_scripts(&self.scripts);
            self.model.read_packages(&self.base, self.settings.max_lines);
        }
    }

    fn select(&mut self, key: &Key) {
        if let Some(row) = self.model.row_of(key) {
            self.select_row(row);
        }
    }

    fn select_row(&mut self, row: Row) {
        if let Row::Task(c, _) = row {
            self.model.collections[c].open = true;
        }
        if let Some(i) = self.model.rows().iter().position(|r| *r == row) {
            self.cursor = i;
        }
    }

    fn selected(&self) -> Option<Row> {
        self.model.rows().get(self.cursor).copied()
    }

    fn selected_key(&self) -> Option<Key> {
        self.selected().map(|row| self.model.key(row))
    }

    fn clamp_cursor(&mut self) {
        self.cursor = self.cursor.min(self.model.rows().len().saturating_sub(1));
    }

    fn move_cursor(&mut self, step: isize) {
        let last = self.model.rows().len().saturating_sub(1);
        self.cursor = self.cursor.saturating_add_signed(step).min(last);
    }

    /// The folder a collection's items are relative to.
    fn collection_dir(&self, def: &CollectionDef) -> PathBuf {
        resolve_dir(&def.dir, &self.base)
    }

    fn collection_form(&mut self, c: Option<usize>, name: &str) {
        let def = c
            .map(|c| self.model.collections[c].def.clone())
            .unwrap_or_else(|| CollectionDef { name: name.to_owned(), ..CollectionDef::default() });
        let fields = vec![
            Field::new("Name", &def.name, Kind::Text, "web"),
            Field::new(
                "Directory",
                &def.dir,
                Kind::Dir(self.base.clone()),
                "empty: the script's # dir:, else where ttr is started",
            ),
            Field::new(
                "Package",
                &def.package.join(", "),
                Kind::Package(self.base.clone()),
                "none: Enter chooses scripts of the package.json in the directory",
            ),
            Field::env("Env", def.env.clone(), Vec::new(), "collection"),
        ];
        let hint = vec![
            format!(
                "A relative directory is against where ttr was started: {}",
                self.base.display()
            ),
            "The items' directory and variables override these.".to_owned(),
            "The chosen package.json scripts are tasks too, run with npm, pnpm, yarn or bun."
                .to_owned(),
        ];
        let (title, purpose) = match c {
            Some(_) => (format!("Collection {}", def.name), FormFor::Collection(def.name.clone())),
            None => ("New collection".to_owned(), FormFor::NewCollection),
        };
        let form =
            Form::new(title, fields, hint).focus(usize::from(c.is_some() && !name.is_empty()));
        self.mode = Mode::Form(form, purpose);
    }

    fn item_form(&mut self, c: usize, t: Option<usize>, script: &str) {
        let collection = &self.model.collections[c];
        let def = match t {
            Some(t) => collection.tasks[t].def.clone(),
            None => ItemDef { script: script.to_owned(), ..ItemDef::default() },
        };
        let fields = vec![
            Field::new("Script", &def.script, Kind::Script(self.script_summaries()), "web/dev.sh"),
            Field::new("Name", &def.name, Kind::Text, "empty: the script's name"),
            Field::new(
                "Directory",
                &def.dir,
                Kind::Dir(self.collection_dir(&collection.def)),
                "empty: the collection's",
            ),
            Field::env("Env", def.env.clone(), self.inherited_env(c, &def.script), "item"),
        ];
        let dir = if collection.def.dir.is_empty() { "—" } else { &collection.def.dir };
        let env = match collection.def.env.len() {
            0 => "—".to_owned(),
            n => format!("{n} variables"),
        };
        let hint = vec![
            format!("From {}: directory {dir}, env {env}", collection.def.name),
            "An empty directory is the collection's; a relative one is against it.".to_owned(),
        ];
        let name = collection.def.name.clone();
        let (title, purpose, focus) = match t {
            Some(_) => (
                format!("Item {name}/{}", def.name()),
                FormFor::Item(name, def.name().to_owned()),
                2,
            ),
            None => {
                (format!("Add to {name}"), FormFor::NewItem(name), usize::from(!script.is_empty()))
            }
        };
        self.mode = Mode::Form(Form::new(title, fields, hint).focus(focus), purpose);
    }

    /// Takes a form's values. An error goes back with the field it is about.
    fn on_form_saved(
        &mut self,
        values: Vec<String>,
        env: BTreeMap<String, String>,
        purpose: &FormFor,
    ) -> Result<(), (usize, String)> {
        match purpose {
            FormFor::NewCollection | FormFor::Collection(_) => {
                let current = match purpose {
                    FormFor::Collection(name) => self.model.find_collection(name).ok(),
                    _ => None,
                };
                let name = values[0].clone();
                if name.is_empty() {
                    return Err((0, "a name is needed".into()));
                }
                if self
                    .model
                    .collections
                    .iter()
                    .enumerate()
                    .any(|(i, c)| Some(i) != current && c.def.name == name)
                {
                    return Err((0, format!("there is a collection {name} already")));
                }
                let package = values.get(2).map(|v| package_names(v)).unwrap_or_default();
                let def = CollectionDef {
                    name: name.clone(),
                    dir: values[1].clone(),
                    env,
                    package,
                    items: Vec::new(),
                };
                match current {
                    Some(c) => self.model.collections[c].def = def,
                    None => self.model.collections.push(Collection {
                        def,
                        tasks: Vec::new(),
                        open: true,
                    }),
                }
                self.model.read_packages(&self.base, self.settings.max_lines);
                self.save_collections();
                self.select(&Key::Collection(name));
            }
            FormFor::NewItem(collection) | FormFor::Item(collection, _) => {
                let c = self.model.find_collection(collection).map_err(|e| (0, e))?;
                let current = match purpose {
                    FormFor::Item(_, item) => self.model.find(collection, item).map(|(_, t)| t),
                    _ => None,
                };
                if values[0].is_empty() {
                    return Err((0, "a script is needed: Tab completes".into()));
                }
                let script =
                    scripts::checked(&self.scripts.resolve(&values[0])).map_err(|e| (0, e))?;
                let mut name = values[1].clone();
                if !name.is_empty()
                    && let Some(problem) = name_problem(&name)
                {
                    return Err((1, problem.into()));
                }
                if name == scripts::stem(&script) {
                    name.clear();
                }
                let def = ItemDef { script: script.clone(), name, dir: values[2].clone(), env };
                let tasks = &self.model.collections[c].tasks;
                if tasks.iter().enumerate().any(|(i, t)| {
                    Some(i) != current && t.package.is_none() && t.name() == def.name()
                }) {
                    return Err((
                        1,
                        format!("{collection} has a {} already: name this one", def.name()),
                    ));
                }
                if !self.scripts.exists(&script) {
                    self.scripts.write(&script, "").map_err(|e| (0, e))?;
                    self.files.scan(&self.scripts);
                    self.info(format!("made the script {script}: e edits it"));
                }
                let name = def.name().to_owned();
                let max_lines = self.settings.max_lines;
                let tasks = &mut self.model.collections[c].tasks;
                let t = match current {
                    Some(t) => {
                        tasks[t].def = def;
                        t
                    }
                    None => {
                        tasks.push(Task::new(def, max_lines));
                        tasks.len() - 1
                    }
                };
                tasks[t].read(&self.scripts);
                // Items before the package.json scripts.
                self.model.read_packages(&self.base, self.settings.max_lines);
                self.save_collections();
                self.select(&Key::Task(collection.clone(), name));
            }
        }
        Ok(())
    }

    /// The variables an item of collection `c` running `script` gets from the levels before it.
    fn inherited_env(&self, c: usize, script: &str) -> Vec<Inherited> {
        let text = self.scripts.read(script).unwrap_or_default();
        let script_env = taskfile::parse(&text).env.into_iter().map(|(name, value)| Inherited {
            name,
            value,
            from: "script",
        });
        let collection_env = self.model.collections[c].def.env.iter().map(|(name, value)| {
            Inherited { name: name.clone(), value: value.clone(), from: "collection" }
        });
        script_env.chain(collection_env).collect()
    }

    /// The variables window of what is under the cursor.
    fn vars(&mut self) {
        let Some(row) = self.subject() else {
            return self.error("nothing here: A adds a collection".into());
        };
        let key = self.model.key(row);
        let editor = match row {
            Row::Collection(c) => {
                let def = &self.model.collections[c].def;
                let title = format!("{} · variables", def.name);
                EnvEditor::new(title, "collection", def.env.clone(), Vec::new())
            }
            Row::Task(c, t) if self.is_package(c, t) => {
                return self.error(
                    "a package.json script has the collection's variables: v on the collection"
                        .into(),
                );
            }
            Row::Task(c, t) => {
                let def = self.model.collections[c].tasks[t].def.clone();
                let title = format!("{} · variables", self.model.full_name(c, t));
                EnvEditor::new(title, "item", def.env, self.inherited_env(c, &def.script))
            }
        };
        self.mode = Mode::Env(editor, key);
    }

    fn set_env(&mut self, key: &Key, env: BTreeMap<String, String>) {
        match self.model.row_of(key) {
            Some(Row::Collection(c)) => self.model.collections[c].def.env = env,
            Some(Row::Task(c, t)) => self.model.collections[c].tasks[t].def.env = env,
            None => return self.error("it is gone".into()),
        }
        self.save_collections();
    }

    /// What the parameters and variables act on: in the editor, the front tab's task; else the
    /// row under the cursor.
    fn subject(&self) -> Option<Row> {
        if self.focus == Pane::Editor {
            return self.tab_task().map(|(c, t)| Row::Task(c, t));
        }
        self.selected()
    }

    fn params(&mut self) {
        match self.subject() {
            Some(Row::Collection(c)) => self.collection_form(Some(c), ""),
            Some(Row::Task(c, t)) if self.is_package(c, t) => self.package_form(c),
            Some(Row::Task(c, t)) => self.item_form(c, Some(t), ""),
            None => self.error("nothing here: A adds a collection".into()),
        }
    }

    /// Whether a task runs a script of `package.json`, not an item of its collection.
    fn is_package(&self, c: usize, t: usize) -> bool {
        self.model.task(c, t).is_some_and(|task| task.package.is_some())
    }

    /// The collection's form, at its package.json scripts.
    fn package_form(&mut self, c: usize) {
        self.collection_form(Some(c), "");
        if let Mode::Form(form, purpose) = std::mem::replace(&mut self.mode, Mode::Normal) {
            self.mode = Mode::Form(form.focus(2), purpose);
        }
        self.info("a package.json script runs with the collection's parameters".into());
    }

    fn add_item(&mut self, script: &str) {
        match self.selected() {
            Some(row) => {
                let script =
                    if script.is_empty() { String::new() } else { self.scripts.resolve(script) };
                self.item_form(row.collection(), None, &script);
            }
            None => self.error("add a collection first: A".into()),
        }
    }

    fn start_rename(&mut self, name: &str) {
        if self.focus == Pane::Files {
            let Some(entry) = self.files.selected() else {
                return self.error("no script here".into());
            };
            let path = entry.path.clone();
            let current = entry.name().to_owned();
            if !name.is_empty() {
                return self.rename_script(&path, name);
            }
            let current = current.strip_suffix(".sh").unwrap_or(&current).to_owned();
            self.mode = Mode::Prompt(PromptFor::RenameScript(path), TextInput::new(current));
            return;
        }
        let Some(key) = self.selected_key() else {
            return self.error("nothing here to rename".into());
        };
        if !name.is_empty() {
            return self.rename(key, name);
        }
        let current = match &key {
            Key::Collection(name) | Key::Task(_, name) => name.clone(),
        };
        self.mode = Mode::Prompt(PromptFor::Rename(key), TextInput::new(current));
    }

    fn rename(&mut self, key: Key, to: &str) {
        let to = to.trim();
        match &key {
            Key::Collection(name) => {
                if to.is_empty() {
                    return self.error("a name is needed".into());
                }
                if self.model.find_collection(to).is_ok() {
                    return self.error(format!("there is a collection {to} already"));
                }
                let Ok(c) = self.model.find_collection(name) else {
                    return;
                };
                self.model.collections[c].def.name = to.to_owned();
                for tab in &mut self.tabs {
                    if let Some(Key::Task(collection, _)) = &mut tab.task
                        && collection == name
                    {
                        *collection = to.to_owned();
                    }
                }
                self.save_collections();
                self.select(&Key::Collection(to.to_owned()));
            }
            Key::Task(collection, name) => {
                if let Some(problem) = name_problem(to) {
                    return self.error(problem.into());
                }
                if self.model.find(collection, to).is_some() {
                    return self.error(format!("{collection} has a {to} already"));
                }
                let Some((c, t)) = self.model.find(collection, name) else {
                    return;
                };
                if self.is_package(c, t) {
                    return self.error("a package.json script goes by its name there".into());
                }
                let def = &mut self.model.collections[c].tasks[t].def;
                def.name =
                    if scripts::stem(&def.script) == to { String::new() } else { to.to_owned() };
                for tab in &mut self.tabs {
                    if tab.task == Some(key.clone()) {
                        tab.task = Some(Key::Task(collection.clone(), to.to_owned()));
                    }
                }
                self.save_collections();
                self.select(&Key::Task(collection.clone(), to.to_owned()));
            }
        }
    }

    fn delete(&mut self, key: Key) {
        // Its tabs stay, as tabs of the script.
        for tab in &mut self.tabs {
            let gone = match (&tab.task, &key) {
                (Some(task), Key::Task(..)) => *task == key,
                (Some(Key::Task(collection, _)), Key::Collection(name)) => collection == name,
                _ => false,
            };
            if gone {
                tab.task = None;
            }
        }
        match &key {
            Key::Task(collection, name) => {
                if let Some((c, t)) = self.model.find(collection, name) {
                    self.kill(c, t);
                    let task = self.model.collections[c].tasks.remove(t);
                    if let Some(script) = task.package {
                        self.model.collections[c].def.package.retain(|s| *s != script);
                    }
                }
                self.info(format!(
                    "{collection}/{name} is out of the collection; its script stays"
                ));
            }
            Key::Collection(name) => {
                if let Ok(c) = self.model.find_collection(name) {
                    for t in 0..self.model.collections[c].tasks.len() {
                        self.kill(c, t);
                    }
                    self.model.collections.remove(c);
                }
                self.info(format!("deleted the collection {name}; its scripts stay"));
            }
        }
        self.clamp_cursor();
        self.save_collections();
    }

    /// Moves the item or collection under the cursor down or up.
    fn move_row(&mut self, step: isize) {
        let Some(row) = self.selected() else {
            return;
        };
        let key = match row {
            Row::Collection(c) => {
                let to = c.saturating_add_signed(step);
                if to >= self.model.collections.len() || to == c {
                    return;
                }
                self.model.collections.swap(c, to);
                self.model.key(Row::Collection(to))
            }
            Row::Task(c, t) => {
                let to = t.saturating_add_signed(step);
                if self.is_package(c, t)
                    || self.model.task(c, to).is_some_and(|t| t.package.is_some())
                {
                    return self
                        .error("package.json scripts come after the items, in its order".into());
                }
                let tasks = &mut self.model.collections[c].tasks;
                if to >= tasks.len() || to == t {
                    return;
                }
                tasks.swap(t, to);
                self.model.key(Row::Task(c, to))
            }
        };
        self.select(&key);
        self.save_collections();
    }

    /// `y`, `:duplicate`: a copy of what is under the cursor. A task's copy goes after it, a
    /// collection's after it, with a number after the name; a script's asks for a name.
    fn duplicate(&mut self) {
        if self.focus == Pane::Files {
            let Some(entry) = self.files.selected().cloned() else {
                return self.error("no script here".into());
            };
            if entry.is_dir {
                return self.error("a folder can't be copied, only its scripts".into());
            }
            let name = format!("{} copy", scripts::stem(&entry.path));
            self.mode = Mode::Prompt(PromptFor::DuplicateScript(entry.path), TextInput::new(name));
            return;
        }
        let max_lines = self.settings.max_lines;
        let key = match self.selected() {
            Some(Row::Task(c, t)) if self.is_package(c, t) => {
                return self.error(
                    "a package.json script is chosen, not copied: e on the collection".into(),
                );
            }
            Some(Row::Task(c, t)) => {
                let collection = &self.model.collections[c];
                let def = collection.tasks[t].def.clone();
                let taken: Vec<&str> = collection.tasks.iter().map(Task::name).collect();
                let name = numbered(def.name(), &taken);
                let mut task = Task::new(ItemDef { name: name.clone(), ..def }, max_lines);
                task.read(&self.scripts);
                self.model.collections[c].tasks.insert(t + 1, task);
                Key::Task(self.model.collections[c].name().to_owned(), name)
            }
            Some(Row::Collection(c)) => {
                let taken: Vec<&str> = self.model.collections.iter().map(|c| c.name()).collect();
                let source = &self.model.collections[c];
                let name = numbered(source.name(), &taken);
                // Its package.json scripts come with its settings.
                let tasks = source
                    .tasks
                    .iter()
                    .filter(|task| task.package.is_none())
                    .map(|task| {
                        let mut copy = Task::new(task.def.clone(), max_lines);
                        copy.read(&self.scripts);
                        copy
                    })
                    .collect();
                let def = CollectionDef { name: name.clone(), ..source.def.clone() };
                self.model.collections.insert(c + 1, Collection { def, tasks, open: true });
                self.model.read_packages(&self.base, max_lines);
                Key::Collection(name)
            }
            None => return self.error("nothing here to copy".into()),
        };
        self.save_collections();
        self.select(&key);
        let name = match &key {
            Key::Task(collection, name) => format!("{collection}/{name}"),
            Key::Collection(name) => name.clone(),
        };
        self.info(format!("made a copy, {name}: e changes it, n renames it"));
    }

    /// A copy of a script as `name`, in the same folder, with the same extension unless given.
    fn duplicate_script(&mut self, path: &str, name: &str) {
        self.save_editor();
        let text = match self.scripts.read(path) {
            Ok(text) => text,
            Err(e) => return self.error(e),
        };
        let name = name.trim();
        if name.ends_with('/') {
            return self.error("a script's copy needs a script's name".into());
        }
        let extension = path.rsplit_once('.').map_or("", |(_, e)| e);
        let name = if name.contains('.') || extension.is_empty() {
            name.to_owned()
        } else {
            format!("{name}.{extension}")
        };
        let folder = path.rsplit_once('/').map_or("", |(folder, _)| folder);
        let copy = match self.scripts.create(folder, &name) {
            Ok(copy) => copy,
            Err(e) => return self.error(e),
        };
        if let Err(e) = self.scripts.write(&copy, &text) {
            return self.error(e);
        }
        self.files.scan(&self.scripts);
        self.files.select(&copy);
        self.info(format!("copied {path} to {copy}: c adds it to a collection"));
    }

    fn find(&mut self) {
        let names = self.model.task_names();
        if names.is_empty() {
            return self.error("no tasks yet".into());
        }
        self.mode = Mode::Picker(Picker::new("Find a task", names.clone()), PickFor::Task(names));
    }

    fn find_file(&mut self) {
        let files = self.scripts.files();
        if files.is_empty() {
            return self.error("no scripts yet: :new makes one".into());
        }
        self.mode =
            Mode::Picker(Picker::new("Open a script", files.clone()), PickFor::Script(files));
    }

    /// `:datadir`: where the files are, or moves them.
    fn datadir(&mut self, arg: &str) {
        if arg.is_empty() {
            let text = format!(
                "the files are in {} ({})",
                self.place.dir.display(),
                self.place.source.describe()
            );
            return self.info(text);
        }
        self.save_editor();
        match self.place.move_to(crate::absolute_path(arg)) {
            Ok(said) => {
                self.scripts = self.place.scripts();
                self.load_collections();
                self.files.scan(&self.scripts);
                let error = said.starts_with("not moved");
                self.message = Some(Message { text: said, error });
            }
            Err(e) => self.error(e),
        }
    }

    // ---- scripts ----

    fn new_script(&mut self, folder: &str, name: &str) {
        match self.scripts.create(folder, name) {
            Ok(path) => {
                self.files.scan(&self.scripts);
                self.files.select(&path);
                if scripts::is_script(&path) {
                    self.open_editor(&path);
                    self.info(format!("made {path}: c in the files adds it to a collection"));
                }
            }
            Err(e) => self.error(e),
        }
    }

    /// Renames a script or folder; the collections that run it and the scripts that include it
    /// follow.
    fn rename_script(&mut self, path: &str, to: &str) {
        self.save_editor();
        let new = match self.scripts.rename(path, to) {
            Ok(new) => new,
            Err(e) => return self.error(e),
        };
        let moved = |script: &mut String| {
            if *script == path || script.starts_with(&format!("{path}/")) {
                *script = format!("{new}{}", &script[path.len()..]);
            }
        };
        for editing in self.editing.iter_mut().chain(self.parked.iter_mut()) {
            moved(&mut editing.script);
        }
        self.tabs.iter_mut().for_each(|tab| moved(&mut tab.script));
        if self.model.script_renamed(path, &new) {
            self.save_collections();
        }
        let including = self.scripts.rename_includes(path, &new);
        for editing in self.editing.iter_mut().chain(self.parked.iter_mut()) {
            if including.contains(&editing.script)
                && let Ok(text) = self.scripts.read(&editing.script)
            {
                editing.editor.set_text(&text);
                editing.saved = editing.editor.version();
                editing.completion = None;
            }
        }
        self.files.scan(&self.scripts);
        self.files.select(&new);
        self.model.read_scripts(&self.scripts);
        match including.len() {
            0 => self.info(format!("renamed to {new}")),
            1 => {
                self.info(format!("renamed to {new}; {} includes it by the new name", including[0]))
            }
            n => self.info(format!("renamed to {new}; {n} scripts include it by the new name")),
        }
    }

    fn delete_script(&mut self, path: &str) {
        let inside = |script: &str| script == path || script.starts_with(&format!("{path}/"));
        let front = self.front_tab().cloned();
        self.tabs.retain(|t| !inside(&t.script));
        self.active_tab =
            front.and_then(|f| self.tabs.iter().position(|t| *t == f)).unwrap_or(self.active_tab);
        self.settle_tabs();
        match self.scripts.delete(path) {
            Ok(()) => {
                self.files.scan(&self.scripts);
                self.model.read_scripts(&self.scripts);
                self.info(format!("deleted {path}"));
            }
            Err(e) => self.error(e),
        }
    }

    fn ask_delete(&mut self) {
        if self.focus == Pane::Files {
            if let Some(entry) = self.files.selected() {
                self.mode = Mode::Confirm(ConfirmFor::DeleteScript(entry.path.clone()));
            }
        } else if let Some(key) = self.selected_key() {
            self.mode = Mode::Confirm(ConfirmFor::Delete(key));
        }
    }

    fn add_to_collection(&mut self) {
        let Some(entry) = self.files.selected().filter(|e| !e.is_dir) else {
            return self.error("choose a script".into());
        };
        let script = entry.path.clone();
        let names: Vec<String> =
            self.model.collections.iter().map(|c| c.def.name.clone()).collect();
        if names.is_empty() {
            return self.error("no collections yet: A in the tasks window adds one".into());
        }
        let picker = Picker::new(format!("Add {script} to"), names.clone());
        self.mode = Mode::Picker(picker, PickFor::AddTo(script, names));
    }

    // ---- the editor ----

    /// `:edit`: the script named, or the one under the cursor.
    fn edit(&mut self, arg: &str) {
        if !arg.is_empty() {
            let script = self.scripts.resolve(arg);
            if !self.scripts.exists(&script) {
                return self.error(format!("no script {script}: :new makes one"));
            }
            return self.open_editor(&script);
        }
        if self.focus == Pane::Files {
            return match self.files.selected() {
                Some(entry) if !entry.is_dir => {
                    let path = entry.path.clone();
                    self.open_editor(&path);
                }
                _ => self.error("choose a script".into()),
            };
        }
        match self.selected() {
            Some(Row::Task(c, t)) if self.is_package(c, t) => {
                let task = &self.model.collections[c].tasks[t];
                let dir = self.collection_dir(&self.model.collections[c].def);
                self.info(format!(
                    "{} in {}: package.json there has it",
                    task.text.trim(),
                    dir.display()
                ));
            }
            Some(Row::Task(c, t)) => {
                let script = self.model.collections[c].tasks[t].def.script.clone();
                if !self.scripts.exists(&script)
                    && let Err(e) = self.scripts.write(&script, "")
                {
                    return self.error(e);
                }
                let key = self.model.key(Row::Task(c, t));
                self.open_tab(&script, Some(key));
            }
            Some(Row::Collection(c)) => self.collection_form(Some(c), ""),
            None => self.error("no task here to edit".into()),
        }
    }

    /// A script's editor, read from its file.
    fn load_editor(&self, script: &str) -> Result<Editing, String> {
        let text = self.scripts.read(script)?;
        let mut editor = Editor::default();
        editor.set_text(&text);
        let saved = editor.version();
        let script = script.to_owned();
        Ok(Editing { script, editor, saved, changed: None, completion: None, edit_running: false })
    }

    /// A tab of the script: one that has it already, or a new one.
    fn open_editor(&mut self, script: &str) {
        match self.tabs.iter().position(|t| t.script == script) {
            Some(i) => self.activate_tab(i),
            None => self.open_tab(script, None),
        }
    }

    /// The tab of the script for this task, or for no task; a new one after the front one if
    /// there is none. Tabs of one script share its text.
    fn open_tab(&mut self, script: &str, task: Option<Key>) {
        let tab = Tab { script: script.to_owned(), task };
        if let Some(i) = self.tabs.iter().position(|t| *t == tab) {
            return self.activate_tab(i);
        }
        let loaded = self.editing.iter().chain(&self.parked).any(|e| e.script == script);
        if !loaded && let Err(e) = self.scripts.read(script) {
            return self.error(e);
        }
        let at = if self.editing.is_some() { self.active_tab + 1 } else { self.tabs.len() };
        self.tabs.insert(at.min(self.tabs.len()), tab);
        self.activate_tab(at.min(self.tabs.len() - 1));
    }

    /// Brings a tab to the front, with its script's editor.
    fn activate_tab(&mut self, i: usize) {
        let Some(script) = self.tabs.get(i).map(|t| t.script.clone()) else {
            return;
        };
        if !self.editing.as_ref().is_some_and(|e| e.script == script) {
            self.save_editor();
            let editor = match self.parked.iter().position(|e| e.script == script) {
                Some(p) => self.parked.remove(p),
                None => match self.load_editor(&script) {
                    Ok(editor) => editor,
                    Err(e) => return self.error(e),
                },
            };
            if let Some(front) = self.editing.replace(editor) {
                // An editor no tab shows any more goes.
                if self.tabs.iter().any(|t| t.script == front.script) {
                    self.parked.push(front);
                }
            }
        }
        self.active_tab = i;
        self.focus = Pane::Editor;
        self.zoom = false;
    }

    /// The tab in front, if the editor is open.
    fn front_tab(&self) -> Option<&Tab> {
        self.editing.as_ref().and(self.tabs.get(self.active_tab))
    }

    /// The task of the front tab, if it has one.
    fn tab_task(&self) -> Option<(usize, usize)> {
        match &self.front_tab()?.task {
            Some(Key::Task(collection, name)) => self.model.find(collection, name),
            _ => None,
        }
    }

    /// The tab `step` away from the front one, around the ends.
    fn switch_tab(&mut self, step: isize) {
        if self.editing.is_none() {
            return self.error("the editor isn't open".into());
        }
        if self.tabs.len() < 2 {
            return self
                .info("only one tab: Enter on a task or gf on an # include: opens more".into());
        }
        let next = (self.active_tab as isize + step).rem_euclid(self.tabs.len() as isize);
        self.activate_tab(next as usize);
    }

    /// After tabs went: the editors match the tabs left, and one of them is in front.
    fn settle_tabs(&mut self) {
        self.parked.retain(|e| self.tabs.iter().any(|t| t.script == e.script));
        if self.editing.as_ref().is_some_and(|e| !self.tabs.iter().any(|t| t.script == e.script)) {
            self.editing = None;
        }
        if self.tabs.is_empty() {
            self.editing = None;
            self.parked.clear();
            if self.focus == Pane::Editor {
                self.focus = Pane::Tasks;
            }
            return;
        }
        let at = self.active_tab.min(self.tabs.len() - 1);
        let focus = self.focus;
        self.activate_tab(at);
        self.focus = focus;
    }

    /// Whether an edit has to wait for a yes, as other tasks run the script; if so, asks.
    fn hold_edit(&mut self, edit: HeldEdit) -> bool {
        let Some(editing) = &self.editing else {
            return false;
        };
        let typing = editing.editor.mode() == EditorMode::Insert || editing.editor.captures_keys();
        let changes = match &edit {
            HeldEdit::Paste(_) => true,
            HeldEdit::Key(key) => !typing && edits(key),
        };
        if !changes {
            return false;
        }
        let others = self.running_elsewhere();
        let Some(editing) = &mut self.editing else {
            return false;
        };
        if others.is_empty() {
            // Asked again the next time something runs it.
            editing.edit_running = false;
            return false;
        }
        if editing.edit_running {
            return false;
        }
        self.mode = Mode::Confirm(ConfirmFor::EditRunning(edit, others));
        true
    }

    /// The tasks running the script in the editor, other than the front tab's.
    fn running_elsewhere(&self) -> Vec<String> {
        let Some(editing) = &self.editing else {
            return Vec::new();
        };
        let own = self.tab_task();
        self.model
            .users_of(&editing.script)
            .into_iter()
            .filter(|found| Some(*found) != own)
            .filter(|&(c, t)| self.model.collections[c].tasks[t].status.is_running())
            .map(|(c, t)| self.model.full_name(c, t))
            .collect()
    }

    /// `gf`: opens the script of the `# include:` line under the cursor in a tab.
    fn goto_include(&mut self) {
        let Some(editing) = &self.editing else {
            return self.error("the editor isn't open".into());
        };
        let line = editing.editor.current_line();
        let Some(path) = taskfile::include_path(&line) else {
            return self.error("gf opens the script of an # include: line".into());
        };
        let script = taskfile::include_target(path, &editing.script);
        if !self.scripts.exists(&script) {
            return self.error(format!("no script {script}: :new {path} makes it"));
        }
        self.open_editor(&script);
    }

    /// Writes the editor's text if it changed since the last save.
    fn save_editor(&mut self) {
        let Some(editing) = &mut self.editing else {
            return;
        };
        editing.changed = None;
        if !editing.modified() {
            return;
        }
        let text = editing.editor.text();
        match self.scripts.write(&editing.script, &text) {
            Ok(()) => {
                editing.saved = editing.editor.version();
                self.model.read_scripts(&self.scripts);
            }
            Err(e) => self.error(e),
        }
    }

    /// `Space s v`: selects the block of lines under the editor's cursor, between empty lines.
    fn select_block(&mut self) {
        let Some(editing) = &mut self.editing else {
            return self.error("the editor isn't open: Enter on a task opens its script".into());
        };
        let text = editing.editor.text();
        match block_at(&text, editing.editor.cursor_byte()) {
            Some((start, end)) => {
                editing.editor.select_bytes(start, end);
                editing.completion = None;
                self.focus = Pane::Editor;
            }
            None => self.error("no block here: the cursor is on an empty line".into()),
        }
    }

    /// `:saveas path`: the selection, or the block under the cursor, becomes a new script.
    fn save_as(&mut self, path: &str, overwrite: bool) {
        let Some(editing) = &self.editing else {
            return self.error("the editor isn't open: Enter on a task opens its script".into());
        };
        if path.is_empty() {
            return self.error("name the new script: :saveas path".into());
        }
        let kind = scripts::Shell::of(&editing.script);
        let script = match scripts::checked(&scripts::with_extension_of(path, kind)) {
            Ok(script) => script,
            Err(e) => return self.error(e),
        };
        if script == editing.script {
            return self.error("that is the script in the editor: :write saves it".into());
        }
        if self.scripts.exists(&script) && !overwrite {
            return self.error(format!("{script} exists: :saveas! replaces it"));
        }
        let text = editing.editor.text();
        let range = editing
            .editor
            .selection_bytes()
            .or_else(|| block_at(&text, editing.editor.cursor_byte()));
        let Some((start, end)) = range else {
            return self
                .error("nothing to save: select some lines, or put the cursor in a block".into());
        };
        let mut saved = text[start..end].to_owned();
        if !saved.ends_with('\n') {
            saved.push('\n');
        }
        if let Err(e) = self.scripts.write(&script, &saved) {
            return self.error(e);
        }
        if let Some(editing) = &mut self.editing {
            editing.editor.leave_visual();
        }
        self.files.scan(&self.scripts);
        self.files.select(&script);
        let lines = saved.lines().count();
        self.info(format!(
            "{lines} lines saved as {script}: c in the files adds it to a collection"
        ));
    }

    /// `:revert`: the script as it was opened, every change taken back; redo brings them again.
    fn revert(&mut self) {
        let Some(editing) = &mut self.editing else {
            return self.error("the editor isn't open".into());
        };
        if editing.editor.undo_all() {
            editing.changed = Some(Instant::now());
            editing.completion = None;
            self.focus = Pane::Editor;
            self.info("back to the script as it was opened; Ctrl+y redoes".into());
        } else {
            self.info("no changes to take back".into());
        }
    }

    fn close_editor(&mut self) {
        if self.editing.is_none() {
            return self.error("the editor isn't open".into());
        }
        self.save_editor();
        self.drop_editor();
    }

    /// Closes the front tab; the next one comes to the front.
    fn drop_editor(&mut self) {
        if self.editing.is_none() || self.tabs.is_empty() {
            return;
        }
        self.tabs.remove(self.active_tab.min(self.tabs.len() - 1));
        self.settle_tabs();
    }

    /// Puts the chosen completion in place of the word typed, and looks for more after it.
    fn accept_completion(&mut self) {
        let Some(editing) = &mut self.editing else {
            return;
        };
        let Some(completion) = editing.completion.take() else {
            return;
        };
        let item = completion.chosen().to_owned();
        let cursor = editing.editor.cursor_byte();
        editing.editor.replace_range(completion.found.start, cursor, &item);
        editing.changed = Some(Instant::now());
        self.update_completion();
    }

    /// Every script with what it does in a line, for completion.
    fn script_summaries(&self) -> Vec<(String, String)> {
        self.scripts
            .files()
            .into_iter()
            .map(|path| {
                let does =
                    self.scripts.read(&path).map(|t| taskfile::summary(&t)).unwrap_or_default();
                (path, does)
            })
            .collect()
    }

    /// What could go at the cursor in insert mode, from the line around it.
    fn update_completion(&mut self) {
        let Some(editing) = &self.editing else {
            return;
        };
        if editing.editor.mode() != EditorMode::Insert {
            if let Some(editing) = &mut self.editing {
                editing.completion = None;
            }
            return;
        }
        let script = editing.script.clone();
        let text = editing.editor.text();
        let cursor = editing.editor.cursor_byte();
        let commands = self.commands.get_or_insert_with(path_commands).clone();
        let shell = scripts::Shell::of(&script);
        let scripts: Vec<(String, String)> = self
            .script_summaries()
            .into_iter()
            .filter(|(f, _)| *f != script && scripts::Shell::of(f) == shell)
            .collect();
        if shell == scripts::Shell::PowerShell && self.powershell.is_none() {
            self.powershell = Some(Catalog::new(self.settings.powershell()));
        }
        let parts = taskfile::parts(&self.scripts, &script).unwrap_or_default();
        let included: Vec<(String, String)> = parts
            .iter()
            .filter(|p| p.script != script)
            .map(|p| (p.script.clone(), p.text.clone()))
            .collect();
        // Where it runs: as the first task running it does, else as the script says.
        let header = taskfile::parse(&text);
        let users = self.model.users_of(&script);
        let dir = match users.first() {
            Some(&(c, t)) => {
                let collection = &self.model.collections[c];
                effective(&header, &collection.def, &collection.tasks[t].def, &self.base).0
            }
            None => resolve_dir(&header.dir, &self.base),
        };
        let mut vars: Vec<(String, String)> = Vec::new();
        for (c, t) in users {
            let collection = &self.model.collections[c];
            let item = &collection.tasks[t];
            let full = self.model.full_name(c, t);
            vars.extend(item.def.env.iter().map(|(n, v)| (n.clone(), format!("{v} · {full}"))));
            let name = collection.name();
            vars.extend(
                collection.def.env.iter().map(|(n, v)| (n.clone(), format!("{v} · {name}"))),
            );
        }
        vars.extend(std::env::vars().map(|(n, v)| (n, format!("{v} · environment"))));
        let sources = Sources {
            scripts: &scripts,
            commands: &commands,
            base: &self.base,
            dir: &dir,
            vars: &vars,
            included: &included,
            shell,
            powershell: self.powershell.as_ref(),
        };
        let found = complete(&text, cursor, &sources);
        if let Some(editing) = &mut self.editing {
            editing.completion = found.map(|found| Completion { found, selected: 0 });
        }
    }

    /// Keys in the editor: vim's, except the few that reach the app outside of insert mode, and
    /// those of the include list while it shows.
    fn on_editor_key(&mut self, key: KeyEvent) {
        if self.hold_edit(HeldEdit::Key(key)) {
            return;
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let Some(editing) = &mut self.editing else {
            return;
        };
        if ctrl && key.code == KeyCode::Char('s') {
            return self.save_editor();
        }
        if let Some(completion) = &mut editing.completion {
            let len = completion.found.items.len();
            let text = editing.editor.text();
            let cursor = editing.editor.cursor_byte().min(text.len());
            let at_line_end = cursor == text.len() || text[cursor..].starts_with('\n');
            match key.code {
                KeyCode::Char('n' | 'j') if ctrl => {
                    return completion.selected = (completion.selected + 1) % len;
                }
                KeyCode::Char('p' | 'k') if ctrl => {
                    return completion.selected = (completion.selected + len - 1) % len;
                }
                KeyCode::Tab => return self.accept_completion(),
                // Enter takes it too, unless it is what is typed already: then a new line.
                KeyCode::Enter if completion.chosen() != completion.found.typed => {
                    return self.accept_completion();
                }
                KeyCode::Right if at_line_end => return self.accept_completion(),
                KeyCode::Esc => editing.completion = None,
                _ => {}
            }
        }
        let typing = editing.editor.mode() == EditorMode::Insert || editing.editor.captures_keys();
        if !typing {
            match key.code {
                KeyCode::Char(' ') => return self.mode = Mode::Leader(Vec::new()),
                KeyCode::Char(':') => return self.open_cmdline(""),
                KeyCode::F(1) => return self.mode = Mode::Help(HelpWindow::help(None)),
                KeyCode::Char('h') if ctrl => return self.focus = Pane::Tasks,
                KeyCode::Char('j' | 'l') if ctrl => return self.focus = Pane::Output,
                KeyCode::Tab => return self.focus = Pane::Output,
                KeyCode::Char('w') if ctrl => return self.mode = Mode::Window(None),
                KeyCode::Char('c') if ctrl => {
                    if let Ok(targets) = self.targets("") {
                        for (c, t) in targets {
                            self.stop(c, t);
                        }
                    }
                    return;
                }
                _ => {}
            }
        }
        let before = editing.editor.version();
        editing.editor.handle_key(key);
        if editing.editor.version() != before {
            editing.changed = Some(Instant::now());
        }
        match editing.editor.take_request() {
            Some(Request::GotoFile) => return self.goto_include(),
            Some(Request::NextTab) => return self.switch_tab(1),
            Some(Request::PreviousTab) => return self.switch_tab(-1),
            None => {}
        }
        self.update_completion();
    }

    // ---- running ----

    fn start(&mut self, c: usize, t: usize) {
        if self.model.task(c, t).is_none_or(|task| task.status.is_running()) {
            return;
        }
        self.save_editor();
        let full = self.model.full_name(c, t);
        let item_script = &self.model.collections[c].tasks[t].def.script;
        let (shell, dialect) = match scripts::Shell::of(item_script) {
            scripts::Shell::Sh => {
                let shell = self.settings.shell();
                let dialect = if ttr_core::is_cmd(&shell) { Dialect::Cmd } else { Dialect::Sh };
                (shell, dialect)
            }
            scripts::Shell::PowerShell => {
                let mut shell = self.settings.powershell();
                shell.push("-EncodedCommand".into());
                (shell, Dialect::PowerShell)
            }
        };
        let collection = self.model.collections[c].def.clone();
        let item = self.model.collections[c].tasks[t].def.clone();
        let package = self.model.collections[c].tasks[t].package.clone();
        let parts = match &package {
            Some(_) => {
                let text = self.model.collections[c].tasks[t].text.clone();
                Ok(vec![taskfile::Part { script: "package.json".into(), text }])
            }
            None => taskfile::parts(&self.scripts, &item.script),
        };
        let run = self.next_run;
        let force_color = self.settings.force_color;
        let notify = self.notify.clone();
        let base = self.base.clone();
        let task = &mut self.model.collections[c].tasks[t];
        task.output.clear();
        (task.top, task.cursor, task.selection, task.left) = (None, None, None, 0);
        task.restart = false;
        task.parts.clear();
        let parts = match parts {
            Ok(parts) => parts,
            Err(e) => {
                task.status = Status::Failed { exit: None, took: Duration::ZERO };
                task.output.note(&format!("\x1b[31m✗ can't start: {e}\x1b[0m"));
                return self.error(format!("{full} can't start: {e}"));
            }
        };
        let main = parts.last().expect("the script itself is a part");
        if package.is_none() {
            task.text = main.text.clone();
            task.missing = false;
        }
        let header = taskfile::parse(&main.text);
        let (dir, env) = effective(&header, &collection, &item, &base);
        let mut command = taskfile::shell_command(&parts, dialect);
        if dialect == Dialect::PowerShell {
            command = taskfile::encoded(&command);
        }
        if parts.len() > 1 && dialect != Dialect::Cmd {
            task.parts = parts
                .iter()
                .map(|p| Part { script: p.script.clone(), status: PartStatus::Waiting })
                .collect();
        }
        task.output.note(&format!("\x1b[2m$ {}\x1b[0m", taskfile::summary(&main.text)));
        let spec = Spec { shell: &shell, command: &command, dir: &dir, env: &env, force_color };
        match runner::spawn(run, spec, notify) {
            Ok(pid) => {
                self.next_run += 1;
                task.run = Some(run);
                task.pid = Some(pid);
                task.stopping = None;
                task.status = Status::Running { since: Instant::now() };
                task.ran_in = Some(dir.display().to_string());
            }
            Err(e) => {
                let e = if dialect == Dialect::PowerShell
                    && e.kind() == std::io::ErrorKind::NotFound
                {
                    format!(
                        "{} isn't installed: get PowerShell at https://aka.ms/powershell, or set \
                         powershell in config.toml",
                        shell[0]
                    )
                } else {
                    e.to_string()
                };
                task.run = None;
                task.parts.clear();
                task.status = Status::Failed { exit: None, took: Duration::ZERO };
                task.output.note(&format!("\x1b[31m✗ can't start: {e}\x1b[0m"));
                self.error(format!("{full} can't start: {e}"));
            }
        }
    }

    fn stop(&mut self, c: usize, t: usize) {
        let Some(task) = self.model.task_mut(c, t) else {
            return;
        };
        task.restart = false;
        let (true, Some(pid)) = (task.status.is_running(), task.pid) else {
            return;
        };
        // A second stop doesn't wait.
        runner::stop(pid, task.stopping.is_some());
        task.stopping.get_or_insert_with(Instant::now);
    }

    fn restart(&mut self, c: usize, t: usize) {
        let running = self.model.task(c, t).is_some_and(|task| task.status.is_running());
        if running {
            self.stop(c, t);
            if let Some(task) = self.model.task_mut(c, t) {
                task.restart = true;
            }
        } else {
            self.start(c, t);
        }
    }

    /// Ends a task that is going away, without waiting.
    fn kill(&mut self, c: usize, t: usize) {
        if let Some(task) = self.model.task(c, t)
            && let (true, Some(pid)) = (task.status.is_running(), task.pid)
        {
            runner::stop(pid, true);
        }
    }

    /// The tasks a command acts on: the one named; in the tasks window, the task under the
    /// cursor or all of its collection; in the editor, the task that runs the script; elsewhere,
    /// the task shown.
    fn targets(&self, arg: &str) -> Result<Vec<(usize, usize)>, String> {
        if !arg.is_empty() {
            return self.model.find_task(arg).map(|found| vec![found]);
        }
        match (self.focus, self.selected()) {
            (Pane::Tasks, Some(Row::Collection(c))) => Ok(self.collection_tasks(c)),
            (Pane::Editor, _) if self.tab_task().is_some() => {
                Ok(self.tab_task().into_iter().collect())
            }
            (Pane::Editor, selected) => {
                let script = &self.editing.as_ref().expect("the editor is open").script;
                if let Some(Row::Task(c, t)) = selected
                    && &self.model.collections[c].tasks[t].def.script == script
                {
                    return Ok(vec![(c, t)]);
                }
                match self.model.users_of(script)[..] {
                    [one] => Ok(vec![one]),
                    [] => Err(format!(
                        "no task runs {script}: c in the files adds it to a collection"
                    )),
                    _ => Err(format!("more than one task runs {script}: choose it in the tasks")),
                }
            }
            (_, Some(Row::Task(c, t))) => Ok(vec![(c, t)]),
            _ => Err("no task here: A adds a collection, a a script to it".into()),
        }
    }

    fn collection_tasks(&self, c: usize) -> Vec<(usize, usize)> {
        (0..self.model.collections[c].tasks.len()).map(|t| (c, t)).collect()
    }

    fn for_targets(&mut self, arg: &str, act: fn(&mut Self, usize, usize)) {
        match self.targets(arg) {
            Ok(targets) => {
                for (c, t) in targets {
                    act(self, c, t);
                }
            }
            Err(e) => self.error(e),
        }
    }

    fn stop_all(&mut self) {
        let running: Vec<(usize, usize)> = self
            .model
            .tasks()
            .filter(|(_, _, task)| task.status.is_running())
            .map(|(c, t, _)| (c, t))
            .collect();
        for (c, t) in running {
            self.stop(c, t);
        }
    }

    fn running_count(&self) -> usize {
        self.model.tasks().filter(|(_, _, t)| t.status.is_running()).count()
    }

    fn quit(&mut self, force: bool) {
        self.save_editor();
        let running = self.running_count();
        if running == 0 {
            self.quit = true;
        } else if force {
            self.stop_all();
            self.quitting = Some(Instant::now());
            self.info(format!("stopping {running} tasks…"));
        } else {
            self.mode = Mode::Confirm(ConfirmFor::Quit);
        }
    }

    // ---- the output window ----

    /// The task whose output shows: the front tab's, unless the tasks window has the focus;
    /// else the one under the cursor.
    fn shown(&self) -> Option<(usize, usize)> {
        if self.focus != Pane::Tasks
            && let Some(found) = self.tab_task()
        {
            return Some(found);
        }
        match self.selected()? {
            Row::Task(c, t) => Some((c, t)),
            Row::Collection(_) => None,
        }
    }

    /// The output's line and column under the mouse, from the last render.
    fn output_spot(&self, at: Position) -> Option<(usize, usize)> {
        let rows = self.output_rows.borrow();
        let (inner, map) = &*rows;
        if !inner.contains(at) {
            return None;
        }
        let (line, start) = *map.get(usize::from(at.y - inner.y)).or(map.last())?;
        Some((line, start + usize::from(at.x - inner.x)))
    }

    /// The previous or next task, opening its collection.
    fn step_task(&mut self, step: isize) {
        // Under the editor, the output is a tab's: the tabs go round instead.
        if self.focus != Pane::Tasks && self.tab_task().is_some() {
            return self.switch_tab(step);
        }
        let all: Vec<(usize, usize)> = self.model.tasks().map(|(c, t, _)| (c, t)).collect();
        if all.is_empty() {
            return;
        }
        let at = match self.selected() {
            Some(Row::Task(c, t)) => all.iter().position(|x| *x == (c, t)),
            Some(Row::Collection(c)) => all.iter().position(|x| x.0 >= c).map(|i| {
                // From a collection, ] goes to its first task and [ to the task before it.
                if step > 0 { i.wrapping_sub(1) } else { i }
            }),
            None => None,
        };
        let next = match at {
            Some(i) => (i as isize + step).rem_euclid(all.len() as isize) as usize,
            None => 0,
        };
        let (c, t) = all[next];
        self.select_row(Row::Task(c, t));
    }

    fn output_shape(&self) -> Shape<'_> {
        let area = self.areas.get().output;
        Shape {
            width: usize::from(area.width.saturating_sub(2)).max(1),
            height: usize::from(area.height.saturating_sub(2)).max(1),
            wrap: self.wrap,
            search: self.search.as_deref(),
        }
    }

    /// The first line shown of the task's output, following or not.
    fn top_of(&self, task: &Task) -> usize {
        task.top.unwrap_or_else(|| view::follow_top(&task.output, self.output_shape()))
    }

    /// Where the output's cursor is: where it was put, or at the start of the last line.
    fn cursor_of(task: &Task) -> (usize, usize) {
        task.cursor.unwrap_or((task.output.end().saturating_sub(1).max(task.output.first()), 0))
    }

    /// Moves the output's cursor by `motion`, in bounds, and the view after it. Moving stops
    /// following the end.
    fn move_output_cursor(
        &mut self,
        motion: impl FnOnce(&Output, (usize, usize)) -> (usize, usize),
    ) {
        let Some((c, t)) = self.shown() else {
            return;
        };
        // The search doesn't change how many rows a line takes.
        let full = self.output_shape();
        let shape = Shape { width: full.width, height: full.height, wrap: full.wrap, search: None };
        let task = &mut self.model.collections[c].tasks[t];
        if task.output.is_empty() {
            return;
        }
        let (line, column) = motion(&task.output, Self::cursor_of(task));
        let line = line.clamp(task.output.first(), task.output.end() - 1);
        let column = column.min(view::line_len(&task.output, line).saturating_sub(1));
        task.cursor = Some((line, column));
        let top = task.top.unwrap_or_else(|| view::follow_top(&task.output, shape));
        task.top = Some(view::top_for(&task.output, line, top, shape));
        if !shape.wrap {
            if column < task.left {
                task.left = column;
            } else if column >= task.left + shape.width {
                task.left = column + 1 - shape.width;
            }
        }
    }

    fn scroll(&mut self, lines: isize) {
        self.move_output_cursor(|_, (line, column)| (line.saturating_add_signed(lines), column));
    }

    /// `G`: the end, following it; with a selection, only the cursor goes there.
    fn go_to_end(&mut self) {
        let Some((c, t)) = self.shown() else {
            return;
        };
        if self.model.collections[c].tasks[t].selection.is_some() {
            return self.move_output_cursor(|output, _| (output.end(), 0));
        }
        let task = &mut self.model.collections[c].tasks[t];
        (task.top, task.cursor, task.left) = (None, None, 0);
    }

    fn set_top(&mut self, top: Option<usize>) {
        match top {
            Some(_) => self.move_output_cursor(|output, _| (output.first(), 0)),
            None => self.go_to_end(),
        }
    }

    fn toggle_follow(&mut self) {
        let Some((c, t)) = self.shown() else {
            return;
        };
        let following = self.model.collections[c].tasks[t].top.is_none();
        if following {
            self.move_output_cursor(|_, at| at);
        } else {
            self.go_to_end();
        }
    }

    /// `v`, `V`, `Ctrl+v`: starts a selection at the cursor, or ends one of the same kind.
    fn select_output(&mut self, kind: SelectionKind) {
        let Some((c, t)) = self.shown() else {
            return;
        };
        let task = &mut self.model.collections[c].tasks[t];
        if task.output.is_empty() {
            return;
        }
        let cursor = Self::cursor_of(task);
        task.cursor = Some(cursor);
        task.selection = match task.selection {
            Some(selection) if selection.kind == kind => None,
            Some(selection) => Some(Selection { kind, ..selection }),
            None => Some(Selection { anchor: cursor, kind }),
        };
        self.move_output_cursor(|_, at| at);
    }

    /// `Ctrl+a`: all of the output, as whole lines.
    fn select_all(&mut self) {
        let Some((c, t)) = self.shown() else {
            return;
        };
        let task = &mut self.model.collections[c].tasks[t];
        if task.output.is_empty() {
            return;
        }
        let anchor = (task.output.first(), 0);
        task.selection = Some(Selection { anchor, kind: SelectionKind::Lines });
        self.move_output_cursor(|output, _| (output.end(), 0));
    }

    /// `y`: copies the selection, or the line under the cursor; with `all`, the whole output.
    fn copy_output(&mut self, all: bool) {
        let Some((c, t)) = self.shown() else {
            return;
        };
        let task = &mut self.model.collections[c].tasks[t];
        let cursor = Self::cursor_of(task);
        let whole = Selection { anchor: (task.output.first(), 0), kind: SelectionKind::Lines };
        let selection = match (all, task.selection) {
            (true, _) => whole,
            (false, Some(selection)) => selection,
            (false, None) => Selection { anchor: cursor, kind: SelectionKind::Lines },
        };
        let to = if all { (task.output.end().saturating_sub(1), 0) } else { cursor };
        let text = selection.text(&task.output, to);
        task.selection = None;
        if text.is_empty() {
            return self.info("nothing to copy".into());
        }
        let lines = text.lines().count();
        #[cfg(not(test))]
        ttr_ui::copy_to_clipboard(&text);
        self.copied = Some(text);
        self.info(format!("copied {lines} line{}", if lines == 1 { "" } else { "s" }));
    }

    /// `w` and `b`: the start of the next word, or of this or the one before, crossing lines.
    fn word(output: &Output, (line, column): (usize, usize), forward: bool) -> (usize, usize) {
        let chars = |i: usize| -> Vec<char> {
            ttr_ui::ansi::strip(output.get(i).unwrap_or_default()).chars().collect()
        };
        let class = |c: char| {
            if c.is_whitespace() {
                0
            } else if c.is_alphanumeric() || c == '_' {
                1
            } else {
                2
            }
        };
        let here = chars(line);
        if forward {
            let mut i = column;
            let start = here.get(i).map_or(0, |c| class(*c));
            while i < here.len() && class(here[i]) == start && start != 0 {
                i += 1;
            }
            while i < here.len() && class(here[i]) == 0 {
                i += 1;
            }
            if i < here.len() || line + 1 >= output.end() { (line, i) } else { (line + 1, 0) }
        } else {
            if column == 0 {
                return if line > output.first() {
                    (line - 1, chars(line - 1).len().saturating_sub(1))
                } else {
                    (line, 0)
                };
            }
            let mut i = column.min(here.len());
            while i > 0 && class(here[i - 1]) == 0 {
                i -= 1;
            }
            let word = if i > 0 { class(here[i - 1]) } else { 0 };
            while i > 0 && class(here[i - 1]) == word {
                i -= 1;
            }
            (line, i)
        }
    }

    fn clear_output(&mut self) {
        if let Some((c, t)) = self.shown() {
            let task = &mut self.model.collections[c].tasks[t];
            task.output.clear();
            (task.top, task.cursor, task.selection, task.left) = (None, None, None, 0);
        }
    }

    fn search(&mut self, text: &str) {
        let text = text.trim().to_lowercase();
        if text.is_empty() {
            self.search = None;
            return;
        }
        self.search = Some(text);
        self.focus = Pane::Output;
        // From the end when following, so the newest match comes first.
        let following = self
            .shown()
            .and_then(|(c, t)| self.model.task(c, t))
            .is_some_and(|task| task.top.is_none());
        self.find_next(!following);
    }

    fn find_next(&mut self, down: bool) {
        let (Some((c, t)), Some(wanted)) = (self.shown(), self.search.clone()) else {
            return;
        };
        let task = &self.model.collections[c].tasks[t];
        let from = match task.cursor {
            Some((line, _)) => line,
            None if down => self.top_of(task),
            None => task.output.end(),
        };
        match view::find(&task.output, &wanted, from, down) {
            Some(line) => {
                let plain = ttr_ui::ansi::strip(task.output.get(line).unwrap_or_default());
                let byte = plain.to_lowercase().find(&wanted).unwrap_or(0);
                let column = plain.get(..byte).map_or(0, |b| b.chars().count());
                self.move_output_cursor(|_, _| (line, column));
                self.message = None;
            }
            None => self.error(format!("not found: {wanted}")),
        }
    }

    /// `:width`: the left column's width.
    fn set_width(&mut self, arg: &str) {
        let Some(change) = Change::parse(arg).filter(|c| *c != Change::Max) else {
            return self.error("width takes N, +N or -N".into());
        };
        let total = self.areas.get().main.width;
        self.sizes.left = change.apply(self.sizes.left, total, MIN_LEFT);
        self.zoom = false;
        self.save_layout();
    }

    /// The focused window's height or width, as `Ctrl+w + - _` and `:resize` change it.
    fn resize(&mut self, width: bool, change: Change) {
        let areas = self.areas.get();
        let left = matches!(self.focus, Pane::Tasks | Pane::Files);
        if width {
            let total = areas.main.width;
            let current = if left { areas.left.width } else { areas.right.width };
            let min = if left { MIN_LEFT } else { MIN };
            let new = change.apply(current, total, min);
            self.sizes.left = if left { new } else { total.saturating_sub(new) };
            self.zoom = false;
        } else {
            let (first, total) = match self.focus {
                Pane::Tasks => (true, areas.left.height),
                Pane::Files => (false, areas.left.height),
                Pane::Editor if self.editing.is_some() => (true, areas.right.height),
                Pane::Output if self.editing.is_some() => (false, areas.right.height),
                _ => return self.error("the output has the column to itself".into()),
            };
            let current = match self.focus {
                Pane::Tasks => areas.tasks.height,
                Pane::Files => areas.files.height,
                Pane::Editor => areas.editor.height,
                _ => areas.output.height,
            };
            let new = change.apply(current, total, MIN);
            let rows = if first { new } else { total.saturating_sub(new) };
            let share = Sizes::share(rows, total);
            if left { self.sizes.tasks = share } else { self.sizes.editor = share }
        }
        self.save_layout();
    }

    fn save_layout(&mut self) {
        if let Err(e) = self.sizes.save(&self.place.dir.join(LAYOUT_FILE)) {
            self.error(format!("the layout isn't kept: {e}"));
        }
    }

    /// The border under the mouse, if it is one that moves.
    fn divider_at(&self, at: Position) -> Option<Divider> {
        let areas = self.areas.get();
        if self.zoom {
            return None;
        }
        let in_rows = |r: Rect| at.y >= r.y && at.y < r.bottom();
        let in_columns = |r: Rect| at.x >= r.x && at.x < r.right();
        if in_rows(areas.main) && (at.x + 1 == areas.left.right() || at.x == areas.right.x) {
            return Some(Divider::Columns);
        }
        if in_columns(areas.left) && (at.y + 1 == areas.tasks.bottom() || at.y == areas.files.y) {
            return Some(Divider::Left);
        }
        let editor = self.editing.is_some();
        if editor
            && in_columns(areas.right)
            && (at.y + 1 == areas.editor.bottom() || at.y == areas.output.y)
        {
            return Some(Divider::Right);
        }
        None
    }

    /// Moves a border to where the mouse is.
    fn drag(&mut self, divider: Divider, at: Position) {
        let areas = self.areas.get();
        match divider {
            Divider::Columns => {
                let width = at.x.saturating_sub(areas.main.x) + 1;
                self.sizes.left = Change::To(width).apply(width, areas.main.width, MIN_LEFT);
            }
            Divider::Left => {
                let rows = at.y.saturating_sub(areas.left.y) + 1;
                let rows = Change::To(rows).apply(rows, areas.left.height, MIN);
                self.sizes.tasks = Sizes::share(rows, areas.left.height);
            }
            Divider::Right => {
                let rows = at.y.saturating_sub(areas.right.y) + 1;
                let rows = Change::To(rows).apply(rows, areas.right.height, MIN);
                self.sizes.editor = Sizes::share(rows, areas.right.height);
            }
        }
    }

    /// The keys after `Ctrl+w`, with a count typed first if any.
    fn window_key(&mut self, key: KeyEvent, count: Option<u16>) {
        let KeyCode::Char(c) = key.code else {
            return;
        };
        let by = i32::from(count.unwrap_or(1));
        let set = count.map_or(Change::Max, Change::To);
        let right = if self.editing.is_some() { Pane::Editor } else { Pane::Output };
        match c {
            '0'..='9' => {
                let digit = c.to_digit(10).unwrap_or(0) as u16;
                let count = count.unwrap_or(0).saturating_mul(10).saturating_add(digit);
                self.mode = Mode::Window(Some(count));
            }
            '+' => self.resize(false, Change::By(by)),
            '-' => self.resize(false, Change::By(-by)),
            '>' => self.resize(true, Change::By(by)),
            '<' => self.resize(true, Change::By(-by)),
            '_' => self.resize(false, set),
            '|' => self.resize(true, set),
            '=' => self.equal(),
            'h' => self.focus_pane(Pane::Tasks),
            'l' => self.focus_pane(right),
            'j' => match self.focus {
                Pane::Tasks => self.focus_pane(Pane::Files),
                Pane::Editor => self.focus_pane(Pane::Output),
                _ => {}
            },
            'k' => match self.focus {
                Pane::Files => self.focus_pane(Pane::Tasks),
                Pane::Output if self.editing.is_some() => self.focus_pane(Pane::Editor),
                _ => {}
            },
            'w' => self.cycle_focus(1),
            'W' => self.cycle_focus(-1),
            'z' => self.zoom_output(),
            _ => {}
        }
    }

    fn equal(&mut self) {
        self.sizes.equal(self.areas.get().main.width);
        self.zoom = false;
        self.save_layout();
    }

    /// The next window, or the one before, in the order Tasks, Files, editor, output.
    fn cycle_focus(&mut self, step: isize) {
        let mut panes = vec![Pane::Tasks, Pane::Files];
        if self.editing.is_some() {
            panes.push(Pane::Editor);
        }
        panes.push(Pane::Output);
        let at = panes.iter().position(|p| *p == self.focus).unwrap_or(0) as isize;
        let next = panes[(at + step).rem_euclid(panes.len() as isize) as usize];
        self.focus_pane(next);
    }

    fn zoom_output(&mut self) {
        self.zoom = !self.zoom;
        if self.zoom {
            self.focus = Pane::Output;
        }
    }

    // ---- messages ----

    fn info(&mut self, text: String) {
        self.message = Some(Message { text, error: false });
    }

    fn error(&mut self, text: String) {
        self.message = Some(Message { text, error: true });
    }

    // ---- input ----

    fn on_paste(&mut self, text: &str) {
        match &mut self.mode {
            Mode::Command(cmdline) => cmdline.paste(text),
            Mode::Form(form, _) => form.paste(text),
            Mode::Prompt(_, input) | Mode::Search(input) => input.insert_str(text),
            Mode::Picker(picker, _) => picker.paste(text),
            Mode::Env(editor, _) => editor.paste(text),
            Mode::Help(help) => help.paste(text),
            Mode::Normal if self.focus == Pane::Editor => {
                if self.hold_edit(HeldEdit::Paste(text.to_owned())) {
                    return;
                }
                if let Some(editing) = &mut self.editing {
                    editing.editor.insert_str(text);
                    editing.changed = Some(Instant::now());
                }
            }
            _ => {}
        }
    }

    fn cmdline_context(&self) -> CmdlineContext {
        CmdlineContext {
            tasks: self.model.task_names(),
            collections: self.model.collections.iter().map(|c| c.def.name.clone()).collect(),
            scripts: self.scripts.files(),
            hidden: COMMANDS.iter().map(|c| c.name).filter(|c| !self.available(c)).collect(),
        }
    }

    /// Whether a command, by its name, has something to act on now. What doesn't is left out
    /// of the leader's popup and of the command line's list.
    fn available(&self, command: &str) -> bool {
        let editor = self.editing.is_some();
        let targets = self.targets("").unwrap_or_default();
        let task = self.selected();
        match command {
            "run" | "restart" => !targets.is_empty(),
            "stop" => targets
                .iter()
                .any(|&(c, t)| self.model.task(c, t).is_some_and(|task| task.status.is_running())),
            "stopall" => self.running_count() > 0,
            "runall" => {
                task.is_some_and(|row| !self.model.collections[row.collection()].tasks.is_empty())
            }
            "params" => self.subject().is_some(),
            "vars" => match self.subject() {
                Some(Row::Task(c, t)) => !self.is_package(c, t),
                row => row.is_some(),
            },
            "add" => task.is_some() && self.focus != Pane::Editor,
            "edit" => match self.focus {
                Pane::Files => self.files.selected().is_some_and(|e| !e.is_dir),
                Pane::Editor => false,
                _ => task.is_some(),
            },
            "duplicate" => match self.focus {
                Pane::Files => self.files.selected().is_some_and(|e| !e.is_dir),
                Pane::Editor => false,
                _ => match task {
                    Some(Row::Task(c, t)) => !self.is_package(c, t),
                    row => row.is_some(),
                },
            },
            "rename" | "delete" => match self.focus {
                Pane::Files => self.files.selected().is_some(),
                Pane::Editor => false,
                _ => match task {
                    Some(Row::Task(c, t)) => command == "delete" || !self.is_package(c, t),
                    row => row.is_some(),
                },
            },
            "write" | "close" | "revert" | "block" | "saveas" | "saveas!" => editor,
            "bnext" | "bprevious" => editor && self.tabs.len() > 1,
            "goto" => self
                .editing
                .as_ref()
                .is_some_and(|e| taskfile::include_path(&e.editor.current_line()).is_some()),
            "clear" | "follow" | "search" => self.shown().is_some(),
            "find" => self.model.tasks().next().is_some(),
            "findfile" => !self.scripts.files().is_empty(),
            _ => true,
        }
    }

    /// Whether a key under the leader leads anywhere now: a command that is available, or a
    /// group with one.
    fn binding_available(&self, binding: &Binding) -> bool {
        match binding.target {
            Target::Run(command) => self.available(command),
            Target::Type(text) => self.available(text.split_whitespace().next().unwrap_or(text)),
            Target::Group(inner) => inner.iter().any(|b| self.binding_available(b)),
        }
    }

    fn open_cmdline(&mut self, text: &str) {
        self.mode = Mode::Command(Cmdline::with_text(self.cmdline_context(), text));
    }

    fn on_key(&mut self, key: KeyEvent) {
        let mode = std::mem::replace(&mut self.mode, Mode::Normal);
        self.mode = match mode {
            Mode::Normal => {
                self.on_normal_key(key);
                return;
            }
            Mode::Leader(mut path) => {
                let KeyCode::Char(c) = key.code else {
                    return;
                };
                let found = group_at(&path).and_then(|g| g.iter().find(|b| b.key == c));
                let Some(binding) = found.filter(|b| self.binding_available(b)) else {
                    return;
                };
                match binding.target {
                    Target::Run(command) => self.run_command(command),
                    Target::Type(text) => self.open_cmdline(text),
                    Target::Group(_) => {
                        path.push(c);
                        self.mode = Mode::Leader(path);
                    }
                }
                return;
            }
            Mode::Window(count) => {
                self.window_key(key, count);
                return;
            }
            Mode::Command(mut cmdline) => match cmdline.on_key(key) {
                CmdlineAction::None => Mode::Command(cmdline),
                CmdlineAction::Cancel => Mode::Normal,
                CmdlineAction::Run(text) => {
                    self.run_command(&text);
                    return;
                }
            },
            Mode::Form(mut form, purpose) => match form.on_key(key) {
                FormAction::None => Mode::Form(form, purpose),
                FormAction::Cancel => Mode::Normal,
                FormAction::Save(values) => {
                    match self.on_form_saved(values, form.env(), &purpose) {
                        Ok(()) => return,
                        Err((field, e)) => {
                            form.fail(field, e);
                            Mode::Form(form, purpose)
                        }
                    }
                }
            },
            Mode::Prompt(purpose, mut input) => match key.code {
                KeyCode::Esc => Mode::Normal,
                KeyCode::Enter => {
                    let value = input.value().to_owned();
                    match purpose {
                        PromptFor::NewScript(folder) => self.new_script(&folder, &value),
                        PromptFor::RenameScript(path) => self.rename_script(&path, &value),
                        PromptFor::DuplicateScript(path) => self.duplicate_script(&path, &value),
                        PromptFor::Rename(key) => self.rename(key, &value),
                    }
                    return;
                }
                _ => {
                    input.handle_key(key);
                    Mode::Prompt(purpose, input)
                }
            },
            Mode::Confirm(purpose) => {
                if key.code == KeyCode::Char('y') {
                    match purpose {
                        ConfirmFor::Delete(key) => self.delete(key),
                        ConfirmFor::DeleteScript(path) => self.delete_script(&path),
                        ConfirmFor::Quit => self.quit(true),
                        ConfirmFor::EditRunning(held, _) => {
                            if let Some(editing) = &mut self.editing {
                                editing.edit_running = true;
                            }
                            match held {
                                HeldEdit::Key(key) => self.on_editor_key(key),
                                HeldEdit::Paste(text) => self.on_paste(&text),
                            }
                        }
                    }
                }
                return;
            }
            Mode::Picker(mut picker, purpose) => match picker.on_key(key) {
                PickerAction::None => Mode::Picker(picker, purpose),
                PickerAction::Cancel => Mode::Normal,
                PickerAction::Chosen(i) => {
                    match purpose {
                        PickFor::Task(names) => {
                            if let Ok((c, t)) = self.model.find_task(&names[i]) {
                                self.select_row(Row::Task(c, t));
                                self.focus = Pane::Tasks;
                            }
                        }
                        PickFor::Script(files) => self.open_editor(&files[i]),
                        PickFor::AddTo(script, names) => {
                            if let Ok(c) = self.model.find_collection(&names[i]) {
                                self.item_form(c, None, &script);
                            }
                        }
                    }
                    return;
                }
            },
            Mode::Env(mut editor, key_of) => match editor.on_key(key) {
                EnvAction::None => Mode::Env(editor, key_of),
                EnvAction::Close => {
                    self.set_env(&key_of, editor.own);
                    return;
                }
            },
            Mode::Help(mut help) => match help.on_key(key) {
                HelpAction::None => Mode::Help(help),
                HelpAction::Close => Mode::Normal,
            },
            Mode::Search(mut input) => match key.code {
                KeyCode::Esc => Mode::Normal,
                KeyCode::Enter => {
                    let text = input.value().to_owned();
                    self.search(&text);
                    return;
                }
                _ => {
                    input.handle_key(key);
                    Mode::Search(input)
                }
            },
        };
    }

    fn on_normal_key(&mut self, key: KeyEvent) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        self.message = None;
        if self.focus == Pane::Editor && self.editing.is_some() {
            return self.on_editor_key(key);
        }
        let right = if self.editing.is_some() { Pane::Editor } else { Pane::Output };
        match key.code {
            KeyCode::Char(':') => return self.open_cmdline(""),
            KeyCode::Char(' ') => return self.mode = Mode::Leader(Vec::new()),
            KeyCode::Char('?') => return self.mode = Mode::Help(HelpWindow::keymap()),
            KeyCode::F(1) => return self.mode = Mode::Help(HelpWindow::help(None)),
            KeyCode::Char('h') if ctrl => {
                if matches!(self.focus, Pane::Editor | Pane::Output) {
                    self.focus_pane(Pane::Tasks);
                }
                return;
            }
            KeyCode::Char('l') if ctrl => {
                if matches!(self.focus, Pane::Tasks | Pane::Files) {
                    self.focus_pane(right);
                }
                return;
            }
            KeyCode::Char('j') if ctrl => {
                if self.focus == Pane::Tasks {
                    self.focus_pane(Pane::Files);
                }
                return;
            }
            KeyCode::Char('k') if ctrl => {
                match self.focus {
                    Pane::Files => self.focus_pane(Pane::Tasks),
                    Pane::Output if self.editing.is_some() => self.focus_pane(Pane::Editor),
                    _ => {}
                }
                return;
            }
            KeyCode::Tab | KeyCode::BackTab => {
                let next = match self.focus {
                    Pane::Tasks => Pane::Files,
                    Pane::Files => right,
                    Pane::Editor => Pane::Output,
                    Pane::Output => Pane::Tasks,
                };
                return self.focus_pane(next);
            }
            KeyCode::Char('w') if ctrl => return self.mode = Mode::Window(None),
            KeyCode::Char('c') if ctrl => {
                if let Some((c, t)) = self.shown() {
                    self.stop(c, t);
                }
                return;
            }
            _ => {}
        }
        match self.focus {
            Pane::Tasks => self.on_tasks_key(key),
            Pane::Files => self.on_files_key(key),
            Pane::Output | Pane::Editor => self.on_output_key(key),
        }
    }

    fn focus_pane(&mut self, pane: Pane) {
        self.focus = pane;
        if pane != Pane::Output {
            self.zoom = false;
        }
    }

    fn on_tasks_key(&mut self, key: KeyEvent) {
        let row = self.selected();
        match key.code {
            KeyCode::Char('j') | KeyCode::Down => self.move_cursor(1),
            KeyCode::Char('k') | KeyCode::Up => self.move_cursor(-1),
            KeyCode::Char('g') | KeyCode::Home => self.cursor = 0,
            KeyCode::Char('G') | KeyCode::End => self.move_cursor(isize::MAX),
            KeyCode::Char('l') | KeyCode::Right => match row {
                Some(Row::Collection(c)) => self.model.collections[c].open = true,
                Some(Row::Task(..)) => self.focus = Pane::Output,
                None => {}
            },
            KeyCode::Char('h') | KeyCode::Left => match row {
                Some(Row::Collection(c)) => self.model.collections[c].open = false,
                Some(Row::Task(c, _)) => self.select_row(Row::Collection(c)),
                None => {}
            },
            KeyCode::Enter => match row {
                Some(Row::Collection(c)) => {
                    let open = &mut self.model.collections[c].open;
                    *open = !*open;
                }
                Some(Row::Task(..)) => self.edit(""),
                None => {}
            },
            KeyCode::Char('r') => self.for_targets("", Self::start),
            KeyCode::Char('s') => self.for_targets("", Self::stop),
            KeyCode::Char('R') => self.for_targets("", Self::restart),
            KeyCode::Char('e') => self.params(),
            KeyCode::Char('v') => self.vars(),
            KeyCode::Char('a') => self.add_item(""),
            KeyCode::Char('A') => self.collection_form(None, ""),
            KeyCode::Char('n') => self.start_rename(""),
            KeyCode::Char('y') => self.duplicate(),
            KeyCode::Char('D') => self.ask_delete(),
            KeyCode::Char('J') => self.move_row(1),
            KeyCode::Char('K') => self.move_row(-1),
            KeyCode::Char('x') => self.clear_output(),
            KeyCode::Char('z') => self.zoom_output(),
            KeyCode::Char('/') => self.mode = Mode::Search(TextInput::default()),
            _ => {}
        }
    }

    fn on_files_key(&mut self, key: KeyEvent) {
        let entry = self.files.selected().cloned();
        match key.code {
            KeyCode::Char('j') | KeyCode::Down => self.files.move_cursor(1),
            KeyCode::Char('k') | KeyCode::Up => self.files.move_cursor(-1),
            KeyCode::Char('g') | KeyCode::Home => self.files.cursor = 0,
            KeyCode::Char('G') | KeyCode::End => self.files.move_cursor(isize::MAX),
            KeyCode::Char('l') | KeyCode::Right | KeyCode::Enter | KeyCode::Char('e') => {
                match entry {
                    Some(entry) if entry.is_dir => {
                        let open = key.code != KeyCode::Enter || !self.files.is_open(&entry.path);
                        self.files.set_open(&entry.path, open);
                    }
                    Some(entry) => self.open_editor(&entry.path),
                    None => {}
                }
            }
            KeyCode::Char('h') | KeyCode::Left => match entry {
                Some(entry) if entry.is_dir && self.files.is_open(&entry.path) => {
                    self.files.set_open(&entry.path, false);
                }
                Some(entry) if !entry.folder().is_empty() => self.files.select(entry.folder()),
                _ => {}
            },
            KeyCode::Char('a') => {
                let folder = self.files.folder_here();
                self.mode = Mode::Prompt(PromptFor::NewScript(folder), TextInput::default());
            }
            KeyCode::Char('A') => {
                self.mode = Mode::Prompt(PromptFor::NewScript(String::new()), TextInput::default());
            }
            KeyCode::Char('c') => self.add_to_collection(),
            KeyCode::Char('n') => self.start_rename(""),
            KeyCode::Char('y') => self.duplicate(),
            KeyCode::Char('D') => self.ask_delete(),
            _ => {}
        }
    }

    fn on_output_key(&mut self, key: KeyEvent) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let half = (self.output_shape().height / 2).max(1) as isize;
        let page = self.output_shape().height.max(1) as isize;
        match key.code {
            KeyCode::Char('j') | KeyCode::Down => self.scroll(1),
            KeyCode::Char('k') | KeyCode::Up => self.scroll(-1),
            KeyCode::Char('h') | KeyCode::Left => {
                self.move_output_cursor(|_, (line, column)| (line, column.saturating_sub(1)));
            }
            KeyCode::Char('l') | KeyCode::Right => {
                self.move_output_cursor(|_, (line, column)| (line, column + 1));
            }
            KeyCode::Char('0') | KeyCode::Home if !ctrl => {
                self.move_output_cursor(|_, (line, _)| (line, 0))
            }
            KeyCode::Char('$') | KeyCode::End if !ctrl => {
                self.move_output_cursor(|_, (line, _)| (line, usize::MAX));
            }
            KeyCode::Char('^') => self.move_output_cursor(|output, (line, _)| {
                let plain = ttr_ui::ansi::strip(output.get(line).unwrap_or_default());
                (line, plain.chars().take_while(|c| c.is_whitespace()).count())
            }),
            KeyCode::Char('w') => {
                self.move_output_cursor(|output, at| Self::word(output, at, true))
            }
            KeyCode::Char('b') if !ctrl => {
                self.move_output_cursor(|output, at| Self::word(output, at, false));
            }
            KeyCode::Char('v') if ctrl => self.select_output(SelectionKind::Block),
            KeyCode::Char('v') => self.select_output(SelectionKind::Chars),
            KeyCode::Char('V') => self.select_output(SelectionKind::Lines),
            KeyCode::Char('a') if ctrl => self.select_all(),
            KeyCode::Char('y') => self.copy_output(false),
            KeyCode::Char('Y') => self.copy_output(true),
            KeyCode::Char('d') if ctrl => self.scroll(half),
            KeyCode::Char('u') if ctrl => self.scroll(-half),
            KeyCode::Char('f') if ctrl => self.scroll(page),
            KeyCode::Char('b') if ctrl => self.scroll(-page),
            KeyCode::PageDown => self.scroll(page),
            KeyCode::PageUp => self.scroll(-page),
            KeyCode::Char('g') => self.set_top(Some(0)),
            KeyCode::Char('G') => self.set_top(None),
            KeyCode::Home => self.set_top(Some(0)),
            KeyCode::End => self.set_top(None),
            KeyCode::Char('f') => self.toggle_follow(),
            KeyCode::Char('/') => self.mode = Mode::Search(TextInput::default()),
            KeyCode::Char('n') => self.find_next(true),
            KeyCode::Char('N') => self.find_next(false),
            KeyCode::Esc => {
                let selected = self
                    .shown()
                    .and_then(|(c, t)| self.model.collections[c].tasks[t].selection.take());
                if selected.is_none() {
                    self.search = None;
                }
            }
            KeyCode::Char(']') => self.step_task(1),
            KeyCode::Char('[') => self.step_task(-1),
            KeyCode::Char('r') => self.for_targets("", Self::start),
            KeyCode::Char('s') => self.for_targets("", Self::stop),
            KeyCode::Char('R') => self.for_targets("", Self::restart),
            KeyCode::Enter => {
                if let Some((c, t)) = self.shown() {
                    let script = self.model.collections[c].tasks[t].def.script.clone();
                    self.edit(&script);
                }
            }
            KeyCode::Char('e') => self.params(),
            KeyCode::Char('x') => self.clear_output(),
            KeyCode::Char('z') => self.zoom_output(),
            _ => {}
        }
    }

    fn on_mouse(&mut self, mouse: MouseEvent) {
        if !matches!(self.mode, Mode::Normal) {
            return;
        }
        let areas = self.areas.get();
        let at = Position::new(mouse.column, mouse.row);
        let in_tasks = areas.tasks.contains(at);
        let in_files = areas.files.contains(at);
        let in_output = areas.output.contains(at);
        match mouse.kind {
            MouseEventKind::Down(MouseButton::Left) if self.divider_at(at).is_some() => {
                self.dragging = self.divider_at(at);
            }
            MouseEventKind::Drag(MouseButton::Left) if self.dragging.is_some() => {
                if let Some(divider) = self.dragging {
                    self.drag(divider, at);
                }
            }
            MouseEventKind::Up(MouseButton::Left) if self.dragging.is_some() => {
                self.dragging = None;
                self.save_layout();
            }
            MouseEventKind::Down(MouseButton::Left) if in_tasks => {
                self.focus = Pane::Tasks;
                let row = usize::from(mouse.row.saturating_sub(areas.tasks.y + 1));
                let index = areas.tasks_offset + row;
                if mouse.row > areas.tasks.y && index < self.model.rows().len() {
                    self.cursor = index;
                }
            }
            MouseEventKind::Down(MouseButton::Left) if in_files => {
                self.focus = Pane::Files;
                let row = usize::from(mouse.row.saturating_sub(areas.files.y + 1));
                let index = self.files.offset() + row;
                if mouse.row > areas.files.y && index < self.files.visible().len() {
                    self.files.cursor = index;
                }
            }
            MouseEventKind::Down(MouseButton::Left) if in_output => {
                self.focus = Pane::Output;
                if let Some(spot) = self.output_spot(at) {
                    if let Some((c, t)) = self.shown() {
                        self.model.collections[c].tasks[t].selection = None;
                    }
                    self.mouse_anchor = Some(spot);
                    self.move_output_cursor(|_, _| spot);
                }
            }
            MouseEventKind::Drag(MouseButton::Left) if self.mouse_anchor.is_some() => {
                if let (Some(anchor), Some(spot), Some((c, t))) =
                    (self.mouse_anchor, self.output_spot(at), self.shown())
                {
                    let kind = SelectionKind::Chars;
                    self.model.collections[c].tasks[t].selection = Some(Selection { anchor, kind });
                    self.move_output_cursor(|_, _| spot);
                }
            }
            MouseEventKind::Up(MouseButton::Left) if self.mouse_anchor.is_some() => {
                self.mouse_anchor = None;
            }
            MouseEventKind::Down(MouseButton::Left) if areas.editor.contains(at) => {
                self.focus = Pane::Editor;
            }
            MouseEventKind::ScrollDown if in_output => self.scroll(3),
            MouseEventKind::ScrollUp if in_output => self.scroll(-3),
            MouseEventKind::ScrollDown if in_tasks => self.move_cursor(1),
            MouseEventKind::ScrollUp if in_tasks => self.move_cursor(-1),
            MouseEventKind::ScrollDown if in_files => self.files.move_cursor(1),
            MouseEventKind::ScrollUp if in_files => self.files.move_cursor(-1),
            _ => {}
        }
    }

    fn run_command(&mut self, text: &str) {
        let text = text.trim();
        let (name, arg) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
        let arg = arg.trim();
        let Some(command) = crate::keymap::find_command(name) else {
            if !name.is_empty() {
                self.error(format!("no command {name}: : lists them"));
            }
            return;
        };
        match command.name {
            "quit" => self.quit(false),
            "quit!" => self.quit(true),
            "help" => {
                let topic = TOPIC_NAMES.iter().find(|t| **t == arg).copied();
                if !arg.is_empty() && topic.is_none() {
                    return self.error(format!("no help topic {arg}"));
                }
                self.mode = Mode::Help(HelpWindow::help(topic));
            }
            "keymap" => self.mode = Mode::Help(HelpWindow::keymap()),
            "run" => self.for_targets(arg, Self::start),
            "stop" => self.for_targets(arg, Self::stop),
            "restart" => self.for_targets(arg, Self::restart),
            "runall" => {
                let found = if arg.is_empty() {
                    self.selected().map(Row::collection).ok_or_else(|| "no collection here".into())
                } else {
                    self.model.find_collection(arg)
                };
                match found {
                    Ok(c) => {
                        for (c, t) in self.collection_tasks(c) {
                            self.start(c, t);
                        }
                    }
                    Err(e) => self.error(e),
                }
            }
            "stopall" => self.stop_all(),
            "add" => self.add_item(arg),
            "collection" => self.collection_form(None, arg),
            "params" => self.params(),
            "vars" => self.vars(),
            "new" if arg.is_empty() => {
                let folder = self.files.folder_here();
                self.mode = Mode::Prompt(PromptFor::NewScript(folder), TextInput::default());
            }
            "new" => self.new_script("", arg),
            "edit" => self.edit(arg),
            "write" => match &self.editing {
                Some(_) => {
                    self.save_editor();
                    self.info("saved".into());
                }
                None => self.error("the editor isn't open".into()),
            },
            "close" => self.close_editor(),
            "goto" => self.goto_include(),
            "bnext" => self.switch_tab(1),
            "bprevious" => self.switch_tab(-1),
            "revert" => self.revert(),
            "block" => self.select_block(),
            "saveas" => self.save_as(arg, false),
            "saveas!" => self.save_as(arg, true),
            "rename" => self.start_rename(arg),
            "delete" => self.ask_delete(),
            "duplicate" => self.duplicate(),
            "find" => self.find(),
            "findfile" => self.find_file(),
            "clear" => self.clear_output(),
            "follow" => self.toggle_follow(),
            "wrap" => self.wrap = !self.wrap,
            "search" if arg.is_empty() => self.mode = Mode::Search(TextInput::default()),
            "search" => self.search(arg),
            "zoom" => self.zoom_output(),
            "width" => self.set_width(arg),
            "resize" => match Change::parse(arg) {
                Some(change) => self.resize(false, change),
                None => self.error("resize takes N, +N, -N, or nothing for the most".into()),
            },
            "vertical" => {
                let size = arg.strip_prefix("resize").map(str::trim);
                match size.and_then(Change::parse) {
                    Some(change) => self.resize(true, change),
                    None => self.error("vertical resize N | +N | -N".into()),
                }
            }
            "equal" => self.equal(),
            "wnext" => self.cycle_focus(1),
            "reload" => {
                self.load_collections();
                self.files.scan(&self.scripts);
                self.info(format!("read {}", self.place.dir.display()));
            }
            "datadir" => self.datadir(arg),
            other => self.error(format!("{other} isn't done yet")),
        }
    }

    // ---- drawing ----

    fn spinner(&self) -> &'static str {
        let frame = (self.started.elapsed().as_millis() / 100) as usize;
        SPINNER[frame % SPINNER.len()]
    }

    /// The mark of a task's status, and its color.
    fn mark(&self, status: Status) -> Span<'static> {
        match status {
            Status::Idle => "○".dark_gray(),
            Status::Running { .. } => self.spinner().yellow(),
            Status::Done { .. } => "✓".green(),
            Status::Failed { .. } => "✗".red(),
            Status::Stopped { .. } => "■".dark_gray(),
        }
    }

    /// What is said on the right of a task's row.
    fn status_text(task: &Task) -> Span<'static> {
        match task.status {
            Status::Idle if task.missing && task.package.is_some() => "not in package.json".red(),
            Status::Idle if task.missing => "no script".red(),
            Status::Idle => Span::raw(""),
            Status::Running { since } => view::duration(since.elapsed()).yellow(),
            Status::Done { took } => view::duration(took).dark_gray(),
            Status::Failed { exit: Some(Exit::Code(code)), .. } => format!("exit {code}").red(),
            Status::Failed { exit: Some(exit), .. } => exit.to_string().red(),
            Status::Failed { exit: None, .. } => "can't start".red(),
            Status::Stopped { .. } => "stopped".dark_gray(),
        }
    }

    fn render(&self, frame: &mut Frame) {
        let [main, status] =
            Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).areas(frame.area());
        let mut areas = self.areas.get();
        areas.main = main;
        let right = if self.zoom {
            areas.left = Rect::default();
            (areas.tasks, areas.files) = (Rect::default(), Rect::default());
            main
        } else {
            let width = self.sizes.left_width(main.width);
            let [left, right] =
                Layout::horizontal([Constraint::Length(width), Constraint::Min(1)]).areas(main);
            let rows = Sizes::rows(self.sizes.tasks, left.height);
            let [tasks, files] =
                Layout::vertical([Constraint::Length(rows), Constraint::Min(1)]).areas(left);
            (areas.tasks, areas.files, areas.left) = (tasks, files, left);
            right
        };
        areas.right = right;
        if self.editing.is_some() && !self.zoom {
            let rows = Sizes::rows(self.sizes.editor, right.height);
            let [editor, output] =
                Layout::vertical([Constraint::Length(rows), Constraint::Min(1)]).areas(right);
            (areas.editor, areas.output) = (editor, output);
        } else {
            (areas.editor, areas.output) = (Rect::default(), right);
        }
        self.areas.set(areas);
        if !self.zoom {
            self.render_tasks(frame, areas.tasks);
            self.render_files(frame, areas.files);
        }
        if let Some(editing) = &self.editing
            && !self.zoom
        {
            self.render_editor(frame, areas.editor, editing);
        }
        self.render_output(frame, areas.output);
        self.render_status(frame, status);
        match &self.mode {
            Mode::Command(cmdline) => cmdline.render(frame),
            Mode::Form(form, _) => form.render(frame),
            Mode::Picker(picker, _) => picker.render(frame),
            Mode::Env(editor, _) => editor.render(frame),
            Mode::Help(help) => help.render(frame),
            Mode::Leader(path) => self.render_leader(frame, main, path),
            Mode::Window(count) => self.render_window_keys(frame, main, *count),
            _ => {}
        }
    }

    fn block(&self, pane: Pane) -> Block<'static> {
        let color = if self.focus == pane { Color::Cyan } else { Color::DarkGray };
        Block::bordered().border_style(Style::new().fg(color))
    }

    fn render_tasks(&self, frame: &mut Frame, area: Rect) {
        let running = self.running_count();
        let title = if running > 0 {
            Line::from(vec![" Tasks ".into(), format!("{running} running ").yellow()])
        } else {
            Line::from(" Tasks ")
        };
        let block = self.block(Pane::Tasks).title(title);
        let inner = block.inner(area);
        frame.render_widget(block, area);
        let rows = self.model.rows();
        if rows.is_empty() {
            let hint = vec![
                Line::from("No collections yet.".dark_gray()),
                Line::from("A adds one, a a script to it.".dark_gray()),
            ];
            return frame.render_widget(Paragraph::new(hint), inner);
        }
        let height = usize::from(inner.height);
        let mut areas = self.areas.get();
        let mut offset = areas.tasks_offset.min(rows.len().saturating_sub(1));
        if self.cursor < offset {
            offset = self.cursor;
        } else if height > 0 && self.cursor >= offset + height {
            offset = self.cursor + 1 - height;
        }
        areas.tasks_offset = offset;
        self.areas.set(areas);
        let width = usize::from(inner.width);
        let edited = self.editing.as_ref().map(|e| e.script.as_str());
        let lines: Vec<Line> = rows
            .iter()
            .enumerate()
            .skip(offset)
            .take(height)
            .map(|(i, row)| {
                let line = self.task_row(*row, width, edited);
                if i == self.cursor {
                    let style = if self.focus == Pane::Tasks {
                        Style::new().bg(Color::Indexed(238)).add_modifier(Modifier::BOLD)
                    } else {
                        Style::new().bg(Color::Indexed(236))
                    };
                    line.patch_style(style)
                } else {
                    line
                }
            })
            .collect();
        frame.render_widget(Paragraph::new(lines), inner);
    }

    /// A row of the tasks window, `width` wide.
    fn task_row(&self, row: Row, width: usize, edited: Option<&str>) -> Line<'static> {
        let (left, right): (Vec<Span>, Span) = match row {
            Row::Collection(c) => {
                let collection = &self.model.collections[c];
                let arrow = if collection.open { "▾ " } else { "▸ " };
                let mut right = Vec::new();
                let running = collection.running();
                let failed = collection.failed();
                if running > 0 {
                    right.push(format!("{} {running}", self.spinner()));
                }
                if failed > 0 {
                    right.push(format!("✗ {failed}"));
                }
                let right = right.join(" ");
                let right = if failed > 0 { right.red() } else { right.yellow() };
                (vec![arrow.dark_gray(), collection.name().to_owned().bold()], right)
            }
            Row::Task(c, t) => {
                let task = &self.model.collections[c].tasks[t];
                let pen = if task.package.is_some() {
                    "n".dark_gray()
                } else if edited == Some(task.def.script.as_str()) {
                    "✎".cyan()
                } else {
                    " ".into()
                };
                (
                    vec![
                        pen,
                        " ".into(),
                        self.mark(task.status),
                        " ".into(),
                        task.name().to_owned().into(),
                    ],
                    Self::status_text(task),
                )
            }
        };
        let right_width = text_width(&right.content);
        let left_width: usize = left.iter().map(|s| text_width(&s.content)).sum();
        let room = width.saturating_sub(right_width + usize::from(right_width > 0));
        let mut spans = Vec::new();
        if left_width > room {
            // The name is cut; the marks before it stay.
            let (name, marks) = left.split_last().expect("a row has a name");
            let used: usize = marks.iter().map(|s| text_width(&s.content)).sum();
            spans.extend(marks.iter().cloned());
            spans.push(Span::styled(
                fit(&name.content, room.saturating_sub(used), false),
                name.style,
            ));
        } else {
            spans.extend(left);
            spans.push(" ".repeat(room - left_width).into());
        }
        if right_width > 0 {
            spans.push(" ".into());
            spans.push(right);
        }
        Line::from(spans)
    }

    fn render_files(&self, frame: &mut Frame, area: Rect) {
        let block = self.block(Pane::Files).title(" Files ");
        let inner = block.inner(area);
        frame.render_widget(block, area);
        let mut uses: HashMap<String, usize> = HashMap::new();
        for (_, _, task) in self.model.tasks() {
            *uses.entry(task.def.script.clone()).or_default() += 1;
        }
        let edited = self.editing.as_ref().map(|e| e.script.as_str());
        let lines = self.files.lines(
            usize::from(inner.width),
            usize::from(inner.height),
            self.focus == Pane::Files,
            &uses,
            edited,
        );
        frame.render_widget(Paragraph::new(lines), inner);
    }

    fn render_editor(&self, frame: &mut Frame, area: Rect, editing: &Editing) {
        let state = if editing.modified() { " modified ".yellow() } else { " saved ".dark_gray() };
        let mode = match editing.editor.mode() {
            EditorMode::Normal => " NORMAL ".black().on_cyan(),
            EditorMode::Insert => " INSERT ".black().on_green(),
            EditorMode::Visual => " VISUAL ".black().on_magenta(),
            EditorMode::VisualLine => " V-LINE ".black().on_magenta(),
        };
        let users = self.model.users_of(&editing.script).len();
        let used = match users {
            0 => " in no collection ".dark_gray(),
            1 => " in 1 task ".dark_gray(),
            n => format!(" in {n} tasks ").dark_gray(),
        };
        let mut title = vec![" ✎".cyan()];
        for (i, tab) in self.tabs.iter().enumerate() {
            let script = tab.script.strip_suffix(".sh").unwrap_or(&tab.script);
            let task = match &tab.task {
                Some(Key::Task(collection, name)) => self.model.find(collection, name),
                _ => None,
            };
            let name = match task {
                Some((c, t)) => self.model.full_name(c, t),
                None => script.to_owned(),
            };
            let modified = tab.script == editing.script && editing.modified();
            let mark = if modified { "●" } else { " " };
            if let Some((c, t)) = task {
                title.push(" ".into());
                title.push(self.mark(self.model.collections[c].tasks[t].status));
            }
            if i == self.active_tab {
                title.push(format!(" {name}{mark}").black().on_cyan());
            } else {
                title.push(format!(" {name}{mark}").dark_gray());
            }
            title.push("│".dark_gray());
        }
        title.push(used);
        let block = self
            .block(Pane::Editor)
            .title(Line::from(title))
            .title_top(Line::from(vec![state, mode]).right_aligned())
            .title_bottom(
                " gf opens an include · gt gT tabs · :close · Space r saves and runs ".dark_gray(),
            );
        let inner = block.inner(area);
        frame.render_widget(block, area);
        let spans = highlight(&editing.editor.text());
        let focused = self.focus == Pane::Editor && matches!(self.mode, Mode::Normal);
        let ghost = editing.completion.as_ref().filter(|_| focused).map(Completion::ghost);
        let decorations =
            Decorations { spans: &spans, ghost: ghost.as_deref(), ..Decorations::default() };
        editing.editor.render(frame, inner, focused, &decorations);
        // The list next to the cursor, as in tbd: each with what it is.
        if let (true, Some(completion), Some(anchor)) =
            (focused, &editing.completion, editing.editor.screen_cursor())
        {
            let rows: Vec<PopupRow> = completion
                .found
                .items
                .iter()
                .map(|s| PopupRow { mark: s.mark, label: &s.value, detail: &s.detail })
                .collect();
            render_popup(frame, anchor, &rows, completion.selected);
        }
    }

    fn render_output(&self, frame: &mut Frame, area: Rect) {
        let Some((c, t)) = self.shown() else {
            return self.render_collection(frame, area);
        };
        let collection = &self.model.collections[c];
        let task = &collection.tasks[t];
        let status = match task.status {
            Status::Idle if task.missing && task.package.is_some() => " not in package.json ".red(),
            Status::Idle if task.missing => " no script ".red(),
            Status::Idle => " not run yet ".dark_gray(),
            Status::Running { since } => {
                format!(" {} running {} ", self.spinner(), view::duration(since.elapsed())).yellow()
            }
            Status::Done { took } => format!(" ✓ done in {} ", view::duration(took)).green(),
            Status::Failed { exit: Some(exit), took } => {
                format!(" ✗ {exit} after {} ", view::duration(took)).red()
            }
            Status::Failed { exit: None, .. } => " ✗ can't start ".red(),
            Status::Stopped { took } => {
                format!(" ■ stopped after {} ", view::duration(took)).dark_gray()
            }
        };
        let dir = task.ran_in.clone().unwrap_or_else(|| {
            let header = taskfile::parse(&task.text);
            effective(&header, &collection.def, &task.def, &self.base).0.display().to_string()
        });
        // What fits between the corners: the borders, and a gap before what is on the right.
        let room = |right: usize| usize::from(area.width).saturating_sub(right + 3);
        let name = format!(" {} ", self.model.full_name(c, t));
        let command_room = room(text_width(&status.content) + text_width(&name));
        let source = if task.package.is_some() { "package.json" } else { &task.def.script };
        let summary = format!("{source} $ {}", taskfile::summary(&task.text));
        let command = fit(&summary, command_room.saturating_sub(1), false);
        let title = vec![name.bold(), command.trim_end().to_owned().dark_gray(), " ".into()];
        let mut flags = Vec::new();
        if task.top.is_some() {
            flags.push("scrolled: G follows".to_owned());
        }
        if self.wrap {
            flags.push("wrap".to_owned());
        }
        if let Some(search) = &self.search {
            flags.push(format!("/{search}"));
        }
        let flags =
            if flags.is_empty() { String::new() } else { format!(" {} ", flags.join(" · ")) };
        let dir = fit(&dir, room(text_width(&flags)).saturating_sub(2), false);
        let block = self
            .block(Pane::Output)
            .title(Line::from(title))
            .title_top(Line::from(status).right_aligned())
            .title_bottom(Line::from(format!(" {} ", dir.trim_end()).dark_gray()))
            .title_bottom(Line::from(flags.cyan()).right_aligned());
        let mut inner = block.inner(area);
        frame.render_widget(block, area);
        if !task.parts.is_empty() && inner.height > 1 {
            let strip = Rect { height: 1, ..inner };
            frame.render_widget(Paragraph::new(self.parts_line(&task.parts)), strip);
            inner = Rect { y: inner.y + 1, height: inner.height - 1, ..inner };
        }
        let shape = Shape {
            width: usize::from(inner.width).max(1),
            height: usize::from(inner.height),
            wrap: self.wrap,
            search: self.search.as_deref(),
        };
        let marks = Marks {
            cursor: Some(Self::cursor_of(task)),
            show_cursor: self.focus == Pane::Output && matches!(self.mode, Mode::Normal),
            selection: task.selection,
            left: if self.wrap { 0 } else { task.left },
        };
        let rows = if task.output.is_empty() {
            let hint = "r runs it, Enter opens its script, e edits its parameters".dark_gray();
            view::Rows { lines: vec![Line::from(hint)], map: Vec::new() }
        } else {
            view::render(&task.output, task.top, shape, marks)
        };
        *self.output_rows.borrow_mut() = (inner, rows.map);
        frame.render_widget(Paragraph::new(rows.lines), inner);
    }

    /// The parts of a run and how each went: `✓ setup 0.3s → ⠋ dev 5s`.
    fn parts_line(&self, parts: &[Part]) -> Line<'static> {
        let mut spans = Vec::new();
        for (i, part) in parts.iter().enumerate() {
            if i > 0 {
                spans.push(" → ".dark_gray());
            }
            let name = scripts::stem(&part.script).to_owned();
            spans.push(match part.status {
                PartStatus::Waiting => format!("○ {name}").dark_gray(),
                PartStatus::Running { since } => {
                    format!("{} {name} {}", self.spinner(), view::duration(since.elapsed()))
                        .yellow()
                }
                PartStatus::Done { took } => format!("✓ {name} {}", view::duration(took)).green(),
                PartStatus::Failed { code: Some(code), took } => {
                    format!("✗ {name} exit {code} {}", view::duration(took)).red()
                }
                PartStatus::Failed { code: None, took } => {
                    format!("✗ {name} {}", view::duration(took)).red()
                }
                PartStatus::Stopped { took } => {
                    format!("■ {name} {}", view::duration(took)).dark_gray()
                }
                PartStatus::Skipped => format!("– {name}").dark_gray(),
            });
        }
        Line::from(spans)
    }

    /// With a collection under the cursor: its parameters, its tasks and how they are.
    fn render_collection(&self, frame: &mut Frame, area: Rect) {
        let Some(Row::Collection(c)) = self.selected() else {
            let block = self.block(Pane::Output).title(" ttr ");
            let text = vec![
                Line::from("ttr runs your console tasks side by side."),
                Line::default(),
                Line::from(vec!["a".yellow(), "      in Files: make a script".into()]),
                Line::from(vec!["A".yellow(), "      in Tasks: add a collection".into()]),
                Line::from(vec!["a".yellow(), "      in Tasks: add a script to it".into()]),
                Line::from(vec![
                    "r".yellow(),
                    "      run the task, or the whole collection".into(),
                ]),
                Line::from(vec!["Space".yellow(), "  what the leader key offers".into()]),
                Line::from(vec!["?".yellow(), "      every key".into()]),
                Line::from(vec!["F1".yellow(), "     how it all works".into()]),
                Line::default(),
                Line::from(format!("Files are in {}", self.place.dir.display()).dark_gray()),
            ];
            return frame.render_widget(Paragraph::new(text).block(block), area);
        };
        let collection = &self.model.collections[c];
        let block = self
            .block(Pane::Output)
            .title(Line::from(vec![" ".into(), collection.name().to_owned().bold(), " ".into()]))
            .title_bottom(
                " r runs all of it · s stops it · a adds a script · e parameters · v variables "
                    .dark_gray(),
            );
        let inner = block.inner(area);
        frame.render_widget(block, area);
        let mut lines = Vec::new();
        let dir = if collection.def.dir.is_empty() { "—" } else { &collection.def.dir };
        let width = usize::from(inner.width).saturating_sub(24);
        let env = crate::env::summary(&collection.def.env, width);
        lines.push(Line::from(vec!["directory ".dark_gray(), dir.to_owned().into()]));
        if !env.is_empty() {
            let more = "  v shows them".dark_gray();
            lines.push(Line::from(vec!["env       ".dark_gray(), env.into(), more]));
        }
        lines.push(Line::default());
        let name_width = collection.tasks.iter().map(|t| text_width(t.name())).max().unwrap_or(0);
        for task in &collection.tasks {
            let mut own = Vec::new();
            if !task.def.dir.is_empty() {
                own.push(format!("dir {}", task.def.dir));
            }
            match task.def.env.len() {
                0 => {}
                1 => own.push(env_line(&task.def.env)),
                n => own.push(format!("{n} variables")),
            }
            let own =
                if own.is_empty() { String::new() } else { format!("  [{}]", own.join(", ")) };
            lines.push(Line::from(vec![
                self.mark(task.status),
                " ".into(),
                fit(task.name(), name_width, false).bold(),
                "  ".into(),
                Self::status_text(task),
                "  ".into(),
                task.def.script.clone().cyan(),
                own.dark_gray(),
            ]));
        }
        if collection.tasks.is_empty() {
            lines.push(Line::from("No tasks yet: a adds a script.".dark_gray()));
        }
        frame.render_widget(Paragraph::new(lines), inner);
    }

    fn render_status(&self, frame: &mut Frame, area: Rect) {
        let prompt = |frame: &mut Frame, label: String, input: &TextInput| {
            let width = u16::try_from(text_width(&label)).unwrap_or(u16::MAX).min(area.width);
            frame.render_widget(Paragraph::new(label), area);
            let rest = Rect { x: area.x + width, width: area.width - width, ..area };
            input.render(frame, rest, None, "", true);
        };
        let line = match &self.mode {
            Mode::Prompt(PromptFor::NewScript(folder), input) => {
                let at = if folder.is_empty() { String::new() } else { format!(" in {folder}/") };
                return prompt(frame, format!(" New script{at} (dir/ makes a folder): "), input);
            }
            Mode::Prompt(PromptFor::RenameScript(path), input) => {
                return prompt(frame, format!(" Rename {path} to: "), input);
            }
            Mode::Prompt(PromptFor::DuplicateScript(path), input) => {
                return prompt(frame, format!(" Copy {path} as: "), input);
            }
            Mode::Prompt(PromptFor::Rename(_), input) => {
                return prompt(frame, " Rename to: ".into(), input);
            }
            Mode::Search(input) => return prompt(frame, "/".into(), input),
            Mode::Confirm(ConfirmFor::Delete(key)) => {
                let what = match key {
                    Key::Collection(name) => format!("the collection {name}; its scripts stay"),
                    Key::Task(collection, name) => {
                        format!("{collection}/{name} from the collection; its script stays")
                    }
                };
                Line::from(format!(" Delete {what}? y/n").yellow())
            }
            Mode::Confirm(ConfirmFor::DeleteScript(path)) => {
                let users = self.model.users_of(path).len();
                let used =
                    if users > 0 { format!(", which {users} tasks run") } else { String::new() };
                Line::from(format!(" Delete {path}{used}? y/n").yellow())
            }
            Mode::Confirm(ConfirmFor::EditRunning(_, others)) => {
                let who = match &others[..] {
                    [one] => format!("{one} runs"),
                    many => format!("{} run", many.join(", ")),
                };
                Line::from(format!(" {who} this script: edit it anyway? y/n").yellow())
            }
            Mode::Confirm(ConfirmFor::Quit) => {
                let n = self.running_count();
                Line::from(format!(" {n} running: stop them and quit? y/n").yellow())
            }
            Mode::Leader(_) => Line::from(" <leader> ".black().on_yellow()),
            Mode::Window(count) => {
                let count = count.map(|n| format!("{n} ")).unwrap_or_default();
                Line::from(format!(" ^W {count}").black().on_yellow())
            }
            Mode::Command(_) => Line::from(" Tab take · Enter run · Esc close".dark_gray()),
            _ => {
                let editor_prompt = self
                    .editing
                    .as_ref()
                    .filter(|_| self.focus == Pane::Editor)
                    .and_then(|e| e.editor.prompt());
                if let Some((first, input)) = editor_prompt {
                    return prompt(frame, first.to_string(), input);
                }
                match &self.message {
                    Some(Message { text, error: true }) => Line::from(format!(" {text}").red()),
                    Some(Message { text, error: false }) => Line::from(format!(" {text}")),
                    None => self.summary(),
                }
            }
        };
        frame.render_widget(Clear, area);
        frame.render_widget(Paragraph::new(line), area);
    }

    /// How the tasks are, and what the keys of this window do.
    fn summary(&self) -> Line<'static> {
        let (mut running, mut done, mut failed) = (0, 0, 0);
        for (_, _, task) in self.model.tasks() {
            match task.status {
                Status::Running { .. } => running += 1,
                Status::Done { .. } => done += 1,
                Status::Failed { .. } => failed += 1,
                _ => {}
            }
        }
        // The mode, as in tbd: viewing (NORMAL) everywhere but where the editor edits or
        // selects. The window in focus is the one with the cyan border.
        let mode = match self.focus {
            Pane::Editor => self.editing.as_ref().map(|e| e.editor.mode()),
            _ => None,
        };
        // A selection in the output is a visual mode too.
        let selecting = match self.focus {
            Pane::Output => {
                self.shown().and_then(|(c, t)| self.model.collections[c].tasks[t].selection)
            }
            _ => None,
        };
        let badge = match (mode, selecting.map(|s| s.kind)) {
            (Some(EditorMode::Insert), _) => " INSERT ".black().on_green(),
            (Some(EditorMode::Visual), _) | (_, Some(SelectionKind::Chars)) => {
                " VISUAL ".black().on_magenta()
            }
            (Some(EditorMode::VisualLine), _) | (_, Some(SelectionKind::Lines)) => {
                " V-LINE ".black().on_magenta()
            }
            (_, Some(SelectionKind::Block)) => " V-BLOCK ".black().on_magenta(),
            _ => " NORMAL ".black().on_cyan(),
        };
        let mut spans = vec![badge, " ".into()];
        // The spinner only turns while something runs.
        spans.push(if running > 0 {
            format!("{} {running} running", self.spinner()).yellow()
        } else {
            "nothing running".dark_gray()
        });
        spans.push(format!("  ✓ {done}").green());
        spans.push(format!("  ✗ {failed}").red());
        let hint = match self.focus {
            Pane::Tasks => "  │ r run · s stop · Enter script · e params · v vars · a add · ? keys",
            Pane::Files => "  │ Enter edit · a new · c add to a collection · n rename · D delete",
            Pane::Editor if self.editing.as_ref().is_some_and(|e| e.completion.is_some()) => {
                "  │ Tab Enter take it · Ctrl+n Ctrl+p (Ctrl+j Ctrl+k) choose · Esc closes the list"
            }
            Pane::Editor if self.available("run") => {
                "  │ vim · Space s v block · Space s s save as · Space r run · :close"
            }
            Pane::Editor => {
                "  │ vim · Space s v block · Space s s save as · in no task: c in Files adds it"
            }
            Pane::Output => {
                "  │ h j k l w b move · v V Ctrl+v select · y copy · Y all · G follow · / search"
            }
        };
        spans.push(hint.dark_gray());
        Line::from(spans)
    }

    /// What `Ctrl+w` offers, at the bottom right.
    fn render_window_keys(&self, frame: &mut Frame, area: Rect, count: Option<u16>) {
        let count = count.map(|n| format!(" {n}")).unwrap_or_default();
        let title = format!(" Ctrl+w{count} ");
        let keys_width = WINDOW_KEYS.iter().map(|(k, _)| text_width(k)).max().unwrap_or(0);
        let texts_width = WINDOW_KEYS.iter().map(|(_, t)| text_width(t)).max().unwrap_or(0);
        let wanted = keys_width + texts_width + 5;
        let width = u16::try_from(wanted).unwrap_or(u16::MAX).min(area.width);
        let height = u16::try_from(WINDOW_KEYS.len() + 2).unwrap_or(u16::MAX).min(area.height);
        let popup = Rect { x: area.right() - width, y: area.bottom() - height, width, height };
        frame.render_widget(Clear, popup);
        let lines: Vec<Line> = WINDOW_KEYS
            .iter()
            .map(|(keys, text)| {
                Line::from(vec![
                    format!("{keys:<keys_width$}").yellow(),
                    " → ".dark_gray(),
                    (*text).into(),
                ])
            })
            .collect();
        let block = Block::bordered().title(title).border_style(Style::new().fg(Color::Yellow));
        frame.render_widget(Paragraph::new(lines).block(block), popup);
    }

    /// What comes after the keys pressed so far, at the bottom right.
    fn render_leader(&self, frame: &mut Frame, area: Rect, path: &[char]) {
        let Some(group) = group_at(path) else {
            return;
        };
        let keys: String = path.iter().map(|k| format!(" {k}")).collect();
        let title = format!(" Space{keys} ");
        let rows: Vec<(String, String, bool)> = group
            .iter()
            .filter(|binding| self.binding_available(binding))
            .map(|binding| {
                let is_group = matches!(binding.target, Target::Group(_));
                let label =
                    if is_group { format!("+{}", binding.label) } else { binding.label.to_owned() };
                (binding.key.to_string(), label, is_group)
            })
            .collect();
        let keys_width = rows.iter().map(|r| text_width(&r.0)).max().unwrap_or(0);
        let label_width = rows.iter().map(|r| text_width(&r.1)).max().unwrap_or(0);
        let wanted = (keys_width + label_width + 5).max(text_width(&title) + 4);
        let width = u16::try_from(wanted).unwrap_or(u16::MAX).min(area.width);
        let height = u16::try_from(rows.len() + 2).unwrap_or(u16::MAX).min(area.height);
        let popup = Rect { x: area.right() - width, y: area.bottom() - height, width, height };
        frame.render_widget(Clear, popup);
        let lines: Vec<Line> = rows
            .iter()
            .map(|(keys, text, is_group)| {
                let text = if *is_group { text.clone().cyan() } else { text.clone().into() };
                Line::from(vec![format!("{keys:<keys_width$}").yellow(), " → ".dark_gray(), text])
            })
            .collect();
        let block = Block::bordered().title(title).border_style(Style::new().fg(Color::Yellow));
        frame.render_widget(Paragraph::new(lines).block(block), popup);
    }
}

/// Whether a key in the editor's normal or visual mode changes the text.
fn edits(key: &KeyEvent) -> bool {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    match key.code {
        KeyCode::Char('z' | 'y' | 'r') if ctrl => true,
        KeyCode::Char(c) if !ctrl => "iaoOIAsScCxXdDpPrRJu<>~U".contains(c),
        KeyCode::Delete => true,
        _ => false,
    }
}

/// The block of lines around a byte offset: the lines between empty ones, without the last
/// line break. `None` on an empty line.
fn block_at(text: &str, at: usize) -> Option<(usize, usize)> {
    let at = at.min(text.len());
    let mut lines = Vec::new();
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        lines.push((offset, line));
        offset += line.len();
    }
    let here = lines.iter().rposition(|(start, _)| *start <= at)?;
    let blank = |i: usize| lines[i].1.trim().is_empty();
    if blank(here) {
        return None;
    }
    let mut first = here;
    while first > 0 && !blank(first - 1) {
        first -= 1;
    }
    let mut last = here;
    while last + 1 < lines.len() && !blank(last + 1) {
        last += 1;
    }
    let end = lines[last].0 + lines[last].1.trim_end_matches(['\n', '\r']).len();
    Some((lines[first].0, end))
}

/// `name 2`, or the next number not taken; a name ending in a number goes on from it.
fn numbered(name: &str, taken: &[&str]) -> String {
    let base = match name.rsplit_once(' ') {
        Some((base, n)) if !base.is_empty() && n.parse::<u32>().is_ok() => base,
        _ => name,
    };
    (2..).map(|n| format!("{base} {n}")).find(|c| !taken.contains(&c.as_str())).expect("a number")
}

/// A marker line of a run with includes: notes how the part went, and says it in the output.
fn on_marker(parts: &mut [Part], line: &str) -> Option<String> {
    let Some(marker) = Marker::parse(line) else {
        return Some(line.trim_start_matches(MARK).to_owned());
    };
    match marker {
        Marker::Start(i) => {
            let part = parts.get_mut(i)?;
            part.status = PartStatus::Running { since: Instant::now() };
            Some(format!("\x1b[36m── {} ──\x1b[0m", part.script))
        }
        Marker::End(i, code) => {
            let part = parts.get_mut(i)?;
            let took = match part.status {
                PartStatus::Running { since } => since.elapsed(),
                _ => Duration::ZERO,
            };
            if code == 0 {
                part.status = PartStatus::Done { took };
                None
            } else {
                part.status = PartStatus::Failed { code: Some(code), took };
                Some(format!(
                    "\x1b[31m✗ {} failed: exit {code}; the rest doesn't run\x1b[0m",
                    part.script
                ))
            }
        }
    }
}

/// Colors for a script: the header's settings, and comments.
fn highlight(text: &str) -> Vec<(usize, usize, Style)> {
    let mut spans = Vec::new();
    let mut at = 0;
    let mut in_header = true;
    for line in text.split_inclusive('\n') {
        let len = line.chars().count();
        let trimmed = line.trim();
        let indent = line.chars().take_while(|c| c.is_whitespace()).count();
        let end = at + line.trim_end().chars().count();
        if trimmed.starts_with('#') {
            let comment = trimmed.trim_start_matches('#').trim_start();
            let setting = ["dir:", "env:", "include:"].iter().any(|key| comment.starts_with(key));
            let style = if in_header && setting {
                Style::new().fg(Color::Cyan)
            } else {
                Style::new().fg(Color::DarkGray)
            };
            spans.push((at + indent, end, style));
        } else if !trimmed.is_empty() {
            in_header = false;
        }
        at += len;
    }
    spans
}

#[cfg(test)]
mod tests;
