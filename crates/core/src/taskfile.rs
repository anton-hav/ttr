//! A script's header and how a run is put together.
//!
//! ```sh
//! # include: common/setup.sh
//! # dir: frontend
//! # env: PORT=3000
//! npm run dev
//! ```
//!
//! The comments before the first command are the header. `# include:` runs another script first,
//! in the same shell, so what it sets is there for the rest; `# dir:` and `# env:` are the
//! script's own settings, which a collection and its item override. Any other comment is just a
//! comment. A `.ps1` script has the same header, and runs in PowerShell; it includes `.ps1`
//! scripts only, as a `.sh` one includes `.sh` ones.

use std::collections::BTreeMap;

use crate::scripts::{self, ScriptDir, Shell};

/// What the header of a script says.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Header {
    pub dir: String,
    pub env: BTreeMap<String, String>,
    /// Scripts to run first, in order, as written: [`include_target`] gives their paths.
    pub includes: Vec<String>,
}

/// A header comment: its key and value, as in `# include: a.sh`.
fn setting(line: &str) -> Option<(&str, &str)> {
    let comment = line.trim().strip_prefix('#')?.trim_start();
    ["include", "dir", "env"].into_iter().find_map(|key| {
        let value = comment.strip_prefix(key)?.strip_prefix(':')?;
        Some((key, value.trim()))
    })
}

/// The lines of the header: those before the first command.
fn header_lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines().take_while(|line| {
        let line = line.trim();
        line.is_empty() || line.starts_with('#')
    })
}

/// Reads the header.
pub fn parse(text: &str) -> Header {
    let mut header = Header::default();
    for line in header_lines(text) {
        match setting(line) {
            Some(("dir", dir)) => header.dir = dir.to_owned(),
            Some(("env", var)) => {
                if let Some((name, value)) = var.split_once('=')
                    && !name.trim().is_empty()
                {
                    header.env.insert(name.trim().to_owned(), value.trim().to_owned());
                }
            }
            Some(("include", path)) => {
                if let Some(path) = path.split_whitespace().next() {
                    header.includes.push(path.to_owned());
                }
            }
            _ => {}
        }
    }
    header
}

/// The text without the header's `# dir:` and `# env:` lines, which went to a collection's item.
pub fn without_settings(text: &str) -> String {
    let header = header_lines(text).count();
    text.split_inclusive('\n')
        .enumerate()
        .filter(|(i, line)| *i >= header || !matches!(setting(line), Some(("dir" | "env", _))))
        .map(|(_, line)| line)
        .collect()
}

/// The script an include names, as written in `script`: without an extension, one of the same
/// kind as `script`.
pub fn include_target(include: &str, script: &str) -> String {
    scripts::with_extension_of(include, Shell::of(script))
}

/// The text of a `shell` script with its `# include:` lines following a script, or a folder,
/// renamed from `from` to `to` (paths with the extension for a script); `None` if none of them
/// names it. A path written without the extension stays so.
pub fn rename_includes(text: &str, shell: Shell, from: &str, to: &str) -> Option<String> {
    let header = header_lines(text).count();
    let mut changed = false;
    let renamed: String = text
        .split_inclusive('\n')
        .enumerate()
        .map(|(i, line)| {
            let Some(value) = include_path(line).filter(|_| i < header) else {
                return line.to_owned();
            };
            let full = scripts::with_extension_of(value, shell);
            let new = if full == from {
                to.to_owned()
            } else if let Some(rest) = full.strip_prefix(&format!("{from}/")) {
                format!("{to}/{rest}")
            } else {
                return line.to_owned();
            };
            let extension = format!(".{}", shell.extension());
            let new = if scripts::is_script(value) {
                new
            } else {
                new.strip_suffix(&extension).unwrap_or(&new).to_owned()
            };
            let after = line.find("include:").expect("an include line") + "include:".len();
            let at = after + line[after..].find(value).expect("the value is in the line");
            changed = true;
            format!("{}{new}{}", &line[..at], &line[at + value.len()..])
        })
        .collect();
    changed.then_some(renamed)
}

