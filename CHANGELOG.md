# Changelog

## Unreleased

- **package.json scripts as tasks**: the Package field of a collection's form lists the scripts
  of the `package.json` in its directory; the chosen ones are tasks of the collection, run with
  npm, pnpm, yarn or bun as the lock file says, and follow the file as it changes.
- **PowerShell scripts**: `.ps1` scripts run in PowerShell (`pwsh`, or Windows PowerShell), with
  `# include:`, `# dir:` and `# env:` as in `.sh` ones and a status for each included part. The
  editor completes PowerShell's commands, a command's parameters after `-`, and variables after
  `$` and `$env:`. The `powershell` setting picks the program.
- The cursor no longer flickers: frames write only what changed, and the cursor is left alone
  unless it moves. An idle ttr writes nothing to the terminal.
- **Windows**: `.sh` scripts run in Git for Windows' `sh` when Git is installed, so variables,
  `if`, `for` and includes work as on Linux. Without Git they still go to `cmd`, and `$NAME` /
  `${NAME}` become `%NAME%`.
- **Duplicate**: `y` (or `:duplicate`) copies the task under the cursor into its collection, right
  after it (`dev 2`), with its script, folder and variables; on a collection, the collection with
  its tasks. In Files, `y` copies a script under a name you give.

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
