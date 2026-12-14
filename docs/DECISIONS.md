# Decisions

Why ttr works the way it does. Add a line here when a choice is made that a contributor could
otherwise undo by accident. What is planned is in the GitHub issues.

## Running

- Pipes, not a PTY: simple and portable; colors come back through `FORCE_COLOR` /
  `CLICOLOR_FORCE`. Programs that need a real terminal (full-screen, interactive prompts) are not
  the target; stdin is `/dev/null`.
- A task runs in its own process group (Unix), so a stop reaches what it started: SIGTERM, then
  SIGKILL after `stop_timeout_secs`. On Windows the process tree is ended with `taskkill /T /F`.
- Output is cleared on each run; only the last run is kept, up to `max_lines`. A `\r` rewrites the
  line, as a progress bar expects.
- Runtime state (status, output) is not persisted; reading the files again keeps the runs of tasks
  that stay, matched by name (`model::Key`), never by index.

## Scripts and collections

- A script is the file itself (`.sh`, run as `sh -c <file text>`), not a description of it: what
  you edit is what runs. On Windows (`cmd /C`) the command lines are joined with `&&`.
- Scripts live apart from collections (`scripts/`, `collections.toml`), so one script can be in
  many collections; renaming a script carries its items and the `# include:` lines naming it.
- Parameters have three levels, each over the one before: the script's `# dir:` / `# env:`, the
  collection's, the item's. An empty directory inherits; a relative one is against the level
  before; with none anywhere, the folder ttr was started in, so one collection serves any checkout.
- Includes share the shell (what they set flows to the rest of the script) rather than running as
  separate processes; their status comes from marker lines (`\x1e ttr start N` / `end N code`)
  printed around each part. A failing include stops the run.
- Collections and items are ordered by hand (`J` / `K`), scripts by name.
- Everything is in one data directory (as in tbd): `TTR_DIR` > the chosen one (`location.toml`)
  > the default; older layouts are brought over on start.

## The interface

- Keys and UX follow tbd: leader `Space` with a popup, `:` command line, vim keys, keymap and help
  generated from `keymap.rs` / `help_text.rs`, so they can't disagree with the code.
- The leader's popup and the command list show only what has something to act on
  (`App::available`).
- The editor is tbd's; tabs are per script and task: tabs of one script share one buffer, and each
  tab with a task shows that task's output. Editing a script another task runs asks first.
- Completion is a popup at the cursor with a detail per item (as tbd's columns), plus the chosen
  item dimmed in the line.
- The status badge is the mode (NORMAL, INSERT, VISUAL...); the focused window is the cyan border.
- The layout is fixed (Tasks over Files, editor over output); only sizes change, kept in
  `layout.toml`.
