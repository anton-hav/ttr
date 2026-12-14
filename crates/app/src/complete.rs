//! Completion of a script as it is typed, from what the line around the cursor is: a script
//! after `# include:`, a folder after `# dir:`, a command where a command goes, a variable after
//! `$`, and the arguments of tools it knows (`npm run`, `make`, `git`...) or a path. A `.ps1`
//! script gets PowerShell's: its commands, a command's parameters after `-`, `$env:` variables.

use std::{collections::BTreeSet, path::Path};

use ttr_core::{resolve_dir, scripts::Shell, taskfile};
use ttr_ui::fuzzy_rank;

use crate::powershell::{self, Catalog};

/// Words that start a command after them, and words a command may come after.
const KEYWORDS: &[&str] =
    &["if", "then", "else", "elif", "while", "until", "do", "!", "time", "{", "fi", "done", "esac"];
/// Commands that run the command after them.
const WRAPPERS: &[&str] = &["sudo", "exec", "nohup", "command", "env", "xargs", "watch"];
/// What `sh` has without a program for it.
pub const BUILTINS: &[&str] = &[
    "cd", "echo", "export", "set", "unset", "source", "exit", "return", "local", "read", "printf",
    "test", "eval", "exec", "shift", "trap", "wait", "true", "false", "if", "then", "else", "elif",
    "fi", "for", "while", "until", "do", "done", "case", "esac", "in", "function",
];

const NPM: &[&str] = &[
    "install",
    "ci",
    "run",
    "test",
    "start",
    "exec",
    "init",
    "update",
    "outdated",
    "audit",
    "uninstall",
    "link",
    "pack",
    "publish",
    "version",
    "list",
    "run-script",
];
const CARGO: &[&str] = &[
    "build", "check", "run", "test", "bench", "clippy", "fmt", "doc", "clean", "update", "add",
    "remove", "install", "publish", "tree", "watch", "new", "init", "fix",
];
const GIT: &[&str] = &[
    "status",
    "add",
    "commit",
    "push",
    "pull",
    "fetch",
    "checkout",
    "switch",
    "branch",
    "merge",
    "rebase",
    "log",
    "diff",
    "stash",
    "reset",
    "restore",
    "tag",
    "clone",
    "remote",
    "show",
    "cherry-pick",
];
const DOCKER: &[&str] = &[
    "run", "build", "ps", "images", "exec", "logs", "stop", "start", "rm", "rmi", "pull", "push",
    "compose", "system", "volume", "network",
];
const COMPOSE: &[&str] = &[
    "up", "down", "build", "logs", "ps", "exec", "run", "restart", "stop", "start", "pull",
    "config",
];

/// What completion knows about besides the text.
#[derive(Debug)]
pub struct Sources<'a> {
    /// Every script, with what it does in a line.
    pub scripts: &'a [(String, String)],
    /// The programs of `PATH`.
    pub commands: &'a [String],
    /// Where ttr was started: what `# dir:` is against.
    pub base: &'a Path,
    /// Where the script runs: what paths, `package.json` and `Makefile` are against.
    pub dir: &'a Path,
    /// Variables from elsewhere, with what is known of them: the collections' parameters, the
    /// environment.
    pub vars: &'a [(String, String)],
    /// The scripts it includes, by path, with their texts, for their functions and variables.
    pub included: &'a [(String, String)],
    /// What runs the script.
    pub shell: Shell,
    /// What PowerShell has, for a `.ps1` script.
    pub powershell: Option<&'a Catalog>,
}

impl Default for Sources<'_> {
    fn default() -> Self {
        Self {
            scripts: &[],
            commands: &[],
            base: Path::new("."),
            dir: Path::new("."),
            vars: &[],
            included: &[],
            shell: Shell::Sh,
            powershell: None,
        }
    }
}

/// A thing that could go where the cursor is, and what it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    pub value: String,
    /// What is known of it, shown next to it: an npm script's command, a variable's value.
    pub detail: String,
    /// One char for its kind.
    pub mark: &'static str,
}

