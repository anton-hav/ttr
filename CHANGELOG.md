# Changelog

## v0.1.0

### New

- **Scripts and collections, apart**: scripts are `.sh` files in the data directory's `scripts/`
  folder, shown in the **Files** window (new, rename, delete, open, add to a collection). Collections
  are kept in `collections.toml`; each item is a script with a name, and one script may be in many
  collections. The files are read again every 2 seconds, so changes made outside show up.
- **Parameters on three levels**: the script's `# dir:` / `# env:`, the collection's, the item's,
  each over the one before. An empty directory is inherited, a relative one is against the level
  before; variables add up and override by name. Forms (`e`) set them, with folder completion.
- **Variables window**: `v`, `Space v` or `:vars` on a collection or task, and `Enter` on the Env
  field of a form: one row per variable, with the inherited ones in gray, where each comes from and
  what it overrides. `a` adds, `Enter` changes (an inherited one is overridden here), `D` deletes,
  `/` filters; pasting `NAME=value` lines adds them all, as from a `.env` file.
- **Includes**: `# include: common/setup` runs another script first, in the same shell, so what it
  sets is there for the rest. Each part has its own status (a line above the output) and heading;
  a failing part stops the run. The editor lists the scripts as you type the path. Renaming a
  script or folder rewrites the `# include:` lines that name it.
- **Task editor**: tbd's vim editor, above the output. Saved a second after the typing stops, on
  `Ctrl+s` / `:write` and before a run; `Space r` saves and runs.
- **Data directory**, as in tbd: asked for on the first start; `:datadir` and `ttr --data-dir`
  say where it is and, with a path, move the files there; `TTR_DIR` overrides it.
- **Where a task runs**: an empty directory is the folder ttr was started in, a relative one is
  against it, `~` is the home folder. The new task form completes folder names with Tab and refuses
  one that doesn't exist.
- **Parallel runs** with the output of each task in the app, colors included (`FORCE_COLOR` is set
  for tools that drop them in a pipe), `\r` progress lines shown in their last state.
- **Status marks**: ○ not run, a spinner while running, ✓ done, ✗ failed with the exit code,
  ■ stopped; the time of the run; a collection counts its running and failed tasks.
- **Stop** ends the whole process group (SIGTERM, then SIGKILL after `stop_timeout_secs`); on
  Windows the process tree. Restart, stop all, quit stops everything after asking.
- **Output window**: follows the end, scrolls, wraps, searches (`/`, `n`, `N`), zooms.
- **Completion in the line**, as fish does it: the rest of the best guess shows dimmed after the
  cursor; `Tab` or `→` takes it, `Ctrl+n` / `Ctrl+p` go through the others. In the editor it reads
  the shell line: commands of `PATH`, builtins and the script's functions where a command goes,
  variables after `$`, `npm run` / `yarn` / `pnpm` / `bun run` scripts from `package.json`, `make`
  targets, subcommands of `npm`, `cargo`, `git`, `docker`, and paths; `# include:` scripts and
  `# dir:` folders. The Script and Directory fields of the forms complete the same way.
- **Cursor and selection in the output**: `h j k l w b 0 ^ $ g G`, `v` / `V` / `Ctrl+v` select
  chars, lines or a block, `Ctrl+a` all; `y` copies the selection (or the line), `Y` the whole
  output, as plain text; the mouse clicks and drags. Wrapping moved to `Space o w` / `:wrap`.
- **The leader shows what works here**: a key with nothing to act on, such as `Space r` on a script
  in no collection, is left out of the popup and does nothing; groups with nothing left go too, and
  the command line's list leaves the same commands out. In the editor, `e` and `v` are the tab
  task's parameters and variables.
- **Window sizes**, as in tbd: `Ctrl+w + - > < _ | =` with a count (`Ctrl+w 5 >`), `:resize`,
  `:vertical resize`, `:equal`, and the mouse drags the borders between windows. Kept in
  `layout.toml` in the data directory.
- **Completion popup**, as in tbd: a list next to the cursor, each item with what it is (an npm
  script's command, a variable's value and where it comes from, a make recipe); `Ctrl+n` / `Ctrl+p`
  choose, `Tab` / `Enter` take, and the chosen one shows dimmed in the line.
- **Editor tabs**, in the editor's title: `Enter` on a task opens its script in a tab of that task,
  with the task's output under it and `Space r` running it; one script in two collections has two
  tabs with their own outputs and one text. Editing a script another task runs asks first (y/n). `gf` on an `# include:` line opens
  that script in a tab (`:goto`, `Space s g`); `gt` / `gT`, `:bn` / `:bp`, `Space s n` / `s p` go
  between tabs, `:close` closes one. A path in an include line may be followed by a comment.
- **Undo**: `Ctrl+z` / `Ctrl+y` in the editor, also in insert mode (besides vim's `u` / `Ctrl+r`);
  `:revert` or `Space s u` goes back to the script as it was opened. Works after the autosave too.
- **Select and save**, as in tbd: `Space s v` (`:block`) selects the block of lines under the
  editor's cursor; `Space s s` (`:saveas path`, `:saveas!`) saves the selection or the block as a
  new script.
- **Keys**: `Enter` on a task opens its script, `e` edits the parameters of a task or collection,
  `r` runs, `s` / `Space x` stops; leader `Space` with a popup of what follows, `:` command line with completion of
  commands, tasks and collections, `?` keymap, `F1` help.
