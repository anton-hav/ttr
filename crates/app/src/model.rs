//! The collections as ttr holds them while it runs: their items, each with its run. The files
//! are read again often, so rows are found by name, not kept by index.

use std::{
    path::Path,
    time::{Duration, Instant},
};

use ttr_core::{CollectionDef, Collections, Exit, ItemDef, Output, ScriptDir, resolve_dir};

/// How a task's last run went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Idle,
    Running { since: Instant },
    Done { took: Duration },
    Failed { exit: Option<Exit>, took: Duration },
    Stopped { took: Duration },
}

impl Status {
    pub fn is_running(self) -> bool {
        matches!(self, Status::Running { .. })
    }
}

/// How a part of a run went: an included script, or the script itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartStatus {
    Waiting,
    Running {
        since: Instant,
    },
    Done {
        took: Duration,
    },
    Failed {
        code: Option<i32>,
        took: Duration,
    },
    Stopped {
        took: Duration,
    },
    /// It didn't run, as a part before it failed or the run was stopped.
    Skipped,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub script: String,
    pub status: PartStatus,
}

/// An item of a collection, with its run.
#[derive(Debug)]
pub struct Task {
    pub def: ItemDef,
    /// The script as last read; empty if it is missing.
    pub text: String,
    pub missing: bool,
    pub status: Status,
    pub output: Output,
    /// The parts of the run, if the script includes others.
    pub parts: Vec<Part>,
    /// The id of the current run, so events of an earlier one are told apart.
    pub run: Option<u64>,
    pub pid: Option<u32>,
    /// When a stop was asked for: past the timeout it is killed.
    pub stopping: Option<Instant>,
    /// The output view: the first line shown, or `None` to follow the end.
    pub top: Option<usize>,
    /// The output's cursor: line and column; `None` at the end, following it.
    pub cursor: Option<(usize, usize)>,
    pub selection: Option<crate::view::Selection>,
    /// The first column shown when lines aren't wrapped.
    pub left: usize,
    /// The folder of the last run, for the output's title.
    pub ran_in: Option<String>,
    /// Run it again once the stop ends it.
    pub restart: bool,
    /// The script of the collection's `package.json` it runs, if it is one of those, not an item.
    pub package: Option<String>,
}

impl Task {
    pub fn new(def: ItemDef, max_lines: usize) -> Self {
        Self {
            def,
            text: String::new(),
            missing: false,
            status: Status::Idle,
            output: Output::new(max_lines),
            parts: Vec::new(),
            run: None,
            pid: None,
            stopping: None,
            top: None,
            cursor: None,
            selection: None,
            left: 0,
            ran_in: None,
            restart: false,
            package: None,
        }
    }

    /// A task for a script of `package.json`, named `name`.
    pub fn package(script: &str, name: String, max_lines: usize) -> Self {
        let def = ItemDef { name, ..ItemDef::default() };
        Self { package: Some(script.to_owned()), ..Self::new(def, max_lines) }
    }

    pub fn name(&self) -> &str {
        self.def.name()
    }

    /// Reads the script again; a `package.json` script is read by [`Model::read_packages`].
    pub fn read(&mut self, scripts: &ScriptDir) {
        if self.package.is_some() {
            return;
        }
        match scripts.read(&self.def.script) {
            Ok(text) => (self.text, self.missing) = (text, false),
            Err(_) => (self.text, self.missing) = (String::new(), true),
        }
    }

    fn has_run(&self) -> bool {
        self.status != Status::Idle || !self.output.is_empty()
    }

    /// Takes the run of `old`, keeping its own definition and text.
    fn take_run(&mut self, old: Task) {
        let def = std::mem::take(&mut self.def);
        let text = std::mem::take(&mut self.text);
        let missing = self.missing;
        let package = self.package.take();
        *self = Task { def, text, missing, package, ..old };
    }
}

#[derive(Debug)]
pub struct Collection {
    /// Its settings; its items are `tasks`.
    pub def: CollectionDef,
    pub tasks: Vec<Task>,
    pub open: bool,
}

impl Collection {
    pub fn name(&self) -> &str {
        &self.def.name
    }

