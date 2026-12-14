//! What can be asked for, as data: the commands of `:`, the keys under the leader, and the keys
//! of each window. The command line, the key popup and the keymap page read it from here, so
//! they can't disagree.

use crate::help_text::{TOPIC_NAMES, TOPICS};

/// How a command's argument is completed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arg {
    /// One of these words.
    Word(&'static [&'static str]),
    /// A task as `collection/item`: the rest of the line, as names may have spaces.
    Task,
    /// A script of the scripts folder: the rest of the line.
    Script,
    /// A collection's name: the rest of the line.
    Collection,
    /// A folder on disk.
    File,
    /// Nothing to offer, but something to say.
    Hint(&'static str),
}

#[derive(Debug)]
pub struct Command {
    pub name: &'static str,
    pub aliases: &'static [&'static str],
    pub args: &'static [Arg],
    pub help: &'static str,
}

const fn command(
    name: &'static str,
    aliases: &'static [&'static str],
    args: &'static [Arg],
    help: &'static str,
) -> Command {
    Command { name, aliases, args, help }
}

pub const COMMANDS: &[Command] = &[
    command("quit", &["q", "qa"], &[], "Quit; asks first if tasks are running"),
    command("quit!", &["q!", "qa!"], &[], "Stop every task and quit"),
    command("help", &["h"], &[Arg::Word(TOPIC_NAMES)], "How it all works, at a topic if named"),
    command("keymap", &["keys"], &[], "Every key and command"),
    command("run", &["r"], &[Arg::Task], "Run the task; on a collection, all of it"),
    command("runall", &["ra"], &[Arg::Collection], "Run every task of the collection"),
    command("stop", &["s"], &[Arg::Task], "Stop the task; on a collection, all of it"),
    command("stopall", &["sa"], &[], "Stop every running task"),
    command("restart", &["rs"], &[Arg::Task], "Stop the task and run it again"),
    command("add", &[], &[Arg::Script], "Add a script to the collection under the cursor"),
    command("collection", &["coll"], &[Arg::Hint("name")], "Add a collection"),
    command("params", &["p"], &[], "The parameters of the task or collection"),
    command("vars", &["v", "env"], &[], "The variables of the task or collection, one per row"),
    command("new", &["nf"], &[Arg::Hint("path; dir/ makes a folder")], "Make a script"),
    command("edit", &["e"], &[Arg::Script], "Open a script in the editor"),
    command("block", &["vb"], &[], "Select the block of lines under the cursor in the editor"),
    command("saveas", &[], &[Arg::Script], "Save the selection or the block as a new script"),
    command("saveas!", &[], &[Arg::Script], "The same, over an existing script"),
    command("write", &["w"], &[], "Save the script in the editor"),
    command("revert", &["e!"], &[], "Take back every change since the script was opened"),
    command("close", &["clo"], &[], "Close the editor's tab, saving the script"),
    command("goto", &["gf"], &[], "Open the script of the # include: line under the cursor"),
    command("bnext", &["bn"], &[], "The editor's next tab"),
    command("bprevious", &["bp"], &[], "The editor's previous tab"),
    command("rename", &[], &[Arg::Hint("new name")], "Rename what is under the cursor"),
    command("delete", &["del"], &[], "Delete what is under the cursor"),
    command("duplicate", &["dup"], &[], "Copy the task, collection or script under the cursor"),
    command("find", &["f"], &[], "Find a task by name"),
    command("findfile", &["ff"], &[], "Find a script and open it"),
    command("clear", &[], &[], "Clear the task's output"),
    command("follow", &[], &[], "Keep the output at its end, or stay where it is"),
    command("wrap", &[], &[], "Wrap long output lines, or cut them"),
    command("search", &[], &[Arg::Hint("text")], "Search the output; n N go through"),
    command("zoom", &["z"], &[], "The output on the whole screen, and back"),
    command("width", &[], &[Arg::Hint("N | +N | -N")], "Set the left windows' width"),
    command(
        "resize",
        &["res"],
        &[Arg::Hint("N | +N | -N, nothing for the most")],
        "Set this window's height",
    ),
    command(
        "vertical",
        &["vert"],
        &[Arg::Word(&["resize"]), Arg::Hint("N | +N | -N")],
        "vertical resize: this window's width",
    ),
    command("equal", &[], &[], "Make the windows the same sizes"),
    command("wnext", &[], &[], "Go to the next window"),
    command("reload", &[], &[], "Read the collections and scripts again"),
    command("datadir", &[], &[Arg::File], "Where the files are; with a path, move them there"),
];

