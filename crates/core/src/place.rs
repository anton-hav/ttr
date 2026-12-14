//! Where ttr keeps its files: the data directory. `TTR_DIR` if set, else the one the user chose
//! (named in `location.toml` in the config folder), else the default: `~/.local/share/ttr` on
//! Linux, `%APPDATA%\ttr\data` on Windows.

use std::{
    fs,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::{
    Store,
    collections::{CollectionDef, Collections, ItemDef},
    scripts::{self, ScriptDir},
    store::{Error, Result, write_atomically},
    taskfile,
};

pub const SETTINGS_FILE: &str = "config.toml";
pub const COLLECTIONS_FILE: &str = "collections.toml";
pub const SCRIPTS_DIR: &str = "scripts";
/// Where a version before kept tasks: a folder per collection, settings in the scripts.
const OLD_TASKS_DIR: &str = "tasks";
const LOCATION_FILE: &str = "location.toml";
/// Where the first version kept the collections, commands and all, in the config folder.
const LEGACY_COLLECTIONS: &str = "collections.toml";

/// Everything ttr keeps in the data directory. Nothing else there is its to move.
const OWN_FILES: [&str; 5] =
    [SETTINGS_FILE, COLLECTIONS_FILE, SCRIPTS_DIR, LAYOUT_FILE, OLD_TASKS_DIR];
/// The window sizes, kept by the app.
const LAYOUT_FILE: &str = "layout.toml";

/// What decided where the files are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// `TTR_DIR`.
    Env,
    /// The user's choice, in `location.toml`.
    Chosen,
    Default,
}

