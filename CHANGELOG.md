# Changelog

## v0.2.1

Released 2026-12-14. Windows: scripts in `cmd` again, and stopping that works.

### Changed

- Windows: `.sh` scripts run in `cmd /C` again, as in 0.1.0, not in Git's sh; variables are
  `%NAME%`, and `$NAME` still becomes `%NAME%`. Git's sh is the `shell` setting
  `["C:\\Program Files\\Git\\bin\\sh.exe", "-c"]`.

### Fixed

- Windows: `s` stops a task again. What Git's sh started went on running, and the task with it;
  now everything a task started ends with it, whatever the shell.

## v0.2.0

Released 2026-12-14. PowerShell scripts, `package.json` scripts as tasks, duplicating, and a
Windows that runs `.sh` scripts as Linux does.

### PowerShell scripts

- `.ps1` scripts sit next to `.sh` ones in the scripts folder and run in PowerShell: `pwsh`, or
  Windows PowerShell where `pwsh` isn't installed, on Linux too. `:new win/build.ps1` makes one.
- `# include:`, `# dir:` and `# env:` work as in `.sh` scripts. Each included part has its own
  status, and what it sets stays for the rest. A part fails if it throws or if the last program it
  ran exited with an error. A `.ps1` script includes `.ps1` scripts only.
- The editor completes PowerShell, case aside: cmdlets, functions and aliases where a command
  goes, a command's parameters after `-`, the script's variables after `$` and the environment's
  after `$env:`. ttr asks PowerShell for them in the background. Until it answers, or without
  PowerShell, it knows the common ones.
- The `powershell` setting in `config.toml` picks the program.

### package.json scripts as tasks

- A collection's form (`e`) has a **Package** field: `Enter` lists the scripts of the
  `package.json` in the collection's directory, `Space` chooses, `Enter` takes.
- The chosen scripts are tasks of the collection, marked `n`, after its items. They run as
  `npm run <name>`, or with pnpm, yarn or bun if that tool's lock file is there, in the
  collection's directory with its variables.
- They follow the file: a script removed from it shows *not in package.json*. `D` unchooses one,
  and `e` on one opens the collection's form.

### Duplicate

- `y` or `:duplicate` copies the task under the cursor right after it, as `dev 2`, with its script,
  directory and variables. On a collection, `y` copies the collection with all its tasks.
- In Files, `y` copies a script under a name you give, in the same folder.

### Windows

- `.sh` scripts run in Git for Windows' `sh` when Git is installed, so variables, `if`, `for` and
  includes work as on Linux. ttr finds it on `PATH`, next to `git.exe` or in Program Files.
- Without Git they still go to `cmd`, and `$NAME` / `${NAME}` become `%NAME%`.

### Fixed

- The cursor no longer flickers: frames write only what changed, and the cursor is moved only when
  it has to be. An idle ttr writes nothing to the terminal.

### Try it

`dev/sandbox/sandbox.sh` has new samples: the `powershell` collection (needs `pwsh`) and the
`package.json` collection (needs Node.js).

## v0.1.0

Released 2026-12-14. The first release: Linux (x86_64) and Windows (x86_64).

ttr keeps console commands (`npm run dev`, `cargo watch`, `docker compose up`, …) as scripts,
groups them into collections, runs them side by side and shows their output and status in one
terminal window. Its keys follow vim and tbd: leader `Space` with a popup of what follows, `:`
command line with completion, `?` for every key, `F1` for help.

### Scripts and collections

- **Scripts** are `.sh` files in the data directory's `scripts/` folder, in folders of your choice,
  shown in the **Files** window: make, rename, delete, open, add to a collection. The whole file goes
  to the shell, so a script can have many lines, variables, `if` and `for`.
- **Collections** list the scripts to run together, kept in `collections.toml`. One script can be in
  many collections. Items and collections are ordered by hand (`J` / `K`).
- Files changed outside of ttr show up within two seconds.

### Where and how a task runs

- **Three levels of parameters**: the script's `# dir:` / `# env:` lines, the collection's, the
  item's, each over the one before. An empty directory is inherited and a relative one is against
  the level before; with none anywhere, a task runs in the folder ttr was started in, so one
  collection serves any checkout.
- **Variables window** (`v`): one row per variable, the inherited ones too, with where each comes
  from and what it overrides. Paste a `.env` block to add many at once.
- **Includes**: `# include: common/setup` runs another script first, in the same shell, so what it
  sets is there for the rest. Each part has its own status and heading in the output; a failing part
  stops the run. Renaming a script rewrites the includes that name it.

### Running

- Any number of tasks run at once, each with its output kept in ttr, colors included.
- Marks for each task: ○ not run, a spinner while running, ✓ done, ✗ failed with the exit code,
  ■ stopped, with the run's time; a collection counts its running and failed tasks.
- `r` runs a task or a whole collection, `s` stops, `R` restarts. A stop reaches everything the task
  started: the process group gets SIGTERM, then SIGKILL; on Windows the process tree ends.
- Quitting with tasks running asks first and stops them.

### The output window

- Follows the end while the task writes; a vim cursor (`h j k l w b 0 $ g G`) scrolls it.
- `v` / `V` / `Ctrl+v` select chars, lines or a block, `Ctrl+a` all; `y` copies to the clipboard,
  `Y` the whole output. The mouse puts the cursor and selects.
- `/` searches, `n` / `N` go through the matches; `Space o w` wraps long lines; `z` zooms.

### The editor

- Scripts open above their task's output (`Enter` on a task) in a vim-like editor, saved a second
  after the typing stops; `Space r` saves and runs.
- Tabs per task: a script in two collections has two tabs, each with its own output, and one text.
  Editing a script another task runs asks first.
- Completion in a popup at the cursor, with what each item is: commands of `PATH` and the script's
  functions, variables after `$` with their values, `npm run` / `yarn` / `pnpm` / `bun run` scripts
  from `package.json`, `make` targets, subcommands of `npm`, `cargo`, `git`, `docker`, paths,
  scripts after `# include:`.
- `gf` opens an included script, `gt` / `gT` go between tabs, `Ctrl+z` / `Ctrl+y` undo and redo,
  `:revert` goes back to the script as opened, `Space s v` / `Space s s` select a block and save it
  as a new script.

### Windows and files

- Window sizes change with `Ctrl+w` (`+ - > < _ | =`, with a count), `:resize`, or by dragging the
  borders with the mouse, and are kept between runs.
- The leader's popup and the command list show only what has something to act on where you are.
- Everything lives in one data directory, asked for on the first start; `:datadir` or
  `ttr --data-dir` show and move it, `TTR_DIR` overrides it.

### Try it

The sources have harmless sample scripts and collections: `dev/sandbox/sandbox.sh` builds ttr and
starts it on them, apart from your own data directory.
