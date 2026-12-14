//! The settings (`config.toml` in the data directory), and the collections file older versions
//! kept, read once to turn it into task files.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}: {1}")]
    Io(PathBuf, std::io::Error),
    #[error("{0}: {1}")]
    Parse(PathBuf, toml::de::Error),
    #[error("can't write the file: {0}")]
    Serialize(#[from] toml::ser::Error),
    #[error("no home folder to keep the config in")]
    NoHome,
}

pub type Result<T> = std::result::Result<T, Error>;

/// A command to run, and where.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LegacyTask {
    pub name: String,
    /// Run by the shell, so `npm run dev && echo done` works.
    pub command: String,
    /// The folder it runs in. Empty: the folder ttr was started in. Relative: to that folder.
    /// `~` is the home folder.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub dir: String,
    /// Added to the environment ttr has.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LegacyCollection {
    pub name: String,
    #[serde(default, rename = "task", skip_serializing_if = "Vec::is_empty")]
    pub tasks: Vec<LegacyTask>,
}

/// The collections file of older versions.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Store {
    #[serde(default, rename = "collection")]
    pub collections: Vec<LegacyCollection>,
}

impl Store {
    /// The file's collections; none if there is no file yet.
    pub fn load(path: &Path) -> Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(text) => toml::from_str(&text).map_err(|e| Error::Parse(path.to_owned(), e)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(Error::Io(path.to_owned(), e)),
        }
    }

    /// Writes the file whole, so a crash leaves the old one or the new one.
    pub fn save(&self, path: &Path) -> Result<()> {
        let text = toml::to_string_pretty(self)?;
        write_atomically(path, &text)
    }
}

/// `config.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Lines of output kept per task; older ones go.
    pub max_lines: usize,
    /// Sets `FORCE_COLOR` and `CLICOLOR_FORCE`, as most tools drop colors writing to a pipe.
    pub force_color: bool,
    /// Seconds a stopped task has to exit before it is killed.
    pub stop_timeout_secs: u64,
    /// The program and its arguments the command goes after. Empty: `sh -c`; on Windows Git's
    /// `sh -c` if Git is installed, else `cmd /C`.
    pub shell: Vec<String>,
    /// The program that runs `.ps1` scripts, and its arguments before `-EncodedCommand`. Empty:
    /// `pwsh -NoProfile -NonInteractive`, or Windows PowerShell where `pwsh` isn't installed.
    pub powershell: Vec<String>,
    /// Width of the tasks window, in columns.
    pub tasks_width: u16,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            max_lines: 20_000,
            force_color: true,
            stop_timeout_secs: 5,
            shell: Vec::new(),
            powershell: Vec::new(),
            tasks_width: 36,
        }
    }
}

impl Settings {
    pub fn load(path: &Path) -> Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(text) => toml::from_str(&text).map_err(|e| Error::Parse(path.to_owned(), e)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(Error::Io(path.to_owned(), e)),
        }
    }

    /// The shell and its arguments, before the command.
    pub fn shell(&self) -> Vec<String> {
        if !self.shell.is_empty() {
            return self.shell.clone();
        }
        if cfg!(windows) { vec!["cmd".into(), "/C".into()] } else { vec!["sh".into(), "-c".into()] }
    }

    /// What runs a `.ps1` script, before `-EncodedCommand` and the command.
    pub fn powershell(&self) -> Vec<String> {
        if !self.powershell.is_empty() {
            return self.powershell.clone();
        }
        let program = if cfg!(windows) && !on_path("pwsh") { "powershell" } else { "pwsh" };
        [program, "-NoProfile", "-NonInteractive"].map(String::from).to_vec()
    }
}

/// Whether a program is in a folder of `PATH`.
pub fn on_path(program: &str) -> bool {
    let Some(path) = std::env::var_os("PATH") else {
        return false;
    };
    let names: Vec<String> = if cfg!(windows) {
        vec![format!("{program}.exe"), format!("{program}.cmd"), program.to_owned()]
    } else {
        vec![program.to_owned()]
    };
    std::env::split_paths(&path).any(|dir| names.iter().any(|name| dir.join(name).is_file()))
}