impl Source {
    pub fn describe(self) -> &'static str {
        match self {
            Source::Env => "set by TTR_DIR",
            Source::Chosen => "chosen",
            Source::Default => "the default",
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct LocationFile {
    data_dir: PathBuf,
}

#[derive(Debug)]
pub struct Place {
    pub dir: PathBuf,
    pub source: Source,
    /// The config folder: `location.toml`, and what older versions kept.
    config: PathBuf,
    default: PathBuf,
}

impl Place {
    pub fn find() -> Result<Self> {
        let dirs = directories::ProjectDirs::from("", "", "ttr").ok_or(Error::NoHome)?;
        let env = std::env::var_os("TTR_DIR").filter(|dir| !dir.is_empty()).map(PathBuf::from);
        Self::resolve(env, dirs.config_dir().to_owned(), dirs.data_dir().to_owned())
    }

    /// The place with these config and default folders, ignoring `TTR_DIR`: for tests.
    pub fn with_dirs(config: PathBuf, default: PathBuf) -> Result<Self> {
        Self::resolve(None, config, default)
    }

    fn resolve(env: Option<PathBuf>, config: PathBuf, default: PathBuf) -> Result<Self> {
        if let Some(dir) = env {
            return Ok(Self { dir, source: Source::Env, config, default });
        }
        let location = config.join(LOCATION_FILE);
        match fs::read_to_string(&location) {
            Ok(text) => {
                let chosen: LocationFile =
                    toml::from_str(&text).map_err(|e| Error::Parse(location.clone(), e))?;
                Ok(Self { dir: chosen.data_dir, source: Source::Chosen, config, default })
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                Ok(Self { dir: default.clone(), source: Source::Default, config, default })
            }
            Err(e) => Err(Error::Io(location, e)),
        }
    }

    pub fn default_dir(&self) -> &Path {
        &self.default
    }

    pub fn scripts(&self) -> ScriptDir {
        ScriptDir::new(self.dir.join(SCRIPTS_DIR))
    }

    pub fn collections_file(&self) -> PathBuf {
        self.dir.join(COLLECTIONS_FILE)
    }

    pub fn settings_file(&self) -> PathBuf {
        self.dir.join(SETTINGS_FILE)
    }

    /// Nothing says where the files go and there are none yet, nor older ones to bring over:
    /// the first start, which asks.
    pub fn is_first_start(&self) -> bool {
        self.source == Source::Default
            && !has_files(&self.dir)
            && !self.config.join(LEGACY_COLLECTIONS).exists()
    }

    /// Keeps the files in `dir` from now on.
    pub fn choose(&mut self, dir: PathBuf) -> Result<()> {
        let text = toml::to_string_pretty(&LocationFile { data_dir: dir.clone() })?;
        write_atomically(&self.config.join(LOCATION_FILE), &text)?;
        self.dir = dir;
        self.source = Source::Chosen;
        Ok(())
    }

    /// Moves the files to `to`, which is where they are kept from now on. What is there already
    /// stays, and so does what couldn't move; the result says so.
    pub fn move_to(&mut self, to: PathBuf) -> std::result::Result<String, String> {
        if self.source == Source::Env {
            return Err("TTR_DIR is set, and it decides where the files are".into());
        }
        if same_dir(&self.dir, &to) {
            return Err(format!("the files are in {} already", to.display()));
        }
        fs::create_dir_all(&to).map_err(|e| format!("can't create {}: {e}", to.display()))?;
        let notice = move_files(&self.dir, &to);
        let from = std::mem::replace(&mut self.dir, to.clone());
        self.choose(to.clone()).map_err(|e| e.to_string())?;
        Ok(notice.unwrap_or_else(|| {
            format!(
                "nothing to move from {}: the files are kept in {} now",
                from.display(),
                to.display()
            )
        }))
    }

    /// Brings over what older versions kept: the settings in the config folder; the first
    /// version's collections file there, whose commands become scripts; and the tasks folder of
    /// the version before, whose scripts move to the scripts folder and whose `# dir:` and
    /// `# env:` go to the items. Says what it did, if anything.
    pub fn bring_over_legacy(&self) -> Option<String> {
        let mut said = Vec::new();
        if !same_dir(&self.config, &self.dir) {
            let (old, new) = (self.config.join(SETTINGS_FILE), self.settings_file());
            if old.exists() && !new.exists() {
                let moved = fs::create_dir_all(&self.dir).and_then(|()| move_path(&old, &new));
                if moved.is_ok() {
                    said.push(format!("settings moved to {}", new.display()));
                }
            }
        }
        let mut found = Collections::default();
        let legacy = self.config.join(LEGACY_COLLECTIONS);
        if legacy.exists() {
            match import_commands(&legacy, &self.scripts()) {
                Ok(collections) => {
                    let mut done = legacy.as_os_str().to_owned();
                    done.push(".imported");
                    let _ = fs::rename(&legacy, &done);
                    said.push(format!("{} brought over", legacy.display()));
                    found.merge(collections);
                }
                Err(e) => said.push(format!("not brought over: {e}")),
            }
        }
        let old_tasks = self.dir.join(OLD_TASKS_DIR);
        if old_tasks.is_dir() {
            match import_task_files(&old_tasks, &self.scripts()) {
                Ok(collections) => {
                    let _ = fs::remove_dir_all(&old_tasks);
                    said.push(format!("tasks moved to {}", self.scripts().root().display()));
                    found.merge(collections);
                }
                Err(e) => said.push(format!("{} not moved: {e}", old_tasks.display())),
            }
        }
        if !found.collections.is_empty() {
            let file = self.collections_file();
            let saved = Collections::load(&file).and_then(|mut collections| {
                collections.merge(found);
                collections.save(&file)
            });
            if let Err(e) = saved {
                said.push(e.to_string());
            }
        }
        (!said.is_empty()).then(|| said.join("; "))
    }
}

/// The first version's collections: each command becomes a script, `collection/task.sh`, kept
/// if there is one already.
fn import_commands(file: &Path, scripts: &ScriptDir) -> std::result::Result<Collections, String> {
    let store = Store::load(file).map_err(|e| e.to_string())?;
    let mut collections = Collections::default();
    for old in store.collections {
        let mut collection = CollectionDef { name: old.name.clone(), ..CollectionDef::default() };
        for task in old.tasks {
            let script = scripts::checked(&format!("{}/{}.sh", old.name, task.name))?;
            if !scripts.exists(&script) {
                scripts.write(&script, &taskfile::render(&task.command))?;
            }
            collection.items.push(ItemDef {
                script,
                name: String::new(),
                dir: task.dir,
                env: task.env,
            });
        }
        collections.collections.push(collection);
    }
    Ok(collections)
}

/// The tasks folder of the version before: `web/dev.sh` is the script, and an item of the
/// collection `web`; tasks at its top go to a collection named `top`.
fn import_task_files(old: &Path, scripts: &ScriptDir) -> std::result::Result<Collections, String> {
    let mut found = Vec::new();
    walk(old, "", &mut found);
    found.sort();
    let mut collections = Collections::default();
    for path in found {
        let text = fs::read_to_string(old.join(&path)).map_err(|e| format!("{path}: {e}"))?;
        let header = taskfile::parse(&text);
        if !scripts.exists(&path) {
            scripts.write(&path, &taskfile::without_settings(&text))?;
        }
        let folder = path.rsplit_once('/').map_or("top", |(folder, _)| folder).to_owned();
        let item = ItemDef { script: path, name: String::new(), dir: header.dir, env: header.env };
        match collections.collections.iter_mut().find(|c| c.name == folder) {
            Some(collection) => collection.items.push(item),
            None => collections.collections.push(CollectionDef {
                name: folder,
                items: vec![item],
                ..CollectionDef::default()
            }),
        }
    }
    Ok(collections)
}

/// The `.sh` files under a folder, as paths relative to it.
fn walk(root: &Path, path: &str, found: &mut Vec<String>) {
    let Ok(read) = fs::read_dir(root.join(path)) else {
        return;
    };
    for entry in read.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let child = if path.is_empty() { name.clone() } else { format!("{path}/{name}") };
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            walk(root, &child, found);
        } else if name.ends_with(".sh") {
            found.push(child);
        }
    }
}

