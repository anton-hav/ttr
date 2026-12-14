//! The `package.json` of a folder: its scripts, which a collection may take as tasks, and the
//! package manager that runs them, as the lock file next to it says.

use std::path::Path;

/// The scripts of `package.json` in a folder, by name, with their commands; none if there is no
/// such file or it can't be read.
pub fn scripts(dir: &Path) -> Vec<(String, String)> {
    let Ok(text) = std::fs::read_to_string(dir.join("package.json")) else {
        return Vec::new();
    };
    let Ok(json) = serde_json::from_str::<serde_json::Value>(&text) else {
        return Vec::new();
    };
    json.get("scripts")
        .and_then(|s| s.as_object())
        .map(|scripts| {
            scripts
                .iter()
                .map(|(name, command)| {
                    (name.clone(), command.as_str().unwrap_or_default().to_owned())
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Whether a script is a hook npm runs around another: `predev` or `postdev` when there is a
/// `dev`.
pub fn is_hook(name: &str, all: &[(String, String)]) -> bool {
    ["pre", "post"].iter().any(|prefix| {
        name.strip_prefix(prefix).is_some_and(|rest| all.iter().any(|(n, _)| n == rest))
    })
}

/// The package manager of a folder: pnpm, yarn or bun if its lock file is there, else npm.
pub fn manager(dir: &Path) -> &'static str {
    [("pnpm-lock.yaml", "pnpm"), ("yarn.lock", "yarn"), ("bun.lock", "bun"), ("bun.lockb", "bun")]
        .iter()
        .find(|(lock, _)| dir.join(lock).is_file())
        .map_or("npm", |(_, manager)| manager)
}

/// The command that runs a script of `package.json` in a folder.
pub fn command(dir: &Path, script: &str) -> String {
    let script = if script.chars().all(|c| c.is_ascii_alphanumeric() || "-_:.@/".contains(c)) {
        script.to_owned()
    } else {
        format!("\"{}\"", script.replace('"', "\\\""))
    };
    format!("{} run {script}\n", manager(dir))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_scripts_and_the_manager() {
        let dir = tempfile::tempdir().unwrap();
        assert!(scripts(dir.path()).is_empty());
        std::fs::write(
            dir.path().join("package.json"),
            r#"{"scripts": {"dev": "vite", "predev": "echo", "build": "vite build", "lint:fix": "x"}}"#,
        )
        .unwrap();
        let found = scripts(dir.path());
        let names: Vec<&str> = found.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["build", "dev", "lint:fix", "predev"]);
        assert!(is_hook("predev", &found));
        assert!(!is_hook("dev", &found));
        assert!(!is_hook("prettier", &found));
        assert_eq!(command(dir.path(), "lint:fix"), "npm run lint:fix\n");
        assert_eq!(command(dir.path(), "my task"), "npm run \"my task\"\n");
        std::fs::write(dir.path().join("pnpm-lock.yaml"), "").unwrap();
        assert_eq!(command(dir.path(), "dev"), "pnpm run dev\n");
        std::fs::write(dir.path().join("package.json"), "not json").unwrap();
        assert!(scripts(dir.path()).is_empty());
    }
}