fn suggestion(
    value: impl Into<String>,
    detail: impl Into<String>,
    mark: &'static str,
) -> Suggestion {
    Suggestion { value: value.into(), detail: detail.into(), mark }
}

/// What could go where the cursor is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// Where the word being completed starts, in bytes of the text.
    pub start: usize,
    /// The word as typed so far.
    pub typed: String,
    /// What it could become, whole; those starting with `typed` first.
    pub items: Vec<Suggestion>,
}

impl Found {
    /// The text shown after the cursor for an item: the rest of it, or nothing if it doesn't go
    /// on from what is typed. Case aside, as PowerShell's names go.
    pub fn ghost(&self, item: &Suggestion) -> String {
        let typed = self.typed.as_str();
        match item.value.get(..typed.len()) {
            Some(start) if start.eq_ignore_ascii_case(typed) => {
                item.value[typed.len()..].to_owned()
            }
            _ => String::new(),
        }
    }
}

/// What could go at `cursor`, a byte offset of `text`; `None` if nothing.
pub fn complete(text: &str, cursor: usize, sources: &Sources) -> Option<Found> {
    let cursor = cursor.min(text.len());
    let line_start = text[..cursor].rfind('\n').map_or(0, |i| i + 1);
    let line = &text[line_start..cursor];
    let ignore_case = sources.shell == Shell::PowerShell;
    let found = |offset: usize, items: Vec<Suggestion>, fuzzy: bool| {
        let typed = &line[offset..];
        let items = ranked_by(typed, items, fuzzy, ignore_case);
        let done = items.len() == 1 && items[0].value == typed;
        (!items.is_empty() && !done).then(|| Found {
            start: line_start + offset,
            typed: typed.to_owned(),
            items,
        })
    };
    if let Some(offset) = taskfile::include_at(line) {
        let scripts =
            sources.scripts.iter().map(|(path, does)| suggestion(path, does, "≡")).collect();
        return found(offset, scripts, true);
    }
    let trimmed = line.trim_start();
    if let Some(comment) = trimmed.strip_prefix('#') {
        let rest = comment.trim_start();
        let value = rest.strip_prefix("dir:").map(str::trim_start)?;
        if value.contains(char::is_whitespace) {
            return None;
        }
        let offset = line.len() - value.len();
        return found(offset, paths(value, sources.base, true), false);
    }
    if sources.shell == Shell::PowerShell {
        let default = Catalog::default();
        let catalog = sources.powershell.unwrap_or(&default);
        let (offset, items) = powershell_items(text, line_start, line, catalog, sources)?;
        return found(offset, items, false);
    }
    let word_start = line
        .rfind(|c: char| c.is_whitespace() || ";|&()<>`\"'".contains(c))
        .map_or(0, |i| i + line[i..].chars().next().map_or(1, char::len_utf8));
    let word = &line[word_start..];
    // A variable: after $ or ${, as far as a name goes.
    if let Some(dollar) = word.rfind('$') {
        let after = &word[dollar + 1..];
        let braced = after.strip_prefix('{');
        let name = braced.unwrap_or(after);
        if name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            let offset = word_start + dollar + 1 + usize::from(braced.is_some());
            return found(offset, variables(text, sources), false);
        }
    }
    if word.is_empty() || word.starts_with('-') {
        return None;
    }
    let words = command_words(&line[..word_start]);
    let Some((command, args)) = words.split_first() else {
        // Where a command goes.
        if word.contains('/') {
            return found(word_start, paths(word, sources.dir, false), false);
        }
        let mut commands: Vec<Suggestion> = functions(text, "this script");
        for (path, included) in sources.included {
            commands.extend(functions(included, path));
        }
        commands.extend(BUILTINS.iter().map(|b| suggestion(*b, "sh", "s")));
        commands.extend(sources.commands.iter().map(|c| suggestion(c, "program", "›")));
        return found(word_start, commands, false);
    };
    found(word_start, arguments(command, args, word, sources), false)
}