    pub fn running(&self) -> usize {
        self.tasks.iter().filter(|t| t.status.is_running()).count()
    }

    pub fn failed(&self) -> usize {
        self.tasks.iter().filter(|t| matches!(t.status, Status::Failed { .. })).count()
    }
}

/// A row of the tasks window, by index: valid until the collections are read again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    Collection(usize),
    Task(usize, usize),
}

impl Row {
    pub fn collection(self) -> usize {
        match self {
            Row::Collection(c) | Row::Task(c, _) => c,
        }
    }
}

/// A row by name, which stays the same when the collections are read again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Key {
    Collection(String),
    Task(String, String),
}

#[derive(Debug, Default)]
pub struct Model {
    pub collections: Vec<Collection>,
}

impl Model {
    pub fn load(defs: Collections, scripts: &ScriptDir, max_lines: usize) -> Self {
        let collections = defs
            .collections
            .into_iter()
            .map(|mut def| {
                let tasks = std::mem::take(&mut def.items)
                    .into_iter()
                    .map(|item| {
                        let mut task = Task::new(item, max_lines);
                        task.read(scripts);
                        task
                    })
                    .collect();
                Collection { def, tasks, open: true }
            })
            .collect();
        Self { collections }
    }

    /// The collections as they are saved.
    pub fn defs(&self) -> Collections {
        Collections {
            collections: self
                .collections
                .iter()
                .map(|c| CollectionDef {
                    items: c
                        .tasks
                        .iter()
                        .filter(|t| t.package.is_none())
                        .map(|t| t.def.clone())
                        .collect(),
                    ..c.def.clone()
                })
                .collect(),
        }
    }

    /// Reads every script again.
    pub fn read_scripts(&mut self, scripts: &ScriptDir) {
        for collection in &mut self.collections {
            for task in &mut collection.tasks {
                task.read(scripts);
            }
        }
    }

    /// Makes the tasks of each collection's chosen `package.json` scripts follow the file in its
    /// folder, against `base`: after the items, in the order chosen, each keeping its run. A
    /// script no longer chosen goes, unless it runs; one gone from the file is marked missing.
    pub fn read_packages(&mut self, base: &Path, max_lines: usize) {
        for collection in &mut self.collections {
            let dir = resolve_dir(&collection.def.dir, base);
            let found = if collection.def.package.is_empty() {
                Vec::new()
            } else {
                crate::package::scripts(&dir)
            };
            let (mut old, items): (Vec<Task>, Vec<Task>) = std::mem::take(&mut collection.tasks)
                .into_iter()
                .partition(|t| t.package.is_some());
            collection.tasks = items;
            for script in &collection.def.package {
                // An item of the same name keeps it.
                let taken = collection.tasks.iter().any(|t| t.name() == script);
                let name = if taken { format!("{script} (package.json)") } else { script.clone() };
                let mut task = match old.iter().position(|t| t.package.as_ref() == Some(script)) {
                    Some(i) => old.remove(i),
                    None => Task::package(script, name.clone(), max_lines),
                };
                task.def.name = name;
                task.text = crate::package::command(&dir, script);
                task.missing = !found.iter().any(|(name, _)| name == script);
                collection.tasks.push(task);
            }
            collection.tasks.extend(old.into_iter().filter(|t| t.status.is_running()));
        }
    }

    /// The rows as shown: closed collections without their items.
    pub fn rows(&self) -> Vec<Row> {
        let mut rows = Vec::new();
        for (c, collection) in self.collections.iter().enumerate() {
            rows.push(Row::Collection(c));
            if collection.open {
                rows.extend((0..collection.tasks.len()).map(|t| Row::Task(c, t)));
            }
        }
        rows
    }

    pub fn key(&self, row: Row) -> Key {
        match row {
            Row::Collection(c) => Key::Collection(self.collections[c].def.name.clone()),
            Row::Task(c, t) => Key::Task(
                self.collections[c].def.name.clone(),
                self.collections[c].tasks[t].name().to_owned(),
            ),
        }
    }