fn has_files(dir: &Path) -> bool {
    OWN_FILES.iter().any(|name| dir.join(name).exists())
}

fn same_dir(a: &Path, b: &Path) -> bool {
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// Moves ttr's files from `old` to `new`: what is there already stays, and what couldn't move
/// stays where it was. Says what needs the user's attention.
fn move_files(old: &Path, new: &Path) -> Option<String> {
    let mut left: Vec<&str> = Vec::new();
    let mut moved_any = false;
    for name in OWN_FILES {
        let (from, to) = (old.join(name), new.join(name));
        if !from.exists() {
            continue;
        }
        let moved =
            !to.exists() && fs::create_dir_all(new).is_ok() && move_path(&from, &to).is_ok();
        moved_any |= moved;
        if !moved {
            left.push(name);
        }
    }
    // Only if it is empty, as it may hold something else.
    let _ = fs::remove_dir(old);
    if !left.is_empty() {
        let names = left.join(", ");
        return Some(format!(
            "not moved to {}: {names}, still in {}",
            new.display(),
            old.display()
        ));
    }
    moved_any.then(|| format!("files moved from {} to {}", old.display(), new.display()))
}

/// A rename, or a copy when the two are on different filesystems. The original goes only after a
/// complete copy.
fn move_path(from: &Path, to: &Path) -> std::io::Result<()> {
    if fs::rename(from, to).is_ok() {
        return Ok(());
    }
    copy_path(from, to)?;
    if from.is_dir() { fs::remove_dir_all(from) } else { fs::remove_file(from) }
}

fn copy_path(from: &Path, to: &Path) -> std::io::Result<()> {
    if !from.is_dir() {
        return fs::copy(from, to).map(|_| ());
    }
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        copy_path(&entry.path(), &to.join(entry.file_name()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(dir: &Path) -> Place {
        Place::resolve(None, dir.join("config"), dir.join("data")).unwrap()
    }

    #[test]
    fn the_environment_wins_then_the_choice_then_the_default() {
        let dir = tempfile::tempdir().unwrap();
        let found = place(dir.path());
        assert_eq!(found.source, Source::Default);
        assert_eq!(found.dir, dir.path().join("data"));
        assert!(found.is_first_start());

        let mut found = place(dir.path());
        let chosen = dir.path().join("chosen");
        found.choose(chosen.clone()).unwrap();
        let found = place(dir.path());
        assert_eq!((found.dir.as_path(), found.source), (chosen.as_path(), Source::Chosen));

        let env = dir.path().join("env");
        let mut found =
            Place::resolve(Some(env.clone()), dir.path().join("config"), dir.path().join("data"))
                .unwrap();
        assert_eq!(found.source, Source::Env);
        assert!(found.move_to(dir.path().join("x")).unwrap_err().contains("TTR_DIR"));
    }

    #[test]
    fn moving_takes_the_files_and_the_choice_along() {
        let dir = tempfile::tempdir().unwrap();
        let mut found = place(dir.path());
        found.scripts().write("web/dev.sh", "npm run dev\n").unwrap();
        fs::write(found.settings_file(), "max_lines = 5\n").unwrap();
        assert!(found.move_to(dir.path().join("data")).unwrap_err().contains("already"));

        let to = dir.path().join("elsewhere").join("ttr");
        let said = found.move_to(to.clone()).unwrap();
        assert!(said.starts_with("files moved"), "{said}");
        assert_eq!(found.scripts().read("web/dev.sh").unwrap(), "npm run dev\n");
        assert!(to.join(SETTINGS_FILE).exists());
        assert!(!dir.path().join("data").exists());
        assert_eq!(place(dir.path()).dir, to);
    }

    #[test]
    fn what_is_there_already_stays() {
        let dir = tempfile::tempdir().unwrap();
        let (old, new) = (dir.path().join("old"), dir.path().join("new"));
        fs::create_dir_all(&old).unwrap();
        fs::create_dir_all(&new).unwrap();
        fs::write(old.join(SETTINGS_FILE), "old").unwrap();
        fs::write(new.join(SETTINGS_FILE), "new").unwrap();
        fs::write(old.join("not ours"), "stays").unwrap();
        let said = move_files(&old, &new).unwrap();
        assert!(said.starts_with("not moved"), "{said}");
        assert_eq!(fs::read_to_string(new.join(SETTINGS_FILE)).unwrap(), "new");
        assert_eq!(fs::read_to_string(old.join("not ours")).unwrap(), "stays");
    }

    #[test]
    fn brings_over_the_collections_file_and_settings() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("config");
        fs::create_dir_all(&config).unwrap();
        fs::write(config.join(SETTINGS_FILE), "max_lines = 7\n").unwrap();
        let legacy = "[[collection]]\nname = \"web\"\n\n[[collection.task]]\nname = \"dev\"\ncommand = \"npm run dev\"\ndir = \"frontend\"\nenv = { PORT = \"3000\" }\n";
        fs::write(config.join(LEGACY_COLLECTIONS), legacy).unwrap();
        let found = place(dir.path());
        assert!(!found.is_first_start());
        assert!(found.bring_over_legacy().is_some());
        assert_eq!(found.scripts().read("web/dev.sh").unwrap(), "npm run dev\n");
        let collections = Collections::load(&found.collections_file()).unwrap();
        let item = &collections.collections[0].items[0];
        assert_eq!((item.script.as_str(), item.dir.as_str()), ("web/dev.sh", "frontend"));
        assert_eq!(item.env["PORT"], "3000");
        assert_eq!(fs::read_to_string(found.settings_file()).unwrap(), "max_lines = 7\n");
        assert!(config.join("collections.toml.imported").exists());
        assert_eq!(found.bring_over_legacy(), None);
    }

    #[test]
    fn moves_the_task_files_of_the_version_before() {
        let dir = tempfile::tempdir().unwrap();
        let found = place(dir.path());
        let old = found.dir.join(OLD_TASKS_DIR);
        fs::create_dir_all(old.join("web/admin")).unwrap();
        fs::write(old.join("web/dev.sh"), "# include: x\n# dir: front\n# env: A=1\nnpm run dev\n")
            .unwrap();
        fs::write(old.join("web/admin/panel.sh"), "make\n").unwrap();
        fs::write(old.join("top.sh"), "ls\n").unwrap();
        assert!(found.bring_over_legacy().unwrap().contains("tasks moved"));
        assert!(!old.exists());
        assert_eq!(found.scripts().read("web/dev.sh").unwrap(), "# include: x\nnpm run dev\n");
        let collections = Collections::load(&found.collections_file()).unwrap();
        let names: Vec<&str> = collections.collections.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["top", "web/admin", "web"]);
        let dev = &collections.collections[2].items[0];
        assert_eq!((dev.script.as_str(), dev.dir.as_str()), ("web/dev.sh", "front"));
        assert_eq!(dev.env["A"], "1");
    }
}