/// What could go in an argument of a program: what the tool takes there, or a path.
fn arguments(command: &str, args: &[String], word: &str, sources: &Sources) -> Vec<Suggestion> {
    let args: Vec<&str> = args.iter().map(String::as_str).filter(|a| !a.starts_with('-')).collect();
    let words =
        |list: &[&str], of: &str| list.iter().map(|w| suggestion(*w, of, "›")).collect::<Vec<_>>();
    match (command, args.as_slice()) {
        ("npm" | "pnpm" | "bun", ["run" | "run-script"]) => package_scripts(sources.dir),
        ("npm" | "pnpm", []) => words(NPM, command),
        ("yarn", []) => {
            let mut items = package_scripts(sources.dir);
            items.extend(words(&["install", "add", "remove", "run", "upgrade"], "yarn"));
            items
        }
        ("bun", []) => words(&["run", "install", "add", "remove", "test", "build", "x"], "bun"),
        ("cargo", []) => words(CARGO, "cargo"),
        ("git", []) => words(GIT, "git"),
        ("docker", []) => words(DOCKER, "docker"),
        ("docker", ["compose"]) | ("docker-compose", []) => words(COMPOSE, "docker compose"),
        ("make", _) => make_targets(sources.dir),
        ("cd" | "pushd", _) => paths(word, sources.dir, true),
        _ => paths(word, sources.dir, false),
    }
}

/// Where the word being completed starts in a line of PowerShell, and what could go there.
fn powershell_items(
    text: &str,
    line_start: usize,
    line: &str,
    catalog: &Catalog,
    sources: &Sources,
) -> Option<(usize, Vec<Suggestion>)> {
    let word_start = line
        .rfind(|c: char| c.is_whitespace() || ";|&(){},=`\"'".contains(c))
        .map_or(0, |i| i + line[i..].chars().next().map_or(1, char::len_utf8));
    let word = &line[word_start..];
    if let Some(dollar) = word.rfind('$') {
        let after = &word[dollar + 1..];
        if let Some(name) = after.get(..4).filter(|p| p.eq_ignore_ascii_case("env:")) {
            let offset = word_start + dollar + 1 + name.len();
            let mut items: Vec<Suggestion> = taskfile::parse(text)
                .env
                .into_iter()
                .map(|(name, value)| suggestion(name, format!("{value} · this script"), "$"))
                .collect();
            items.extend(sources.vars.iter().map(|(name, detail)| suggestion(name, detail, "$")));
            return Some((offset, items));
        }
        if after.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            let offset = word_start + dollar + 1;
            let typed = line_start + offset..line_start + line.len();
            return Some((offset, powershell_variables(text, typed, sources)));
        }
    }
    let words = powershell_words(&line[..word_start]);
    let Some((command, args)) = words.split_first() else {
        if word.contains(['/', '\\']) {
            return Some((word_start, paths(word, sources.dir, false)));
        }
        let mut items = powershell_functions(text, "this script");
        for (path, included) in sources.included {
            items.extend(powershell_functions(included, path));
        }
        items.extend(powershell::KEYWORDS.iter().map(|k| suggestion(*k, "PowerShell", "s")));
        items.extend(catalog.commands().iter().map(|c| suggestion(&c.name, c.detail(), "ƒ")));
        items.extend(sources.commands.iter().map(|c| suggestion(c, "program", "›")));
        return Some((word_start, items));
    };
    if word.starts_with('-') {
        let parameters = catalog.parameters(command)?;
        let items = parameters
            .iter()
            .map(|p| suggestion(format!("-{p}"), format!("parameter of {command}"), "-"))
            .collect();
        return Some((word_start, items));
    }
    if catalog.find(command).is_some() {
        let folders = catalog.find(command).is_some_and(|c| {
            ["Set-Location", "Push-Location"].iter().any(|n| c.name.eq_ignore_ascii_case(n))
        });
        return Some((word_start, paths(word, sources.dir, folders)));
    }
    Some((word_start, arguments(command, args, word, sources)))
}