    pub fn row_of(&self, key: &Key) -> Option<Row> {
        match key {
            Key::Collection(name) => self.find_collection(name).ok().map(Row::Collection),
            Key::Task(collection, name) => {
                self.find(collection, name).map(|(c, t)| Row::Task(c, t))
            }
        }
    }

    pub fn find(&self, collection: &str, name: &str) -> Option<(usize, usize)> {
        let c = self.find_collection(collection).ok()?;
        let t = self.collections[c].tasks.iter().position(|t| t.name() == name)?;
        Some((c, t))
    }

    pub fn task(&self, c: usize, t: usize) -> Option<&Task> {
        self.collections.get(c)?.tasks.get(t)
    }

    pub fn task_mut(&mut self, c: usize, t: usize) -> Option<&mut Task> {
        self.collections.get_mut(c)?.tasks.get_mut(t)
    }

    pub fn tasks(&self) -> impl Iterator<Item = (usize, usize, &Task)> {
        self.collections
            .iter()
            .enumerate()
            .flat_map(|(c, coll)| coll.tasks.iter().enumerate().map(move |(t, task)| (c, t, task)))
    }

    /// The task whose run this is.
    pub fn find_run(&self, run: u64) -> Option<(usize, usize)> {
        self.tasks().find(|(_, _, task)| task.run == Some(run)).map(|(c, t, _)| (c, t))
    }

    /// `collection/item`.
    pub fn full_name(&self, c: usize, t: usize) -> String {
        format!("{}/{}", self.collections[c].def.name, self.collections[c].tasks[t].name())
    }

    /// Every task as `collection/item`, for completion.
    pub fn task_names(&self) -> Vec<String> {
        self.tasks().map(|(c, t, _)| self.full_name(c, t)).collect()
    }

    /// A task by `collection/item`, or by its name alone if only one item has it.
    pub fn find_task(&self, name: &str) -> Result<(usize, usize), String> {
        let name = name.trim();
        if let Some((collection, item)) = name.rsplit_once('/') {
            return self.find(collection, item).ok_or_else(|| format!("no task {name}"));
        }
        let found: Vec<(usize, usize)> =
            self.tasks().filter(|(_, _, t)| t.name() == name).map(|(c, t, _)| (c, t)).collect();
        match found[..] {
            [one] => Ok(one),
            [] => Err(format!("no task {name}")),
            _ => Err(format!("{name} is in more than one collection: say which, as coll/{name}")),
        }
    }

    pub fn find_collection(&self, name: &str) -> Result<usize, String> {
        let name = name.trim();
        self.collections
            .iter()
            .position(|c| c.def.name == name)
            .ok_or_else(|| format!("no collection {name}"))
    }

    /// The items that run a script, as `collection/item`.
    pub fn users_of(&self, script: &str) -> Vec<(usize, usize)> {
        self.tasks().filter(|(_, _, t)| t.def.script == script).map(|(c, t, _)| (c, t)).collect()
    }

    /// Follows a script renamed or moved: the items go on running it under its new path.
    pub fn script_renamed(&mut self, from: &str, to: &str) -> bool {
        let mut changed = false;
        for collection in &mut self.collections {
            for task in &mut collection.tasks {
                let script = &task.def.script;
                let new = if script == from {
                    Some(to.to_owned())
                } else {
                    script.strip_prefix(&format!("{from}/")).map(|rest| format!("{to}/{rest}"))
                };
                if let Some(new) = new {
                    // An item named after its script keeps its name.
                    let old_stem = ttr_core::scripts::stem(&task.def.script);
                    if task.def.name.is_empty() && old_stem != ttr_core::scripts::stem(&new) {
                        task.def.name = old_stem.to_owned();
                    }
                    task.def.script = new;
                    changed = true;
                }
            }
        }
        changed
    }

