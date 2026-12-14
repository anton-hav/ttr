//! The scripts folder: `<data dir>/scripts`, `.sh` files in folders. Plain files, also fine to
//! edit and version outside of ttr, so the folder is read again each time it is shown. Paths are
//! relative to the folder, with `/` between the parts on every platform.

use std::{
    fs, io,
    path::{Component, Path, PathBuf},
};

use crate::store::write_atomically;

/// The extension of scripts.
pub const EXTENSION: &str = "sh";

/// A file or folder of the scripts folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub path: String,
    pub is_dir: bool,
}

impl Entry {
    /// Folders above it.
    pub fn depth(&self) -> usize {
        self.path.matches('/').count()
    }

    /// The last part of the path.
    pub fn name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or(&self.path)
    }

    /// The folder it is in, empty at the top.
    pub fn folder(&self) -> &str {
        self.path.rsplit_once('/').map_or("", |(folder, _)| folder)
    }
}

/// The name a script goes by: its file name without the extension.
pub fn stem(path: &str) -> &str {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.strip_suffix(&format!(".{EXTENSION}")).unwrap_or(name)
}

/// A script's path as typed: the extension may be left out.
pub fn with_extension(path: &str) -> String {
    let path = path.trim().trim_start_matches('/');
    if path.ends_with(&format!(".{EXTENSION}")) {
        path.to_owned()
    } else {
        format!("{path}.{EXTENSION}")
    }
}

#[derive(Debug, Clone)]
pub struct ScriptDir {
    root: PathBuf,
}

impl ScriptDir {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The file of a path, which must not leave the folder.
    pub fn file(&self, path: &str) -> Result<PathBuf, String> {
        Ok(self.root.join(checked(path)?))
    }

    /// Everything in the folder, depth first with folders before files, each by name. Hidden
    /// entries are skipped, and files that aren't scripts.
    pub fn scan(&self) -> Vec<Entry> {
        let mut entries = Vec::new();
        self.scan_dir("", &mut entries);
        entries
    }

    fn scan_dir(&self, path: &str, entries: &mut Vec<Entry>) {
        let dir = if path.is_empty() { self.root.clone() } else { self.root.join(path) };
        let Ok(read) = fs::read_dir(dir) else {
            return;
        };
        let mut children: Vec<(bool, String)> = read
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                let is_dir = entry.file_type().ok()?.is_dir();
                let script = name.ends_with(&format!(".{EXTENSION}"));
                (!name.starts_with('.') && (is_dir || script)).then_some((is_dir, name))
            })
            .collect();
        children.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        for (is_dir, name) in children {
            let child = if path.is_empty() { name } else { format!("{path}/{name}") };
            entries.push(Entry { path: child.clone(), is_dir });
            if is_dir {
                self.scan_dir(&child, entries);
            }
        }
    }

    /// Every script, for completion.
    pub fn files(&self) -> Vec<String> {
        self.scan().into_iter().filter(|e| !e.is_dir).map(|e| e.path).collect()
    }

    pub fn exists(&self, path: &str) -> bool {
        self.file(path).is_ok_and(|file| file.is_file())
    }

    pub fn read(&self, path: &str) -> Result<String, String> {
        let file = self.file(path)?;
        fs::read_to_string(&file).map_err(|e| describe(path, &e))
    }

    pub fn write(&self, path: &str, text: &str) -> Result<(), String> {
        write_atomically(&self.file(path)?, text).map_err(|e| e.to_string())
    }

    /// Creates a script in `folder`, or a folder if the name ends with `/`; a name may have
    /// folders in it, which are made too. A script without the extension gets it. Returns the
    /// new path.
    pub fn create(&self, folder: &str, name: &str) -> Result<String, String> {
        let is_dir = name.trim().ends_with('/');
        let name = name.trim().trim_end_matches('/');
        let joined = if folder.is_empty() { name.to_owned() } else { format!("{folder}/{name}") };
        let path = if is_dir { checked(&joined)? } else { checked(&with_extension(&joined))? };
        let file = self.root.join(&path);
        if file.exists() {
            return Err(format!("{path} already exists"));
        }
        let created = if is_dir {
            fs::create_dir_all(&file)
        } else {
            file.parent().map_or(Ok(()), fs::create_dir_all).and_then(|()| fs::write(&file, ""))
        };
        created.map_err(|e| describe(&path, &e))?;
        Ok(path)
    }

    /// Renames within the same folder; a new name may also move it down into folders.
    pub fn rename(&self, path: &str, name: &str) -> Result<String, String> {
        let from = self.file(path)?;
        let is_dir = from.is_dir();
        let folder = path.rsplit_once('/').map_or("", |(folder, _)| folder);
        let name = name.trim().trim_end_matches('/');
        let joined = if folder.is_empty() { name.to_owned() } else { format!("{folder}/{name}") };
        let target = if is_dir { checked(&joined)? } else { checked(&with_extension(&joined))? };
        let to = self.root.join(&target);
        if to.exists() {
            return Err(format!("{target} already exists"));
        }
        to.parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| fs::rename(&from, &to))
            .map_err(|e| describe(path, &e))?;
        Ok(target)
    }

    /// Makes the `# include:` lines of every script follow a rename from `from` to `to`.
    /// Returns the scripts it changed.
    pub fn rename_includes(&self, from: &str, to: &str) -> Vec<String> {
        let mut changed = Vec::new();
        for path in self.files() {
            if let Ok(text) = self.read(&path)
                && let Some(renamed) = crate::taskfile::rename_includes(&text, from, to)
                && self.write(&path, &renamed).is_ok()
            {
                changed.push(path);
            }
        }
        changed
    }

    /// Deletes a script or an empty folder.
    pub fn delete(&self, path: &str) -> Result<(), String> {
        let file = self.file(path)?;
        let deleted = if file.is_dir() { fs::remove_dir(&file) } else { fs::remove_file(&file) };
        deleted.map_err(|e| describe(path, &e))
    }
}