/// The words of the PowerShell command the cursor is in, before the word being typed: none
/// where a command goes, as after `|`, `;`, `{`, `(`, `=` or a keyword such as `if`.
fn powershell_words(before: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    let mut word = String::new();
    let mut quote = None;
    let flush = |word: &mut String, words: &mut Vec<String>| {
        let taken = std::mem::take(word);
        let keyword = powershell::KEYWORDS.iter().any(|k| k.eq_ignore_ascii_case(&taken));
        let call = taken == "&" || taken == ".";
        if !taken.is_empty() && !(words.is_empty() && (keyword || call)) {
            words.push(taken);
        }
    };
    for c in before.chars() {
        match (quote, c) {
            (Some(q), c) if c == q => {
                quote = None;
                word.push(c);
            }
            (Some(_), c) => word.push(c),
            (None, '\'' | '"') => {
                quote = Some(c);
                word.push(c);
            }
            (None, c) if c.is_whitespace() => flush(&mut word, &mut words),
            (None, ';' | '|' | '(' | ')' | '{' | '}' | '=') => {
                flush(&mut word, &mut words);
                words.clear();
            }
            (None, c) => word.push(c),
        }
    }
    words
}

/// The variables of a PowerShell script and its includes, with their values where set, and
/// those PowerShell has; the word being typed, at `typed`, doesn't count.
fn powershell_variables(
    text: &str,
    typed: std::ops::Range<usize>,
    sources: &Sources,
) -> Vec<Suggestion> {
    let own = format!("{}{}", &text[..typed.start], &text[typed.end..]);
    let texts = std::iter::once(("this script", own.as_str()))
        .chain(sources.included.iter().map(|(path, text)| (path.as_str(), text.as_str())));
    let mut found = Vec::new();
    for (from, text) in texts {
        let mut rest = text;
        while let Some(at) = rest.find('$') {
            rest = &rest[at + 1..];
            let name: String =
                rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
            if name.is_empty() || name.eq_ignore_ascii_case("env") {
                continue;
            }
            let after = rest[name.len()..].trim_start();
            let detail = match after.strip_prefix('=').filter(|v| !v.starts_with('=')) {
                Some(value) => format!("{} · {from}", value.lines().next().unwrap_or("").trim()),
                None => format!("in {from}"),
            };
            found.push(suggestion(name, detail, "$"));
        }
    }
    // Assignments first, so a name's value is what stays of it.
    found.sort_by_key(|s| s.detail.starts_with("in "));
    found.push(suggestion("env:", "environment variables", "$"));
    for (name, what) in [
        ("_", "the pipeline's current object"),
        ("args", "the arguments"),
        ("true", "PowerShell"),
        ("false", "PowerShell"),
        ("null", "PowerShell"),
        ("LASTEXITCODE", "the last program's exit code"),
        ("PWD", "the current folder"),
        ("HOME", "the home folder"),
        ("IsWindows", "PowerShell"),
        ("IsLinux", "PowerShell"),
        ("PSVersionTable", "PowerShell"),
    ] {
        found.push(suggestion(name, what, "$"));
    }
    found
}

/// The functions a PowerShell script defines: `function Name` and `filter Name`.
fn powershell_functions(text: &str, from: &str) -> Vec<Suggestion> {
    text.lines()
        .filter_map(|line| {
            let line = line.trim_start();
            let keyword = ["function ", "filter "].iter().find_map(|k| {
                line.get(..k.len()).filter(|p| p.eq_ignore_ascii_case(k)).map(|_| k.len())
            })?;
            let name: String = line[keyword..]
                .trim_start()
                .chars()
                .take_while(|c| c.is_alphanumeric() || "_-:".contains(*c))
                .collect();
            (!name.is_empty()).then(|| suggestion(name, format!("function · {from}"), "ƒ"))
        })
        .collect()
}

