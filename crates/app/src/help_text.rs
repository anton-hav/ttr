//! The help page: how ttr works, in words. The keys alone are in the keymap (`keymap.rs`).

/// A topic of the help page, which `:help <name>` opens at.
pub struct Topic {
    pub name: &'static str,
    pub title: &'static str,
    /// Paragraphs; one starting with `- ` is an item of a list.
    pub body: &'static [&'static str],
}

const fn topic(name: &'static str, title: &'static str, body: &'static [&'static str]) -> Topic {
    Topic { name, title, body }
}

/// The names of [`TOPICS`], in the same order, for completing `:help`.
pub const TOPIC_NAMES: &[&str] = &[
    "start",
    "scripts",
    "collections",
    "parameters",
    "include",
    "editor",
    "windows",
    "running",
    "output",
    "commands",
    "files",
];

pub const TOPICS: &[Topic] = &[
    topic(
        "start",
        "Getting started",
        &[
            "ttr runs console commands, such as npm run dev or cargo watch, from one place. A script is a file of commands; a collection lists scripts to run together, each with the folder and variables it runs with. Any number of tasks run at once, each with its output kept in ttr.",
            "On the left are the Tasks window, with the collections, and the Files window, with the scripts. In Files, a makes a script and opens it in the editor. In Tasks, A adds a collection and a adds a script to it; r runs the task under the cursor, or all of the collection, Enter opens its script and e its parameters. The output window on the right shows the output of the task under the cursor.",
            "Press Space: a popup at the bottom right shows what can follow, only what has something to act on where you are: Space r shows when there is a task to run, the script group while the editor is open. In the editor, e and v are the parameters and variables of the tab's task. The command line's list leaves out the same; a command typed whole still says why it can't. The keymap (? or Space ?) lists every key, and : opens the command line, which completes commands, tasks, collections and scripts.",
        ],
    ),
    topic(
        "scripts",
        "Scripts",
        &[
            "Scripts are .sh and .ps1 files in the scripts folder of ttr's directory, in folders of your choosing: web/dev.sh, win/build.ps1. They know nothing of collections: one script may be in many collections, or in none. They are plain files, fine to edit, copy and version outside of ttr; the folder is read again every two seconds.",
            "- In the Files window: Enter or e opens a script in the editor, a makes one next to the selected one and A at the top, a name ending in / makes a folder. n renames, D deletes, c adds the script to a collection. 2× says how many tasks run it.",
            "- y in Files copies the script under the cursor: it asks for the copy's name, in the same folder, and keeps the extension unless one is given.",
            "- Renaming a script or a folder in ttr changes the collections that run it too, and the # include: lines of the scripts that include it. Deleting a script leaves its tasks, marked no script.",
            "- :new web/dev makes a script, :new win/build.ps1 a PowerShell one, :edit web/dev opens one, Space F finds one. A path without an extension is the .sh script's.",
            "The whole file goes to the shell, sh -c by default, so a script can have many lines, variables, if and for. On Windows scripts go to cmd /C, which takes one line: the lines run one after another, each only if the one before succeeded. Variables are cmd's %NAME%; $NAME and ${NAME} become %NAME% too.",
            "A .ps1 script runs in PowerShell: pwsh, or Windows PowerShell where pwsh isn't installed, on Linux too. It has the same # include:, # dir: and # env: lines, and fails if it throws or if the last program it ran exited with an error. Its colors stay while force_color is on.",
        ],
    ),
    topic(
        "collections",
        "Collections",
        &[
            "A collection lists the scripts to run together, such as the frontend, the API and a watcher of a project. Each of its items is a task: a script, with a name, a folder and variables of its own. They are kept in collections.toml in ttr's directory.",
            "- A adds a collection, e sets its parameters, v its variables, n renames it, D deletes it; its scripts stay.",
            "- a adds a script to the collection under the cursor: the Script field completes the scripts' paths with Tab, Ctrl+n and Ctrl+p choose. A script that doesn't exist yet is made, empty. The name is the script's unless given; the same script twice needs a name for the second.",
            "- Enter on a task opens its script, e sets its parameters, v its variables, n renames it, D takes it out of the collection; the script stays. J and K move tasks and collections.",
            "- y or :duplicate copies the task under the cursor, script, folder and variables, into the same collection, right after it, as dev 2; on a collection, the collection with all its tasks. e changes the copy, n renames it.",
            "- The Package field of a collection's form (e) chooses scripts of the package.json in its directory: Enter lists them, Space chooses, Enter takes. Each chosen one is a task of the collection, after its items, marked n, run as npm run name, or with pnpm, yarn or bun if its lock file is there. It follows the file: a script gone from it shows not in package.json. It runs in the collection's directory with its variables; e on it opens the collection's form, D unchooses it.",
            "- On the command line a task is collection/item, as in :run web/dev. The item's name alone does if no other collection has one of that name.",
        ],
    ),
    topic(
        "parameters",
        "Folders and variables",
        &[
            "Where a task runs and with what variables comes from three levels, each over the one before: the script, the collection, the item.",
            "- The script: # dir: and # env: NAME=value lines at its top.",
            "- The collection: its Directory and Env, set with e.",
            "- The item: its own Directory and Env, set with e on the task.",
            "An empty directory is the level before's, and a relative one is against it: a collection in ~/proj with an item in frontend runs in ~/proj/frontend. With none set anywhere, a task runs in the folder ttr was started in, so a collection can follow you from one checkout to another. ~ is the home folder.",
            "Variables add up: each level sets its own and overrides those of the same name before it. The output window's title shows the folder of the run.",
            "v on a collection or task, Space v or :vars opens its variables, one per row, with those it inherits in gray and where each comes from; ↑ marks one that overrides a level before. a adds NAME=value, Enter changes a value, and on an inherited row sets it here; D deletes, and an inherited value comes back; / filters. Pasting NAME=value lines adds them all, as from a .env file: export, quotes and comments are understood. The Env field of the e form opens the same window with Enter.",
        ],
    ),
    topic(
        "include",
        "Including scripts",
        &[
            "# include: common/setup at the top of a script runs that script first, as part of the same run. In the editor the path completes as you type (:help editor). A script may include several, and those may include others: each runs once, before the scripts that need it.",
            "The included parts run in the same shell, so what they set, such as variables, a cd or functions, is there for the rest. return ends a part early, and its code is the part's status; exit ends the whole run.",
            "Each part has a status of its own: a line above the output says how each went, ✓ ✗ or running, with its time, and the output has a heading where each part starts. A part that fails stops the run, with its code, and the rest doesn't run. On Windows with cmd the parts just run one after another.",
            "A .ps1 script includes .ps1 scripts: # include: lib/setup there means lib/setup.ps1. Each part is dot-sourced, so its variables and functions are there for the rest, and return ends it; a part fails if it throws or if the last program it ran exited with an error.",
        ],
    ),
    topic(
        "editor",
        "The editor",
        &[
            "Enter on a task or on a script in Files, Space s o or :edit web/dev opens a script above the output. The editor works as vim does: motions, operators with text objects, visual modes, search with / and ?, undo. y and d go through the system clipboard, and p pastes from it.",
            "Space s v or :block selects the block of lines under the cursor, those between empty lines, so y, d or c take all of it. Space s s opens :saveas to keep the selection, or the block under the cursor, as a new script: :saveas steps/build writes scripts/steps/build.sh, making the folders, and shows it in Files. An existing script takes :saveas!.",
            "The editor has tabs, shown in its title. Enter on a task opens its script in a tab of that task: the output under the editor is the task's, and Space r there runs it. A script in two collections opened from both has two tabs, each with its own output, and one text: an edit in one is in the other. Editing a script while another task runs it asks first, y or n; after a yes it doesn't ask again until nothing else runs it.",
            "A script opened from Files, :edit or gf has a tab of its own, with the output of the task under the cursor. gf on an # include: line opens that script in a tab after this one, or brings its tab to the front; gt and gT, :bn and :bp, Space s n and Space s p go between them; :close or Space s c closes the one in front, and the last one closes the editor. A tab that goes to the back is saved; deleting a script closes its tab, and renaming one renames it.",
            "In insert mode the editor completes what is typed, the way fish does: the rest of the best guess shows dimmed after the cursor, Tab or → at the end of the line takes it, Ctrl+n and Ctrl+p go to the other guesses (2/5 says which), and typing on or Esc leaves it. A guess that isn't a continuation of the word shows whole, after an arrow. What it offers depends on where the cursor is:",
            "- After # include:, the scripts; after # dir:, folders.",
            "- Where a command goes, at the start of a line or after && || | ; $( then do: the programs of PATH, what sh has itself, and the functions of the script and its includes.",
            "- After $ or ${: the variables the script and its includes set, those of the collections and tasks that run it, and those of the environment.",
            "- The arguments of tools it knows: the scripts of package.json after npm run, pnpm run, yarn or bun run, the targets of the Makefile after make, and the subcommands of npm, cargo, git, docker and docker compose. package.json and the Makefile are read in the folder the script runs in: that of the first task running it, else the script's own # dir:.",
            "- Other arguments: files and folders, against that folder; after cd, folders only.",
            "In a .ps1 script, PowerShell's instead, case aside: its cmdlets, functions and aliases, as Get-Command lists them, where a command goes; the parameters of a command after -; the variables of the script after $, and the environment's after $env:. ttr asks PowerShell for them in the background when first needed; until then, or without PowerShell, it knows the common ones.",
            "Ctrl+z takes back the last change, in insert mode the whole of what was typed, and Ctrl+y brings it back; u and Ctrl+r do the same as in vim. :revert or Space s u takes back every change since the script was opened. Saved changes can be taken back too: the history is in the editor, and what it goes back to is saved again.",
            "It saves itself a second after the typing stops, and on Ctrl+s, :write, a run and closing. Space r in the editor saves and runs the task that runs the script: the one under the cursor, or the only one. Ctrl+h goes to the tasks and Ctrl+j to the output, without closing it; :close or Space s c closes the tab.",
        ],
    ),
    topic(
        "windows",
        "Windows and their sizes",
        &[
            "Tasks and Files are on the left, one above the other; the editor, while open, and the output on the right.",
            "- Ctrl+h and Ctrl+l go to the left and right windows, Ctrl+j and Ctrl+k down and up, Tab to the next one. Ctrl+w h j k l w W do the same.",
            "- Ctrl+w + and - change the window's height, > and < its width, by a count typed first, as in nvim: Ctrl+w 5 >. Ctrl+w _ and | set the height or width to the count, or the most there is without one. Ctrl+w = evens them out, Space w = too.",
            "- :resize N, +N or -N sets the height of the window in focus, :vertical resize its width, :equal evens them out, :width the left column's width.",
            "- The mouse drags the borders between the windows: between the left and right columns, between Tasks and Files, and between the editor and the output.",
            "- z, Space z or :zoom gives the output the whole screen, and back.",
            "The sizes are kept in layout.toml in ttr's directory, for the next start.",
        ],
    ),
    topic(
        "running",
        "Running and stopping",
        &[
            "Tasks run in parallel: each is a process of its own, and ttr stays usable while they run. Running one that is already running does nothing; R restarts it. A run reads the script as it is then, so an edit counts from the next run.",
            "- r runs the task under the cursor; on a collection, every task of it that isn't running. Space a runs the whole collection from any of its tasks.",
            "- s or Space x stops it, Ctrl+c stops the task shown, Space S or :stopall stops everything.",
            "A stop asks the task to end, and everything it started, as npm run dev starts node: on Linux the process group gets SIGTERM, and after stop_timeout_secs, 5 by default, SIGKILL. A second stop doesn't wait. On Windows the process tree is ended at once.",
            "The marks next to the tasks say how it went: ○ not run yet, a spinner while running, ✓ done (exit 0), ✗ failed, with the exit code, ■ stopped by you. A collection's line counts its running and failed tasks. The status line says when a task ends.",
            ":quit asks first if tasks are running and stops them all; :quit! doesn't ask.",
        ],
    ),
    topic(
        "output",
        "Output",
        &[
            "The output window shows what the task wrote, stdout and stderr together, with its colors. Many tools drop colors when they write to a pipe, so ttr sets FORCE_COLOR and CLICOLOR_FORCE for them; force_color = false in config.toml turns it off.",
            "The window follows the end while the task writes. It has a cursor, moved as in vim: h j k l, w and b by words, 0 ^ $ in the line, g to the start, Ctrl+d Ctrl+u by half a window; the window goes with it, sideways too while lines aren't wrapped. Moving it stops following there; G or f follows the end again. Space o w or :wrap wraps long lines.",
            "v selects chars from the cursor, V whole lines, Ctrl+v a block of columns, and Ctrl+a all of it; the same key again, or Esc, ends it. y copies the selection, or the line under the cursor without one, to the clipboard, and Y all of the output; what is copied is the text, without its colors. The mouse puts the cursor with a click and selects by dragging.",
            "/ searches, ignoring case: n and N put the cursor on the next and previous match, and Esc ends the search. [ and ] show the previous and next task's output.",
            "A run starts with an empty output. Only the last max_lines lines are kept, 20000 by default. A line written over with \\r, as a progress bar is, shows its last state.",
            "z, Space z or :zoom gives the output the whole screen. The sizes of the windows: :help windows.",
        ],
    ),
    topic(
        "commands",
        "The command line",
        &[
            ": opens it at the top. It completes as you type: commands, then their arguments. Tab takes the first suggestion or the chosen one, Ctrl+j and Ctrl+k choose, Enter runs.",
            "Without an argument, :run, :stop and :restart act on what is under the cursor. :runall web runs every task of the collection web, :add web/dev adds a script to the collection under the cursor, :rename and :delete act on the window you are in.",
        ],
    ),
    topic(
        "files",
        "Where the files are",
        &[
            "ttr keeps everything in one directory: the scripts folder, collections.toml and config.toml. The first start asks where it should be; the default is ~/.local/share/ttr on Linux and %APPDATA%\\ttr\\data on Windows.",
            "- :datadir says where it is, and :datadir path moves the files there and keeps them there from now on. ttr --data-dir does the same from a shell.",
            "- TTR_DIR, if set, decides instead, for that shell only: handy for a sandbox or a project's own scripts.",
            "- What older versions kept is brought over on start: the tasks folder becomes scripts and collections, with the # dir: and # env: lines going to the items, and collections.toml of the config folder too.",
            "config.toml has the settings. max_lines (20000): the output kept per task. force_color (true). stop_timeout_secs (5). shell: the program and arguments the script goes to, by default [\"sh\", \"-c\"], or [\"cmd\", \"/C\"] on Windows, where [\"C:\\\\Program Files\\\\Git\\\\bin\\\\sh.exe\", \"-c\"] runs them in Git's sh; [\"bash\", \"-c\"] lets the scripts use bash. powershell: what runs .ps1 scripts, before -EncodedCommand, by default [\"pwsh\", \"-NoProfile\", \"-NonInteractive\"], or powershell instead of pwsh on Windows without it. tasks_width (36).",
        ],
    ),
];