/// The script an `# include:` line names: the first word after it, as written; what follows is
/// a comment.
pub fn include_path(line: &str) -> Option<&str> {
    match setting(line)? {
        ("include", value) => value.split_whitespace().next(),
        _ => None,
    }
}

/// Where the typed path of an include line starts, if the text up to the cursor is one, for
/// completion: `# include: comm` gives the byte offset of `comm`.
pub fn include_at(line: &str) -> Option<usize> {
    let rest = line.trim_start().strip_prefix('#')?.trim_start().strip_prefix("include:")?;
    let path = rest.trim_start();
    (!path.contains(char::is_whitespace)).then(|| line.len() - path.len())
}

/// The commands, to show what a script does in one line.
pub fn summary(text: &str) -> String {
    let mut lines =
        text.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with('#'));
    match (lines.next(), lines.next()) {
        (Some(first), Some(_)) => format!("{first} …"),
        (Some(first), None) => first.to_owned(),
        (None, _) => String::new(),
    }
}

/// A part of a run: an included script, or the script itself, last.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub script: String,
    pub text: String,
}

/// The parts of a script's run: what it includes, and what those include, each once, before
/// the parts that need them; the script itself last.
pub fn parts(scripts: &ScriptDir, script: &str) -> Result<Vec<Part>, String> {
    let mut parts = Vec::new();
    let mut stack = Vec::new();
    add_part(scripts, script, &mut parts, &mut stack)?;
    Ok(parts)
}

fn add_part(
    scripts: &ScriptDir,
    script: &str,
    parts: &mut Vec<Part>,
    stack: &mut Vec<String>,
) -> Result<(), String> {
    if stack.iter().any(|s| s == script) {
        return Err(format!("{} includes itself", stack.join(" → ")));
    }
    if parts.iter().any(|p| p.script == script) {
        return Ok(());
    }
    let text = scripts.read(script)?;
    stack.push(script.to_owned());
    for include in parse(&text).includes {
        let include = include_target(&include, script);
        if Shell::of(&include) != Shell::of(script) {
            return Err(format!(
                "{script} can't include {include}: {} and {} run apart",
                Shell::of(script).name(),
                Shell::of(&include).name()
            ));
        }
        add_part(scripts, &include, parts, stack)
            .map_err(|e| format!("{e} (included by {script})"))?;
    }
    stack.pop();
    parts.push(Part { script: script.to_owned(), text });
    Ok(())
}

/// The char a marker line starts with: ASCII's record separator, which programs don't print.
pub const MARK: char = '\u{1e}';

/// A marker line of a run with includes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Marker {
    /// The part with this index starts.
    Start(usize),
    /// It ended with this code; a failure ends the run.
    End(usize, i32),
}

impl Marker {
    pub fn parse(line: &str) -> Option<Self> {
        let mut words = line.strip_prefix(MARK)?.strip_prefix("ttr ")?.split(' ');
        match (words.next()?, words.next()?.parse().ok()?, words.next()) {
            ("start", part, None) => Some(Marker::Start(part)),
            ("end", part, Some(code)) => Some(Marker::End(part, code.parse().ok()?)),
            _ => None,
        }
    }
}

/// What a run's command is written for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dialect {
    Sh,
    /// `cmd /C`, which takes one line.
    Cmd,
    PowerShell,
}