/// Those starting with `typed` first, by value; then, with `fuzzy`, the others that match it.
/// Of two of the same value, the first given stays.
pub fn ranked(typed: &str, items: Vec<Suggestion>, fuzzy: bool) -> Vec<Suggestion> {
    ranked_by(typed, items, fuzzy, false)
}

/// As [`ranked`], case aside with `ignore_case`.
fn ranked_by(
    typed: &str,
    items: Vec<Suggestion>,
    fuzzy: bool,
    ignore_case: bool,
) -> Vec<Suggestion> {
    let starts = |value: &str| {
        if ignore_case {
            value.get(..typed.len()).is_some_and(|start| start.eq_ignore_ascii_case(typed))
        } else {
            value.starts_with(typed)
        }
    };
    let mut unique: Vec<Suggestion> = Vec::new();
    for item in items {
        if !unique.iter().any(|u| u.value == item.value) {
            unique.push(item);
        }
    }
    unique.sort_by(|a, b| a.value.cmp(&b.value));
    let mut found: Vec<Suggestion> = unique.iter().filter(|i| starts(&i.value)).cloned().collect();
    if fuzzy && !typed.is_empty() {
        let values: Vec<String> = unique.iter().map(|u| u.value.clone()).collect();
        for i in fuzzy_rank(typed, &values, true) {
            if !found.iter().any(|f| f.value == values[i]) {
                found.push(unique[i].clone());
            }
        }
    }
    found
}

/// The words of the command the cursor is in, before the word being typed: none where a
/// command goes. Assignments and wrappers such as `sudo` before the command don't count.
fn command_words(before: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    let mut word = String::new();
    let mut quote = None;
    let flush = |word: &mut String, words: &mut Vec<String>| {
        let taken = std::mem::take(word);
        if taken.is_empty() {
            return;
        }
        let assignment = taken.split_once('=').is_some_and(|(name, _)| {
            !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        });
        let at_command = words.is_empty();
        if at_command
            && (KEYWORDS.contains(&taken.as_str())
                || WRAPPERS.contains(&taken.as_str())
                || assignment)
        {
            return;
        }
        words.push(taken);
    };
    let mut chars = before.chars().peekable();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => {
                quote = None;
                word.push(c);
            }
            (Some(_), c) => word.push(c),
            (None, '\'' | '"') => {
                quote = Some(c);
                word.push(c);
            }
            (None, c) if c.is_whitespace() => flush(&mut word, &mut words),
            (None, ';' | '|' | '&' | '(' | ')' | '`') => {
                flush(&mut word, &mut words);
                words.clear();
            }
            (None, '$') if chars.peek() == Some(&'(') => {
                chars.next();
                flush(&mut word, &mut words);
                words.clear();
            }
            (None, c) => word.push(c),
        }
    }
    words
}

/// The variables a script can use, with their values where known: its own and its includes',
/// and those of `sources`.
fn variables(text: &str, sources: &Sources) -> Vec<Suggestion> {
    let mut found = Vec::new();
    let texts = std::iter::once(("this script", text))
        .chain(sources.included.iter().map(|(path, text)| (path.as_str(), text.as_str())));
    for (from, text) in texts {
        for (name, value) in taskfile::parse(text).env {
            found.push(suggestion(name, format!("{value} · {from}"), "$"));
        }
        for line in text.lines() {
            let line = line.trim_start();
            let line = line
                .strip_prefix("export ")
                .or_else(|| line.strip_prefix("local "))
                .unwrap_or(line);
            let line =
                line.strip_prefix("for ").or_else(|| line.strip_prefix("read ")).unwrap_or(line);
            let name: String =
                line.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
            let after = &line[name.len()..];
            if name.is_empty() || name.starts_with(|c: char| c.is_ascii_digit()) {
                continue;
            }
            if let Some(value) = after.strip_prefix('=') {
                let value = value.trim_matches(['"', '\'']);
                found.push(suggestion(&name, format!("{value} · {from}"), "$"));
            } else if after.starts_with(" in") || after.is_empty() {
                found.push(suggestion(&name, format!("set in {from}"), "$"));
            }
        }
    }
    found.extend(sources.vars.iter().map(|(name, detail)| suggestion(name, detail, "$")));
    found
}