/// The command with this name or alias.
pub fn find_command(name: &str) -> Option<&'static Command> {
    COMMANDS.iter().find(|c| c.name == name || c.aliases.contains(&name))
}

/// A key after the leader.
#[derive(Debug)]
pub struct Binding {
    pub key: char,
    pub label: &'static str,
    pub target: Target,
}

#[derive(Debug)]
pub enum Target {
    /// A command of [`COMMANDS`], as if typed.
    Run(&'static str),
    /// More keys follow.
    Group(&'static [Binding]),
    /// The command line, with this typed: a command that takes what only the user can say.
    Type(&'static str),
}

const fn run(key: char, label: &'static str, command: &'static str) -> Binding {
    Binding { key, label, target: Target::Run(command) }
}

const fn type_in(key: char, label: &'static str, text: &'static str) -> Binding {
    Binding { key, label, target: Target::Type(text) }
}

const fn group(key: char, label: &'static str, bindings: &'static [Binding]) -> Binding {
    Binding { key, label, target: Target::Group(bindings) }
}

pub const LEADER: &[Binding] = &[
    run('r', "Run the task or collection", "run"),
    run('R', "Restart it", "restart"),
    run('x', "Stop it", "stop"),
    run('a', "Run the whole collection", "runall"),
    run('S', "Stop everything", "stopall"),
    run('e', "Edit the parameters", "params"),
    run('v', "Variables", "vars"),
    run('f', "Find a task", "find"),
    run('F', "Find a script", "findfile"),
    type_in('n', "New script", "new "),
    run('z', "Zoom the output", "zoom"),
    group(
        's',
        "Script",
        &[
            run('v', "Select the block under the cursor", "block"),
            type_in('s', "Save the selection or block as a script", "saveas "),
            run('o', "Open the task's script", "edit"),
            run('w', "Save the script", "write"),
            run('u', "Undo every change since it opened", "revert"),
            run('g', "Open the include under the cursor", "goto"),
            run('n', "Next tab", "bnext"),
            run('p', "Previous tab", "bprevious"),
            run('c', "Close the tab", "close"),
        ],
    ),
    group(
        't',
        "Task",
        &[
            type_in('a', "Add a script to the collection", "add "),
            run('e', "Edit the parameters", "params"),
            run('o', "Open its script", "edit"),
            run('v', "Variables", "vars"),
            type_in('n', "Rename", "rename "),
            run('y', "Duplicate", "duplicate"),
            run('d', "Delete", "delete"),
            run('x', "Clear the output", "clear"),
        ],
    ),
    group(
        'c',
        "Collection",
        &[
            type_in('a', "Add", "collection "),
            run('e', "Edit the parameters", "params"),
            run('v', "Variables", "vars"),
            run('r', "Run all of it", "runall"),
            type_in('n', "Rename", "rename "),
            run('y', "Duplicate, with its tasks", "duplicate"),
            run('d', "Delete", "delete"),
        ],
    ),
    group(
        'o',
        "Output",
        &[
            run('f', "Follow the end", "follow"),
            run('w', "Wrap lines", "wrap"),
            type_in('/', "Search", "search "),
            run('x', "Clear", "clear"),
            run('z', "Zoom", "zoom"),
        ],
    ),
    group(
        'w',
        "Windows",
        &[
            run('w', "Next window", "wnext"),
            run('=', "Same sizes", "equal"),
            run('z', "The output on the whole screen", "zoom"),
        ],
    ),
    run('d', "Where the files are", "datadir"),
    run('h', "Help: how it all works", "help"),
    run('?', "Keymap: every key", "keymap"),
    run('q', "Quit", "quit"),
];

/// Where these keys lead from the leader: the group's bindings, or `None` if there's no such group.
pub fn group_at(path: &[char]) -> Option<&'static [Binding]> {
    let mut bindings = LEADER;
    for key in path {
        let found = bindings.iter().find(|b| b.key == *key)?;
        let Target::Group(inner) = found.target else {
            return None;
        };
        bindings = inner;
    }
    Some(bindings)
}

/// What `Ctrl+w` offers. A count may come first, as in nvim.
pub const WINDOW_KEYS: &[(&str, &str)] = &[
    ("h j k l", "Go to a window"),
    ("w W", "Next, previous window"),
    ("+ -", "Height by the count"),
    ("> <", "Width by the count"),
    ("=", "Same sizes"),
    ("_ |", "Set height, width, or the most"),
    ("z", "The output on the whole screen"),
];

/// A section of the keymap page: the keys of one place.
pub const SECTIONS: &[(&str, &[(&str, &str)])] = &[
    (
        "Everywhere",
        &[
            ("Space", "Leader: a popup shows what comes next"),
            (":", "Command line, with completion"),
            ("Ctrl+h Ctrl+l", "The windows on the left, on the right"),
            ("Ctrl+j Ctrl+k", "The window below, above"),
            ("Tab", "The next window"),
            ("Ctrl+w", "Window keys, sizes too: a popup shows them"),
            ("mouse", "Drag a border between windows to size them"),
            ("Ctrl+c", "Stop the task shown"),
            ("F1", "Help: how it all works; :help topic opens at a topic"),
            ("?", "This keymap, outside of the editor"),
        ],
    ),
    (
        "Command line",
        &[
            ("Ctrl+j Ctrl+k", "Choose from the list, also arrows and Ctrl+n Ctrl+p"),
            ("Tab", "Take the chosen item, or the first one"),
            ("Enter", "Run"),
            ("Esc", "Close"),
        ],
    ),
    (
        "Tasks",
        &[
            ("j k g G", "Move"),
            ("h l", "Close, open a collection; l on a task goes to its output"),
            ("Enter", "Open the task's script in its tab; open or close a collection"),
            ("r", "Run the task, or every task of the collection"),
            ("s", "Stop it, or all of the collection"),
            ("R", "Restart"),
            ("a", "Add a script to this collection"),
            ("A", "Add a collection"),
            ("e", "Edit the parameters: folder and variables"),
            ("v", "Variables, one per row, with those inherited"),
            ("n", "Rename"),
            ("y", "Duplicate the task, or the collection with its tasks, next to it"),
            ("D", "Delete from the collection, or the collection; asks first"),
            ("J K", "Move it down, up"),
            ("x", "Clear the output"),
            ("○ ⠋ ✓ ✗ ■", "Not run, running, done, failed, stopped"),
            ("n", "Marks a script of package.json: e on the collection chooses them"),
        ],
    ),
    (
        "Files",
        &[
            ("j k g G", "Move"),
            ("h l", "Close, open a folder"),
            ("Enter e", "Open the script in the editor"),
            ("a", "New script next to this one; a name ending in / is a folder"),
            ("A", "New script at the top"),
            ("c", "Add the script to a collection"),
            ("n D", "Rename, delete; the collections follow a rename"),
            ("y", "Copy the script under a new name, in the same folder"),
            ("2×", "How many tasks run the script"),
        ],
    ),
    (
        "Editor",
        &[
            ("i a o v V y d p u", "Editing, as in vim; / ? search"),
            ("Ctrl+z Ctrl+y", "Undo, redo, also in insert mode; u Ctrl+r too"),
            ("Space s u", "Back to the text as it was opened: :revert; Ctrl+y redoes"),
            ("gf", "On an # include: line, open that script in a tab"),
            ("gt gT", "Next, previous tab; :bn :bp, Space s n, Space s p too"),
            ("y n", "Editing a script another task runs: go on, or not"),
            ("Ctrl+s", "Save; it saves itself a second after the typing stops"),
            ("# include: ", "Run another script first; the path completes"),
            ("Tab →", "Take the dimmed suggestion: commands, $variables, npm run, make, paths"),
            ("Ctrl+n Ctrl+p", "The next, previous suggestion"),
            ("# dir: # env:", "The script's own folder and variables"),
            ("Space s v", "Select the block of lines under the cursor"),
            ("Space s s", "Save the selection, or the block, as a new script: :saveas path"),
            ("Space s c", "Close the tab: :close; the last one closes the editor"),
        ],
    ),
    (
        "Output",
        &[
            ("h j k l", "Move the cursor; the window follows it"),
            ("w b 0 ^ $", "Next, previous word; start, first char, end of the line"),
            ("Ctrl+d Ctrl+u Ctrl+f Ctrl+b", "Half a window, a window down, up"),
            ("g G", "The start; the end, following it"),
            ("f", "Follow the end, or stay"),
            ("v V Ctrl+v", "Select chars, lines, a block; again to stop"),
            ("Ctrl+a", "Select all"),
            ("y", "Copy the selection, or the line; Y all of the output"),
            ("mouse", "Click puts the cursor, drag selects"),
            ("Esc", "Ends the selection, then the search"),
            ("/", "Search; n N next, previous"),
            ("Space o w", "Wrap long lines: :wrap"),
            ("[ ]", "The previous, next task's output"),
            ("r s R x", "Run, stop, restart, clear the task shown"),
            ("Enter", "Open the task's script"),
            ("e", "Edit the task's parameters"),
            ("z", "The whole screen, and back"),
        ],
    ),
    (
        "Variables",
        &[
            ("j k g G", "Move"),
            ("a", "Add: NAME=value"),
            ("Enter e", "Change the value; on an inherited one, override it here"),
            ("D", "Delete; an inherited value comes back"),
            ("/", "Filter by name or value; Esc clears it"),
            ("paste", "NAME=value lines, as a .env file: export, quotes, comments"),
            ("Esc q", "Done"),
        ],
    ),
    (
        "Forms",
        &[
            ("Tab →", "Take the dimmed suggestion of a script or folder; Tab, else the next field"),
            ("Ctrl+n Ctrl+p", "The next, previous suggestion"),
            ("↓ ↑ Shift+Tab", "Next, previous field"),
            ("Enter", "Next field; on the last one, save"),
            ("Enter", "On Env: the variables window; pasting a .env opens it too"),
            ("Ctrl+s", "Save"),
            ("Esc", "Cancel"),
        ],
    ),
];

/// One line of a page: the keymap or the help.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PageLine {
    Heading(String),
    Key(String, String),
    /// A paragraph, wrapped when shown.
    Text(String),
}

/// The help page.
pub fn help_lines() -> Vec<PageLine> {
    let mut lines = Vec::new();
    for topic in TOPICS {
        lines.push(PageLine::Heading(topic.title.to_owned()));
        lines.extend(topic.body.iter().map(|text| PageLine::Text((*text).to_owned())));
    }
    lines
}

/// The keymap page.
pub fn keymap_lines() -> Vec<PageLine> {
    let mut lines = Vec::new();
    for (title, keys) in SECTIONS {
        lines.push(PageLine::Heading((*title).to_owned()));
        lines.extend(keys.iter().map(|(k, t)| PageLine::Key((*k).to_owned(), (*t).to_owned())));
    }
    lines.push(PageLine::Heading("Leader".into()));
    leader_lines("Space", LEADER, &mut lines);
    lines.push(PageLine::Heading("Ctrl+w".into()));
    for (keys, text) in WINDOW_KEYS {
        lines.push(PageLine::Key(format!("Ctrl+w {keys}"), (*text).to_owned()));
    }
    lines.push(PageLine::Heading("Commands".into()));
    for command in COMMANDS {
        let mut name = format!(":{}", command.name);
        if let Some(alias) = command.aliases.first() {
            name.push_str(&format!(" :{alias}"));
        }
        lines.push(PageLine::Key(name, command.help.to_owned()));
    }
    lines
}

fn leader_lines(prefix: &str, bindings: &[Binding], lines: &mut Vec<PageLine>) {
    for binding in bindings {
        let keys = format!("{prefix} {}", binding.key);
        match binding.target {
            Target::Run(_) | Target::Type(_) => {
                lines.push(PageLine::Key(keys, binding.label.to_owned()));
            }
            Target::Group(inner) => leader_lines(&keys, inner, lines),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all_commands(bindings: &[Binding], out: &mut Vec<&'static str>) {
        for binding in bindings {
            match binding.target {
                Target::Run(command) => out.push(command),
                Target::Type(text) => out.push(text.split_whitespace().next().unwrap()),
                Target::Group(inner) => all_commands(inner, out),
            }
        }
    }

    #[test]
    fn every_key_runs_a_known_command() {
        let mut commands = Vec::new();
        all_commands(LEADER, &mut commands);
        assert!(commands.len() > 10);
        for command in commands {
            assert!(find_command(command).is_some(), "{command}");
        }
    }

    #[test]
    fn no_key_means_two_things() {
        fn check(bindings: &[Binding]) {
            for (i, binding) in bindings.iter().enumerate() {
                assert!(bindings[i + 1..].iter().all(|b| b.key != binding.key), "{}", binding.key);
                if let Target::Group(inner) = binding.target {
                    check(inner);
                }
            }
        }
        check(LEADER);
    }

    #[test]
    fn help_topics_are_listed_once_in_order() {
        let names: Vec<&str> = TOPICS.iter().map(|t| t.name).collect();
        assert_eq!(names, TOPIC_NAMES);
    }

    #[test]
    fn the_help_page_names_only_what_exists() {
        // A command it names must be one, so renaming one can't leave the page behind.
        let text: Vec<&str> = TOPICS.iter().flat_map(|t| t.body.iter().copied()).collect();
        let text = text.join(" ");
        let words = text.split(|c: char| c.is_whitespace() || ",.;()".contains(c));
        for word in words.filter(|w| w.starts_with(':') && w.len() > 1) {
            assert!(find_command(&word[1..]).is_some(), "{word}");
        }
    }

    #[test]
    fn no_name_means_two_commands() {
        let mut names: Vec<&str> =
            COMMANDS.iter().flat_map(|c| c.aliases.iter().copied().chain([c.name])).collect();
        let total = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), total);
    }

    #[test]
    fn finds_groups_by_their_keys() {
        assert_eq!(group_at(&[]).map(<[_]>::len), Some(LEADER.len()));
        assert!(group_at(&['t']).is_some_and(|g| g.iter().any(|b| b.key == 'e')));
        assert!(group_at(&['r']).is_none());
        assert!(group_at(&['y']).is_none());
    }

    #[test]
    fn the_keymap_covers_keys_and_commands() {
        let lines = keymap_lines();
        let key = |keys: &str| lines.iter().any(|l| matches!(l, PageLine::Key(k, _) if k == keys));
        assert!(key("Space r"));
        assert!(key("Space t e"));
        assert!(key("Space s v"));
        assert!(key("Space s s"));
        assert!(key("Space F"));
        assert!(key(":quit :q"));
        assert!(key("Ctrl+h Ctrl+l"));
    }
}