    /// Takes over the runs and open state of `old`, read before. A running task that is gone
    /// stays until it ends, so it can still be stopped.
    pub fn adopt(&mut self, old: Model) {
        for collection in old.collections {
            let name = collection.def.name.clone();
            if let Ok(c) = self.find_collection(&name) {
                self.collections[c].open = collection.open;
            }
            for task in collection.tasks {
                if !task.has_run() {
                    continue;
                }
                if let Some((c, t)) = self.find(&name, task.name()) {
                    self.collections[c].tasks[t].take_run(task);
                    continue;
                }
                if !task.status.is_running() {
                    continue;
                }
                let c = match self.find_collection(&name) {
                    Ok(c) => c,
                    Err(_) => {
                        let def = CollectionDef { items: Vec::new(), ..collection.def.clone() };
                        self.collections.push(Collection { def, tasks: Vec::new(), open: true });
                        self.collections.len() - 1
                    }
                };
                self.collections[c].tasks.push(task);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(script: &str) -> ItemDef {
        ItemDef { script: script.into(), ..ItemDef::default() }
    }

    fn defs() -> Collections {
        Collections {
            collections: vec![
                CollectionDef {
                    name: "web".into(),
                    items: vec![item("web/dev.sh"), item("web/build.sh")],
                    ..CollectionDef::default()
                },
                CollectionDef {
                    name: "api".into(),
                    items: vec![
                        item("api/dev.sh"),
                        ItemDef { name: "seed".into(), ..item("db/run.sh") },
                    ],
                    ..CollectionDef::default()
                },
            ],
        }
    }

    fn scripts() -> (tempfile::TempDir, ScriptDir) {
        let dir = tempfile::tempdir().unwrap();
        let scripts = ScriptDir::new(dir.path().to_owned());
        scripts.write("web/dev.sh", "npm run dev\n").unwrap();
        (dir, scripts)
    }

    #[test]
    fn loads_items_with_their_scripts() {
        let (_dir, scripts) = scripts();
        let mut m = Model::load(defs(), &scripts, 100);
        assert_eq!(m.rows().len(), 6);
        assert_eq!(m.collections[0].tasks[0].text, "npm run dev\n");
        assert!(m.collections[0].tasks[1].missing);
        m.collections[0].open = false;
        assert_eq!(m.rows()[..2], [Row::Collection(0), Row::Collection(1)]);
        assert_eq!(m.defs(), defs());
    }

    #[test]
    fn finds_tasks_by_full_or_unique_name() {
        let (_dir, scripts) = scripts();
        let m = Model::load(defs(), &scripts, 100);
        assert_eq!(m.find_task("api/dev"), Ok((1, 0)));
        assert_eq!(m.find_task("seed"), Ok((1, 1)));
        assert!(m.find_task("dev").unwrap_err().contains("more than one"));
        assert_eq!(m.task_names()[3], "api/seed");
        assert_eq!(m.users_of("web/dev.sh"), [(0, 0)]);
    }

    #[test]
    fn follows_renamed_scripts_keeping_item_names() {
        let (_dir, scripts) = scripts();
        let mut m = Model::load(defs(), &scripts, 100);
        assert!(m.script_renamed("web/dev.sh", "web/serve.sh"));
        assert_eq!(m.collections[0].tasks[0].def.script, "web/serve.sh");
        assert_eq!(m.collections[0].tasks[0].name(), "dev");
        assert!(m.script_renamed("web", "site"));
        assert_eq!(m.collections[0].tasks[1].def.script, "site/build.sh");
        assert_eq!(m.collections[0].tasks[1].def.name, "");
        assert!(!m.script_renamed("nothing.sh", "x.sh"));
    }

    #[test]
    fn reading_again_keeps_runs_and_open_state() {
        let (_dir, scripts) = scripts();
        let mut old = Model::load(defs(), &scripts, 100);
        old.collections[0].tasks[0].status = Status::Running { since: Instant::now() };
        old.collections[0].tasks[0].run = Some(5);
        old.collections[1].tasks[1].status = Status::Running { since: Instant::now() };
        old.collections[1].tasks[1].run = Some(6);
        old.collections[1].open = false;
        let mut changed = defs();
        changed.collections[1].items.pop();
        let mut new = Model::load(changed, &scripts, 100);
        new.adopt(old);
        assert_eq!(new.find_run(5), Some((0, 0)));
        assert!(!new.collections[1].open);
        // A running task that is gone stays until it ends.
        assert_eq!(new.find_run(6), new.find("api", "seed"));
    }
}