/// The functions a script defines: `name() {` and `function name`.
fn functions(text: &str, from: &str) -> Vec<Suggestion> {
    text.lines()
        .filter_map(|line| {
            let line = line.trim_start();
            let line = line.strip_prefix("function ").unwrap_or(line);
            let name: String = line
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || "_-".contains(*c))
                .collect();
            let rest = line[name.len()..].trim_start();
            (!name.is_empty() && rest.starts_with("()"))
                .then(|| suggestion(name, format!("function · {from}"), "ƒ"))
        })
        .collect()
}

/// The paths starting with what is typed, against `dir`; folders end in `/`.
fn paths(typed: &str, dir: &Path, folders_only: bool) -> Vec<Suggestion> {
    let (folder, name) = match typed.rfind('/') {
        Some(i) => typed.split_at(i + 1),
        None => ("", typed),
    };
    let Ok(entries) = std::fs::read_dir(resolve_dir(folder, dir)) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let file = entry.file_name().to_string_lossy().into_owned();
            let is_dir = entry.path().is_dir();
            let shown = file.starts_with(name) && (name.starts_with('.') || !file.starts_with('.'));
            (shown && (is_dir || !folders_only)).then(|| {
                if is_dir {
                    suggestion(format!("{folder}{file}/"), "folder", "/")
                } else {
                    suggestion(format!("{folder}{file}"), "file", "·")
                }
            })
        })
        .collect()
}

/// The scripts of `package.json` in a folder, with their commands.
fn package_scripts(dir: &Path) -> Vec<Suggestion> {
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
                .map(|(name, command)| suggestion(name, command.as_str().unwrap_or_default(), "n"))
                .collect()
        })
        .unwrap_or_default()
}

/// The targets of a `Makefile` in a folder, with the first line of their recipes.
fn make_targets(dir: &Path) -> Vec<Suggestion> {
    let text = ["Makefile", "makefile", "GNUmakefile"]
        .iter()
        .find_map(|name| std::fs::read_to_string(dir.join(name)).ok())
        .unwrap_or_default();
    let lines: Vec<&str> = text.lines().collect();
    lines
        .iter()
        .enumerate()
        .filter_map(|(i, line)| {
            let (target, rest) = line.split_once(':')?;
            let fine = !target.is_empty()
                && !target.starts_with(['.', '\t', ' '])
                && !rest.starts_with('=')
                && target.chars().all(|c| c.is_ascii_alphanumeric() || "_-./".contains(c));
            let recipe = lines.get(i + 1).filter(|l| l.starts_with('\t')).map(|l| l.trim());
            let detail = recipe.unwrap_or(rest.trim());
            fine.then(|| suggestion(target, detail, "m"))
        })
        .collect()
}

/// The programs in the folders of `PATH`, by name; on Windows without `.exe` and the like.
pub fn path_commands() -> Vec<String> {
    let mut found = BTreeSet::new();
    let Some(path) = std::env::var_os("PATH") else {
        return Vec::new();
    };
    for dir in std::env::split_paths(&path) {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if let Some(name) = program(&entry.path(), name) {
                found.insert(name);
            }
        }
    }
    found.into_iter().collect()
}

#[cfg(unix)]
fn program(path: &Path, name: String) -> Option<String> {
    use std::os::unix::fs::PermissionsExt;
    let meta = std::fs::metadata(path).ok()?;
    (meta.is_file() && meta.permissions().mode() & 0o111 != 0).then_some(name)
}