/// Whether a shell setting is `cmd`, which takes one line and its own syntax.
pub fn is_cmd(shell: &[String]) -> bool {
    shell.first().is_some_and(|program| {
        let name = program.rsplit(['/', '\\']).next().unwrap_or(program).to_lowercase();
        name == "cmd" || name == "cmd.exe"
    })
}

/// The folder a task runs in: `dir` as written, against `base`, the folder ttr started in.
pub fn resolve_dir(dir: &str, base: &Path) -> PathBuf {
    let dir = dir.trim();
    if dir.is_empty() {
        return base.to_owned();
    }
    if (dir == "~" || dir.starts_with("~/") || dir.starts_with("~\\"))
        && let Some(home) = directories::BaseDirs::new().map(|d| d.home_dir().to_owned())
    {
        let rest = dir[1..].trim_start_matches(['/', '\\']);
        return if rest.is_empty() { home } else { home.join(rest) };
    }
    base.join(dir)
}

/// Why a name can't be a task's or collection's, or `None` if it can.
pub fn name_problem(name: &str) -> Option<&'static str> {
    if name.trim().is_empty() {
        Some("a name is needed")
    } else if name.contains('/') {
        Some("a name can't have /, as coll/task names a task")
    } else if name.trim() != name {
        Some("a name can't start or end with spaces")
    } else {
        None
    }
}

pub(crate) fn write_atomically(path: &Path, text: &str) -> Result<()> {
    let io = |e| Error::Io(path.to_owned(), e);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(io)?;
    }
    let mut temp = path.as_os_str().to_owned();
    temp.push(".tmp");
    let temp = PathBuf::from(temp);
    std::fs::write(&temp, text).map_err(io)?;
    std::fs::rename(&temp, path).map_err(io)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_leaves_out_empty_fields() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub/collections.toml");
        let mut env = BTreeMap::new();
        env.insert("PORT".to_owned(), "3000".to_owned());
        let store = Store {
            collections: vec![LegacyCollection {
                name: "web".into(),
                tasks: vec![
                    LegacyTask {
                        name: "dev".into(),
                        command: "npm run dev".into(),
                        ..LegacyTask::default()
                    },
                    LegacyTask {
                        name: "api".into(),
                        command: "cargo run".into(),
                        dir: "../api".into(),
                        env,
                    },
                ],
            }],
        };
        store.save(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("[[collection.task]]"));
        assert_eq!(text.matches("dir =").count(), 1);
        assert_eq!(Store::load(&path).unwrap(), store);
    }

    #[test]
    fn a_missing_file_is_empty_and_a_broken_one_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("collections.toml");
        assert_eq!(Store::load(&path).unwrap(), Store::default());
        std::fs::write(&path, "[[collection]]\nnope").unwrap();
        assert!(matches!(Store::load(&path), Err(Error::Parse(..))));
    }

    #[test]
    fn settings_fill_in_what_is_missing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "max_lines = 10\n").unwrap();
        let settings = Settings::load(&path).unwrap();
        assert_eq!(settings.max_lines, 10);
        assert!(settings.force_color);
        assert_eq!(settings.shell().len(), 2);
        assert!(is_cmd(&["C:\\Windows\\cmd.EXE".into(), "/C".into()]));
        assert!(!is_cmd(&["sh".into(), "-c".into()]));
    }

    #[test]
    fn windows_runs_scripts_in_cmd() {
        assert_eq!(is_cmd(&Settings::default().shell()), cfg!(windows));
    }

    #[test]
    fn resolves_dirs_against_the_start_folder() {
        let base = Path::new("/work/proj");
        assert_eq!(resolve_dir("", base), base);
        assert_eq!(resolve_dir("  ", base), base);
        assert_eq!(resolve_dir("web", base), base.join("web"));
        #[cfg(unix)]
        assert_eq!(resolve_dir("/srv/app", base), Path::new("/srv/app"));
        let home = directories::BaseDirs::new().unwrap().home_dir().to_owned();
        assert_eq!(resolve_dir("~", base), home);
        assert_eq!(resolve_dir("~/src", base), home.join("src"));
    }

    #[test]
    fn checks_names() {
        assert!(name_problem("dev").is_none());
        assert!(name_problem("dev server").is_none());
        assert!(name_problem("").is_some());
        assert!(name_problem("a/b").is_some());
        assert!(name_problem(" a").is_some());
    }
}