/// What the shell gets. One part goes as it is. With includes, for `sh`: each included part runs
/// in a function of the same shell, so `return` ends it and what it sets stays; marker lines say
/// where each part starts and how it ended, and a failure ends the run with its code. For
/// `cmd /C`, which takes one line: every command, joined by `&&`, with `$NAME` and `${NAME}` as
/// cmd writes them, `%NAME%`. For PowerShell: see [`powershell`].
pub fn shell_command(parts: &[Part], dialect: Dialect) -> String {
    if dialect == Dialect::PowerShell {
        return powershell(parts);
    }
    if dialect == Dialect::Cmd {
        let commands = parts.iter().flat_map(|part| {
            part.text
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty() && !l.starts_with('#'))
                .map(cmd_variables)
        });
        // No space before &&: cmd's echo would print it.
        return commands.collect::<Vec<_>>().join("&& ");
    }
    let [one] = parts else {
        return assemble(parts);
    };
    one.text.clone()
}

/// A line with sh's `$NAME` and `${NAME}` as `%NAME%`; inside single quotes, as sh, it stays.
fn cmd_variables(line: &str) -> String {
    let is_name = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut out = String::with_capacity(line.len());
    let mut quoted = false;
    let mut rest = line;
    while let Some(c) = rest.chars().next() {
        rest = &rest[c.len_utf8()..];
        if c == '\'' {
            quoted = !quoted;
        }
        if c != '$' || quoted {
            out.push(c);
            continue;
        }
        let braced = rest.strip_prefix('{');
        let after = braced.unwrap_or(rest);
        let name: String = after.chars().take_while(|c| is_name(*c)).collect();
        let starts_well = name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_');
        let closed = braced.is_none() || after[name.len()..].starts_with('}');
        if !starts_well || !closed {
            out.push(c);
            continue;
        }
        out.push_str(&format!("%{name}%"));
        rest = &after[name.len() + usize::from(braced.is_some())..];
    }
    out
}

fn assemble(parts: &[Part]) -> String {
    let mut script = String::from("__ttr_mark() { printf '\\036ttr %s\\n' \"$*\"; }\n");
    let last = parts.len() - 1;
    for (i, part) in parts.iter().enumerate() {
        script.push_str(&format!("__ttr_mark start {i}\n"));
        if i == last {
            script.push_str(&part.text);
            if !part.text.ends_with('\n') {
                script.push('\n');
            }
        } else {
            script.push_str(&format!("__ttr_part_{i}() {{\n:\n{}\n}}\n", part.text.trim_end()));
            script.push_str(&format!(
                "__ttr_part_{i}; __ttr_status=$?; __ttr_mark end {i} $__ttr_status; \
                 [ \"$__ttr_status\" -eq 0 ] || exit \"$__ttr_status\"\n"
            ));
        }
    }
    script
}

/// The run for PowerShell. Each part is a script block dot-sourced into the same scope, so
/// `return` ends it and what it sets stays, its output going through `Out-Default` before the
/// marker after it. A part fails if it throws, or if the last program it ran exited with an
/// error; a failing part ends the run with its code. Output is UTF-8, and colored while
/// `FORCE_COLOR` is set.
fn powershell(parts: &[Part]) -> String {
    let mut script = String::from(
        "try { [Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false) } catch {}\n\
         if ($PSStyle -and $env:FORCE_COLOR) { $PSStyle.OutputRendering = 'Ansi' }\n",
    );
    let marks = parts.len() > 1;
    if marks {
        script.push_str(
            "function __ttr_mark { [Console]::Out.WriteLine([string][char]30 + 'ttr ' + ($args -join ' ')) }\n",
        );
    }
    let last = parts.len() - 1;
    for (i, part) in parts.iter().enumerate() {
        if marks {
            script.push_str(&format!("__ttr_mark start {i}\n"));
        }
        script.push_str("$global:LASTEXITCODE = 0\n$__ttr_failed = $false\ntry {\n. {\n");
        script.push_str(part.text.trim_end());
        script.push_str(
            "\n} | Out-Default\n} catch {\n$__ttr_failed = $true\n[Console]::Error.WriteLine(($_ | Out-String).TrimEnd())\n}\n\
             $__ttr_status = if ($__ttr_failed) { 1 } elseif ($LASTEXITCODE) { $LASTEXITCODE } else { 0 }\n",
        );
        if i == last {
            script.push_str("exit $__ttr_status\n");
        } else {
            script.push_str(&format!(
                "__ttr_mark end {i} $__ttr_status\nif ($__ttr_status -ne 0) {{ exit $__ttr_status }}\n"
            ));
        }
    }
    script
}