#[cfg(windows)]
fn program(_path: &Path, name: String) -> Option<String> {
    let lower = name.to_lowercase();
    [".exe", ".cmd", ".bat", ".com"]
        .iter()
        .find(|ext| lower.ends_with(*ext))
        .map(|ext| name[..name.len() - ext.len()].to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(text: &str, sources: &Sources) -> Vec<String> {
        let found = complete(text, text.len(), sources);
        found.map(|f| f.items.into_iter().map(|i| i.value).collect()).unwrap_or_default()
    }

    #[test]
    fn commands_where_a_command_goes() {
        let commands = vec!["npm".to_owned(), "npx".to_owned(), "node".to_owned()];
        let sources = Sources { commands: &commands, ..Sources::default() };
        assert_eq!(items("np", &sources), ["npm", "npx"]);
        assert_eq!(items("ls && np", &sources), ["npm", "npx"]);
        assert_eq!(items("PORT=1 sudo np", &sources), ["npm", "npx"]);
        assert_eq!(items("if np", &sources), ["npm", "npx"]);
        assert_eq!(items("x=$(np", &sources), ["npm", "npx"]);
        assert!(items("ec", &sources).contains(&"echo".to_owned()));
        // A function of the script counts too.
        assert_eq!(items("setup() {\n  true\n}\nset", &sources), ["set", "setup"]);
        // Nothing for an empty word, an option or a comment.
        assert!(complete("npm ", 4, &sources).is_none());
        assert!(items("ls -", &sources).is_empty());
        assert!(items("# np", &sources).is_empty());
    }

    #[test]
    fn variables_after_a_dollar() {
        let vars = vec![("HOME".to_owned(), "/home/me · environment".to_owned())];
        let included = vec![("lib.sh".to_owned(), "export API_URL=x\n".to_owned())];
        let sources = Sources { vars: &vars, included: &included, ..Sources::default() };
        let text = "# env: PORT=1\nNAME=x\nfor ITEM in a b; do :; done\necho \"$";
        let found = complete(text, text.len(), &sources).unwrap();
        let names: Vec<&str> = found.items.iter().map(|i| i.value.as_str()).collect();
        assert_eq!(names, ["API_URL", "HOME", "ITEM", "NAME", "PORT"]);
        let details: Vec<&str> = found.items.iter().map(|i| i.detail.as_str()).collect();
        assert_eq!(details[0], "x · lib.sh");
        assert_eq!(details[1], "/home/me · environment");
        assert_eq!(details[4], "1 · this script");
        assert_eq!(found.start, text.len());
        let vars = [("PORT".to_owned(), String::new())];
        let found = complete("echo ${PO", 9, &Sources { vars: &vars, ..Sources::default() });
        let found = found.unwrap();
        assert_eq!(found.ghost(&found.items[0]), "RT");
    }

    #[test]
    fn arguments_of_known_tools() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("package.json"),
            r#"{"scripts": {"dev": "vite", "build": "vite build"}}"#,
        )
        .unwrap();
        std::fs::write(
            dir.path().join("Makefile"),
            "VAR := 1\nall: build\nbuild:\n\tcc\n.PHONY: all\n",
        )
        .unwrap();
        std::fs::create_dir(dir.path().join("src")).unwrap();
        std::fs::write(dir.path().join("setup.cfg"), "").unwrap();
        let sources = Sources { dir: dir.path(), ..Sources::default() };
        assert_eq!(items("npm run d", &sources), ["dev"]);
        let found = complete("npm run b", 9, &sources).unwrap();
        assert_eq!(found.items[0].detail, "vite build");
        assert_eq!(complete("make a", 6, &sources).unwrap().items[0].detail, "build");
        assert_eq!(complete("make b", 6, &sources).unwrap().items[0].detail, "cc");
        assert_eq!(items("pnpm run b", &sources), ["build"]);
        assert_eq!(items("yarn d", &sources), ["dev"]);
        assert_eq!(items("npm i", &sources), ["init", "install"]);
        assert_eq!(items("make b", &sources), ["build"]);
        assert_eq!(items("git sw", &sources), ["switch"]);
        assert_eq!(items("docker compose u", &sources), ["up"]);
        assert_eq!(items("cat s", &sources), ["setup.cfg", "src/"]);
        assert_eq!(items("cd s", &sources), ["src/"]);
        assert_eq!(items("./s", &sources), ["./setup.cfg", "./src/"]);
    }

    #[test]
    fn the_header_completes_scripts_and_folders() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("frontend")).unwrap();
        let scripts = vec![
            ("common/setup.sh".to_owned(), "true".to_owned()),
            ("web/dev.sh".to_owned(), "npm run dev".to_owned()),
        ];
        let sources = Sources { scripts: &scripts, base: dir.path(), ..Sources::default() };
        let found = complete("# include: co", 13, &sources).unwrap();
        assert_eq!(found.items[0].value, "common/setup.sh");
        assert_eq!(found.ghost(&found.items[0]), "mmon/setup.sh");
        // A part of the name finds it too, with nothing to ghost.
        let found = complete("# include: dev", 14, &sources).unwrap();
        assert_eq!(
            (found.items[0].value.as_str(), found.items[0].detail.as_str()),
            ("web/dev.sh", "npm run dev")
        );
        assert_eq!(found.ghost(&found.items[0]), "");
        assert_eq!(items("# dir: fr", &sources), ["frontend/"]);
        // Done: nothing more to offer.
        assert!(complete("# include: web/dev.sh", 21, &sources).is_none());
    }

    #[test]
    fn finds_programs_on_the_path() {
        assert!(!path_commands().is_empty());
    }

    fn powershell(text: &str) -> Vec<String> {
        let catalog = Catalog::default();
        let commands = ["npm".to_owned()];
        let vars = [("API_URL".to_owned(), "x · environment".to_owned())];
        let sources = Sources {
            shell: Shell::PowerShell,
            powershell: Some(&catalog),
            commands: &commands,
            vars: &vars,
            ..Sources::default()
        };
        items(text, &sources)
    }

    #[test]
    fn powershell_commands_case_aside() {
        let found = powershell("get-chi");
        assert_eq!(found, ["Get-ChildItem"]);
        assert!(powershell("Get-ChildItem | wh").contains(&"where".to_owned()));
        assert!(powershell("if ($x) { Set-Lo").contains(&"Set-Location".to_owned()));
        assert!(powershell("$d = Get-D").contains(&"Get-Date".to_owned()));
        assert!(powershell("& np").contains(&"npm".to_owned()));
        let text = "function Start-Api { npm run dev }\nStart-";
        assert!(powershell(text).contains(&"Start-Api".to_owned()));
        let catalog = Catalog::default();
        let sources =
            Sources { shell: Shell::PowerShell, powershell: Some(&catalog), ..Sources::default() };
        let found = complete("get-chi", 7, &sources).unwrap();
        assert_eq!(found.ghost(&found.items[0]), "ldItem");
    }

    #[test]
    fn powershell_parameters_and_variables() {
        assert_eq!(powershell("Get-ChildItem -Rec"), ["-Recurse"]);
        assert_eq!(powershell("gci . -rec"), ["-Recurse"]);
        assert!(powershell("Remove-Item x -").contains(&"-Force".to_owned()));
        // A program's options aren't known.
        assert!(powershell("npm -").is_empty());
        assert_eq!(powershell("$env:API"), ["API_URL"]);
        assert_eq!(powershell("# env: PORT=3000\n$env:PO"), ["PORT"]);
        let text = "$greeting = 'hi'\nforeach ($name in $names) { }\nWrite-Output $gr";
        assert_eq!(powershell(text), ["greeting"]);
        assert_eq!(powershell("foreach ($name in $names) { $na"), ["name", "names"]);
        assert!(powershell("$LAST").contains(&"LASTEXITCODE".to_owned()));
    }

    #[test]
    fn powershell_includes_are_powershell_scripts() {
        let scripts = [("lib/setup.ps1".to_owned(), "".to_owned())];
        let sources = Sources { shell: Shell::PowerShell, scripts: &scripts, ..Sources::default() };
        assert_eq!(items("# include: lib", &sources), ["lib/setup.ps1"]);
    }
}