fn describe(path: &str, error: &io::Error) -> String {
    format!("{path}: {error}")
}

/// A path relative to the folder, normalized to `a/b.sh`: nothing that could leave it.
pub fn checked(path: &str) -> Result<String, String> {
    let trimmed = path.trim().trim_matches('/');
    if trimmed.is_empty() {
        return Err("a name is needed".into());
    }
    let parts: Vec<&str> = trimmed.split('/').map(str::trim).collect();
    let fine = parts.iter().all(|part| {
        let mut components = Path::new(part).components();
        matches!(components.next(), Some(Component::Normal(_)))
            && components.next().is_none()
            && !part.starts_with('.')
            && !part.contains(['\\', ':', '*', '?', '"', '<', '>', '|'])
    });
    if fine { Ok(parts.join("/")) } else { Err(format!("{path} can't be a script's path")) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scripts() -> (tempfile::TempDir, ScriptDir) {
        let dir = tempfile::tempdir().unwrap();
        let scripts = ScriptDir::new(dir.path().join("scripts"));
        (dir, scripts)
    }

    #[test]
    fn lists_folders_first_and_only_scripts() {
        let (_dir, scripts) = scripts();
        assert!(scripts.scan().is_empty());
        assert_eq!(scripts.create("", "web/dev").unwrap(), "web/dev.sh");
        scripts.create("web", "build.sh").unwrap();
        scripts.create("", "common/").unwrap();
        scripts.create("", "top").unwrap();
        fs::write(scripts.root().join("web/notes.txt"), "").unwrap();
        fs::create_dir_all(scripts.root().join(".git")).unwrap();
        let paths: Vec<String> = scripts.scan().into_iter().map(|e| e.path).collect();
        assert_eq!(paths, ["common", "web", "web/build.sh", "web/dev.sh", "top.sh"]);
        assert_eq!(scripts.files(), ["web/build.sh", "web/dev.sh", "top.sh"]);
        let entry = Entry { path: "web/dev.sh".into(), is_dir: false };
        assert_eq!((entry.depth(), entry.name(), entry.folder()), (1, "dev.sh", "web"));
        assert_eq!(stem("web/dev.sh"), "dev");
    }

    #[test]
    fn refuses_what_exists_or_leaves_the_folder() {
        let (_dir, scripts) = scripts();
        scripts.create("", "a").unwrap();
        assert!(scripts.create("", "a.sh").is_err());
        assert!(scripts.create("", "../out").is_err());
        assert!(scripts.create("", "x//y").is_err());
        assert!(scripts.read("../../etc/passwd").is_err());
        assert!(scripts.create("", ".hidden").is_err());
    }

    #[test]
    fn reads_writes_renames_and_deletes() {
        let (_dir, scripts) = scripts();
        scripts.write("web/dev.sh", "npm run dev\n").unwrap();
        assert!(scripts.exists("web/dev.sh"));
        assert_eq!(scripts.read("web/dev.sh").unwrap(), "npm run dev\n");
        assert_eq!(scripts.rename("web/dev.sh", "serve").unwrap(), "web/serve.sh");
        assert_eq!(scripts.rename("web", "site").unwrap(), "site");
        assert_eq!(scripts.read("site/serve.sh").unwrap(), "npm run dev\n");
        assert!(scripts.delete("site").is_err());
        scripts.write("main.sh", "# include: site/serve\nls\n").unwrap();
        assert_eq!(scripts.rename_includes("site/serve.sh", "site/run.sh"), ["main.sh"]);
        assert_eq!(scripts.read("main.sh").unwrap(), "# include: site/run\nls\n");
        scripts.delete("main.sh").unwrap();
        scripts.delete("site/serve.sh").unwrap();
        scripts.delete("site").unwrap();
        assert!(scripts.scan().is_empty());
    }
}