/// A PowerShell command as `-EncodedCommand` takes it: base64 of its UTF-16, so nothing in it
/// needs quoting on any platform.
pub fn encoded(command: &str) -> String {
    const DIGITS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bytes: Vec<u8> = command.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, b)| n | u32::from(*b) << (16 - 8 * i));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(char::from(DIGITS[(n >> (18 - 6 * i)) as usize & 63]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// A new script with a command.
pub fn render(command: &str) -> String {
    format!("{}\n", command.trim())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_header_up_to_the_first_command() {
        let text = "#!/bin/sh\n# include: common/setup\n# dir: frontend \n\n# env: PORT = 3000\n# a note\n# env: broken\n#include:b.sh\nnpm i\n# dir: not this\nnpm run dev\n";
        let header = parse(text);
        assert_eq!(header.dir, "frontend");
        assert_eq!(header.env.len(), 1);
        assert_eq!(header.env["PORT"], "3000");
        assert_eq!(header.includes, ["common/setup", "b.sh"]);
        assert_eq!(parse("# include: a # why\n").includes, ["a"]);
        assert_eq!(include_target("common/setup", "web/dev.sh"), "common/setup.sh");
        assert_eq!(include_target("common/setup", "web/dev.ps1"), "common/setup.ps1");
        assert_eq!(include_target("lib.sh", "web/dev.ps1"), "lib.sh");
        assert_eq!(include_path("  # include: lib/x.sh  # note"), Some("lib/x.sh"));
        assert_eq!(include_path("# include:"), None);
        assert_eq!(include_path("# dir: x"), None);
        assert_eq!(summary(text), "npm i …");
        assert_eq!(summary("# only a comment\n"), "");
    }

    #[test]
    fn takes_the_settings_out() {
        let text = "# include: a.sh\n# dir: x\n# env: A=1\n# note\nls\n# dir: stays\n";
        assert_eq!(without_settings(text), "# include: a.sh\n# note\nls\n# dir: stays\n");
    }

    #[test]
    fn includes_follow_a_rename() {
        let text = "# include: web/dev\n#include:web/dev.sh\n# include: other\n# include: web/admin/x\necho\n# include: web/dev\n";
        let renamed = rename_includes(text, Shell::Sh, "web/dev.sh", "site/serve.sh").unwrap();
        assert_eq!(
            renamed,
            "# include: site/serve\n#include:site/serve.sh\n# include: other\n# include: web/admin/x\necho\n# include: web/dev\n"
        );
        let moved = rename_includes(text, Shell::Sh, "web", "site").unwrap();
        assert!(moved.starts_with("# include: site/dev\n#include:site/dev.sh\n# include: other\n# include: site/admin/x\n"), "{moved}");
        assert_eq!(rename_includes(text, Shell::Sh, "nothing.sh", "x.sh"), None);
        // In a .ps1 script, a path without the extension is a .ps1 script's.
        assert_eq!(
            rename_includes(text, Shell::PowerShell, "web/dev.sh", "x.sh").unwrap(),
            "# include: web/dev\n#include:x.sh\n# include: other\n# include: web/admin/x\necho\n# include: web/dev\n"
        );
        assert_eq!(
            rename_includes("# include: lib\n", Shell::PowerShell, "lib.ps1", "base.ps1").unwrap(),
            "# include: base\n"
        );
        let commented = "# include: web/dev # web/dev starts it\n";
        assert_eq!(
            rename_includes(commented, Shell::Sh, "web/dev.sh", "x.sh").unwrap(),
            "# include: x # web/dev starts it\n"
        );
        // A folder isn't a script of the same name's prefix.
        assert_eq!(rename_includes("# include: webby/x\n", Shell::Sh, "web", "site"), None);
    }

    #[test]
    fn finds_the_include_being_typed() {
        assert_eq!(include_at("# include: comm"), Some(11));
        assert_eq!(include_at("  #include:"), Some(11));
        assert_eq!(include_at("# include: a b"), None);
        assert_eq!(include_at("echo # include: a"), None);
    }

    #[test]
    fn markers() {
        assert_eq!(Marker::parse("\u{1e}ttr start 2"), Some(Marker::Start(2)));
        assert_eq!(Marker::parse("\u{1e}ttr end 0 -1"), Some(Marker::End(0, -1)));
        assert_eq!(Marker::parse("\u{1e}ttr end 0"), None);
        assert_eq!(Marker::parse("ttr start 1"), None);
    }

    fn scripts() -> (tempfile::TempDir, ScriptDir) {
        let dir = tempfile::tempdir().unwrap();
        let scripts = ScriptDir::new(dir.path().to_owned());
        (dir, scripts)
    }

    #[test]
    fn includes_come_first_once_and_not_in_a_circle() {
        let (_dir, scripts) = scripts();
        scripts.write("a.sh", "# include: lib/b\n# include: c.sh\necho a\n").unwrap();
        scripts.write("lib/b.sh", "# include: c\necho b\n").unwrap();
        scripts.write("c.sh", "echo c\n").unwrap();
        let order: Vec<String> =
            parts(&scripts, "a.sh").unwrap().into_iter().map(|p| p.script).collect();
        assert_eq!(order, ["c.sh", "lib/b.sh", "a.sh"]);
        scripts.write("c.sh", "# include: a\n").unwrap();
        assert!(parts(&scripts, "a.sh").unwrap_err().contains("includes itself"));
        scripts.write("c.sh", "# include: gone\n").unwrap();
        assert!(parts(&scripts, "a.sh").unwrap_err().contains("gone.sh"));
        scripts.write("win.ps1", "Get-Date\n").unwrap();
        scripts.write("w.ps1", "# include: win\n# include: c.sh\n").unwrap();
        let error = parts(&scripts, "w.ps1").unwrap_err();
        assert!(error.contains("w.ps1 can't include c.sh"), "{error}");
        scripts.write("w.ps1", "# include: win\nls\n").unwrap();
        let order: Vec<String> =
            parts(&scripts, "w.ps1").unwrap().into_iter().map(|p| p.script).collect();
        assert_eq!(order, ["win.ps1", "w.ps1"]);
    }

    #[test]
    fn one_part_goes_as_it_is_and_cmd_gets_one_line() {
        let part = |script: &str, text: &str| Part { script: script.into(), text: text.into() };
        let one = [part("a.sh", "# x\nls\n")];
        assert_eq!(shell_command(&one, Dialect::Sh), "# x\nls\n");
        let two = [part("b.sh", "cd x\n"), part("a.sh", "# x\nnpm i\n\nnpm run dev\n")];
        assert_eq!(shell_command(&two, Dialect::Cmd), "cd x&& npm i&& npm run dev");
        let vars = [part("v.sh", "echo $PORT ${HOST}:$1 $$ '$KEEP' ${BROKEN $_X\n")];
        assert_eq!(
            shell_command(&vars, Dialect::Cmd),
            "echo %PORT% %HOST%:$1 $$ '$KEEP' ${BROKEN %_X%"
        );
    }

    #[cfg(unix)]
    #[test]
    fn included_parts_share_the_shell_and_report_how_they_ended() {
        let part = |script: &str, text: &str| Part { script: script.into(), text: text.into() };
        let run = |parts: &[Part]| {
            let out = std::process::Command::new("sh")
                .arg("-c")
                .arg(shell_command(parts, Dialect::Sh))
                .output()
                .unwrap();
            (String::from_utf8(out.stdout).unwrap(), out.status.code())
        };
        let (out, code) =
            run(&[part("set.sh", "GREETING=hi\n"), part("main.sh", "echo $GREETING\n")]);
        assert_eq!(out, "\u{1e}ttr start 0\n\u{1e}ttr end 0 0\n\u{1e}ttr start 1\nhi\n");
        assert_eq!(code, Some(0));
        let (out, code) = run(&[
            part("bad.sh", "echo half\nreturn 3\necho never\n"),
            part("main.sh", "echo main\n"),
        ]);
        assert_eq!(out, "\u{1e}ttr start 0\nhalf\n\u{1e}ttr end 0 3\n");
        assert_eq!(code, Some(3));
        // An empty include is fine.
        assert_eq!(run(&[part("empty.sh", "# nothing\n"), part("m.sh", "true\n")]).1, Some(0));
    }

    #[test]
    fn encodes_for_powershell() {
        // As [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes(...)) gives.
        assert_eq!(encoded(""), "");
        assert_eq!(encoded("a"), "YQA=");
        assert_eq!(encoded("ls"), "bABzAA==");
        assert_eq!(encoded("dir"), "ZABpAHIA");
        assert_eq!(encoded("é"), "6QA=");
    }

    /// PowerShell, if it is installed: `pwsh`, or Windows PowerShell.
    fn powershell_program() -> Option<&'static str> {
        ["pwsh", "powershell"].into_iter().find(|program| {
            std::process::Command::new(program)
                .args(["-NoProfile", "-NonInteractive", "-Command", "exit 0"])
                .output()
                .is_ok_and(|out| out.status.success())
        })
    }

    #[test]
    fn powershell_parts_share_the_scope_and_report_how_they_ended() {
        let Some(program) = powershell_program() else {
            eprintln!("no PowerShell here: skipped");
            return;
        };
        let part = |script: &str, text: &str| Part { script: script.into(), text: text.into() };
        let run = |parts: &[Part]| {
            let out = std::process::Command::new(program)
                .args(["-NoProfile", "-NonInteractive", "-EncodedCommand"])
                .arg(encoded(&shell_command(parts, Dialect::PowerShell)))
                .output()
                .unwrap();
            let text = String::from_utf8(out.stdout).unwrap().replace("\r\n", "\n");
            (text, out.status.code())
        };
        let (out, code) = run(&[
            part("set.ps1", "# dir: x\n$greeting = 'hi'\nfunction Say($w) { \"say $w\" }\n"),
            part("main.ps1", "Write-Output $greeting\nSay ok\n"),
        ]);
        assert_eq!(out, "\u{1e}ttr start 0\n\u{1e}ttr end 0 0\n\u{1e}ttr start 1\nhi\nsay ok\n");
        assert_eq!(code, Some(0));
        let (out, code) = run(&[
            part("bad.ps1", "'half'\nreturn\n'never'\n"),
            part("main.ps1", "throw 'broken'\n"),
        ]);
        assert_eq!(out, "\u{1e}ttr start 0\nhalf\n\u{1e}ttr end 0 0\n\u{1e}ttr start 1\n");
        assert_eq!(code, Some(1));
        // A program's exit code ends the run.
        let exits = if cfg!(windows) { "cmd /c exit 3" } else { "sh -c 'exit 3'" };
        let (out, code) =
            run(&[part("bad.ps1", &format!("{exits}\n'after'\n")), part("m.ps1", "'main'\n")]);
        assert_eq!(out, "\u{1e}ttr start 0\nafter\n\u{1e}ttr end 0 3\n");
        assert_eq!(code, Some(3));
        // One part: no marks, and its exit code.
        let (out, code) = run(&[part("one.ps1", &format!("'one'\n{exits}\n"))]);
        assert_eq!((out.as_str(), code), ("one\n", Some(3)));
        assert_eq!(run(&[part("ok.ps1", "# nothing\n")]), (String::new(), Some(0)));
    }
}
